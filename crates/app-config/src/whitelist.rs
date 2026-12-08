use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

// lưu danh sách từ ngoại lệ bằng boxed slice đã sắp xếp để binary_search không tốn capacity thừa
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Whitelist {
    words: Box<[Box<str>]>,
}

impl Whitelist {
    pub fn load_or_default() -> Self {
        let Some(path) = default_whitelist_path() else {
            return Self::default();
        };
        Self::load_from_path(&path)
    }

    pub fn load_from_path(path: &Path) -> Self {
        let Ok(content) = fs::read_to_string(path) else {
            return Self::default();
        };
        Self::parse(&content)
    }

    pub fn parse(content: &str) -> Self {
        let mut list: Vec<Box<str>> = Vec::new();
        for line in content.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            list.push(trimmed.to_ascii_lowercase().into_boxed_str());
        }
        list.sort();
        list.dedup();
        Self {
            words: list.into_boxed_slice(),
        }
    }

    pub fn contains(&self, word_lower: &str) -> bool {
        self.words
            .binary_search_by(|w| w.as_ref().cmp(word_lower))
            .is_ok()
    }

    pub fn len(&self) -> usize {
        self.words.len()
    }

    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }
}

pub fn default_whitelist_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    Some(dir.join("whitelist.txt"))
}

pub fn whitelist_mtime() -> Option<SystemTime> {
    let path = default_whitelist_path()?;
    fs::metadata(path).ok()?.modified().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whitelist_parses_sorts_and_matches_case_insensitively() {
        let wl = Whitelist::parse("# comment\nMyVar\ncgtype\nMyVar\n  tokio \n");
        assert_eq!(wl.len(), 3);
        assert!(wl.contains("myvar"));
        assert!(wl.contains("cgtype"));
        assert!(wl.contains("tokio"));
        assert!(!wl.contains("missing"));
    }
}

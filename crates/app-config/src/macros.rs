use core::mem::zeroed;
use core::ptr;
use std::fs;
use std::path::{Path, PathBuf};

use windows_sys::Win32::Foundation::SYSTEMTIME;
use windows_sys::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows_sys::Win32::System::SystemInformation::GetLocalTime;

const CF_UNICODETEXT_FMT: u32 = 13;

// lưu bằng boxed slice đã sắp xếp để tránh cấp phát thừa capacity như hashmap hay btreemap
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MacroTable {
    entries: Box<[(Box<str>, Box<str>)]>,
}

impl MacroTable {
    pub fn load_or_default() -> Self {
        let Some(path) = default_macros_path() else {
            return Self::default();
        };
        Self::load_from_path(&path)
    }

    pub fn load_from_path(path: &Path) -> Self {
        let Ok(content) = fs::read_to_string(path) else {
            return Self::default();
        };
        Self::from_json(&content)
    }

    pub fn save(&self) -> Result<(), String> {
        let path = default_macros_path()
            .ok_or_else(|| "không xác định được đường dẫn file thực thi".to_string())?;
        self.save_to_path(&path)
    }

    pub fn save_to_path(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("không tạo được thư mục: {e}"))?;
        }
        fs::write(path, self.to_json()).map_err(|e| format!("không ghi được macros.json: {e}"))
    }

    pub fn get(&self, trigger: &str) -> Option<&str> {
        self.entries
            .binary_search_by(|(k, _)| k.as_ref().cmp(trigger))
            .ok()
            .map(|idx| self.entries[idx].1.as_ref())
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.entries.iter().map(|(k, v)| (k.as_ref(), v.as_ref()))
    }

    pub fn from_pairs(mut pairs: Vec<(Box<str>, Box<str>)>) -> Self {
        pairs.sort_by(|a, b| a.0.cmp(&b.0));
        pairs.dedup_by(|a, b| a.0 == b.0);
        Self {
            entries: pairs.into_boxed_slice(),
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn expand(&self, trigger: &str) -> Option<String> {
        let template = self.get(trigger)?;
        Some(expand_dynamic_vars(template))
    }

    pub fn to_json(&self) -> String {
        let mut out = String::from("{\n");
        for (idx, (k, v)) in self.entries.iter().enumerate() {
            out.push_str("  \"");
            push_escaped(&mut out, k);
            out.push_str("\": \"");
            push_escaped(&mut out, v);
            out.push('"');
            if idx + 1 < self.entries.len() {
                out.push(',');
            }
            out.push('\n');
        }
        out.push_str("}\n");
        out
    }

    pub fn from_json(raw: &str) -> Self {
        let trimmed = raw.trim();
        let Some(inner) = trimmed.strip_prefix('{').and_then(|s| s.strip_suffix('}')) else {
            return Self::default();
        };

        let mut pairs: Vec<(Box<str>, Box<str>)> = Vec::new();
        let mut chars = inner.chars().peekable();
        while let Some(key) = next_json_string(&mut chars) {
            while let Some(&c) = chars.peek() {
                if c.is_whitespace() || c == ':' {
                    chars.next();
                } else {
                    break;
                }
            }
            let Some(val) = next_json_string(&mut chars) else {
                break;
            };
            pairs.push((key.into_boxed_str(), val.into_boxed_str()));
            while let Some(&c) = chars.peek() {
                if c.is_whitespace() || c == ',' {
                    chars.next();
                } else {
                    break;
                }
            }
        }

        Self::from_pairs(pairs)
    }
}

pub fn expand_dynamic_vars(template: &str) -> String {
    if !template.contains("{{") {
        return template.to_string();
    }

    let mut st: SYSTEMTIME = unsafe { zeroed() };
    unsafe { GetLocalTime(&mut st) };
    let date = format!("{:04}-{:02}-{:02}", st.wYear, st.wMonth, st.wDay);
    let time = format!("{:02}:{:02}", st.wHour, st.wMinute);

    let mut out = template
        .replace("{{date}}", &date)
        .replace("{{time}}", &time);
    if out.contains("{{clipboard}}") {
        let clip = read_clipboard_unicode().unwrap_or_default();
        out = out.replace("{{clipboard}}", &clip);
    }
    out
}

fn read_clipboard_unicode() -> Option<String> {
    unsafe {
        if OpenClipboard(ptr::null_mut()) == 0 {
            return None;
        }
        let handle = GetClipboardData(CF_UNICODETEXT_FMT);
        let result = if !handle.is_null() {
            let locked = GlobalLock(handle) as *const u16;
            if !locked.is_null() {
                let max_units = (GlobalSize(handle) / 2).min(512);
                let mut len = 0usize;
                while len < max_units && *locked.add(len) != 0 {
                    len += 1;
                }
                let slice = core::slice::from_raw_parts(locked, len);
                let text = String::from_utf16_lossy(slice);
                GlobalUnlock(handle);
                Some(text)
            } else {
                None
            }
        } else {
            None
        };
        CloseClipboard();
        result
    }
}

pub fn default_macros_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    Some(dir.join("macros.json"))
}

fn push_escaped(out: &mut String, text: &str) {
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
}

fn next_json_string<I>(chars: &mut std::iter::Peekable<I>) -> Option<String>
where
    I: Iterator<Item = char>,
{
    while let Some(&c) = chars.peek() {
        if c == '"' {
            chars.next();
            break;
        }
        chars.next();
    }

    let mut out = String::new();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(out),
            '\\' => {
                let esc = chars.next()?;
                match esc {
                    '"' => out.push('"'),
                    '\\' => out.push('\\'),
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    other => out.push(other),
                }
            }
            other => out.push(other),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_macro_table_roundtrip_and_binary_search() {
        let table = MacroTable::from_pairs(vec![
            ("vn".into(), "Việt Nam".into()),
            ("dc".into(), "được".into()),
            ("q".into(), "chuỗi \"trích dẫn\"".into()),
        ]);

        let json = table.to_json();
        let parsed = MacroTable::from_json(&json);
        assert_eq!(parsed, table);
        assert_eq!(parsed.get("vn"), Some("Việt Nam"));
        assert_eq!(parsed.get("dc"), Some("được"));
        assert_eq!(parsed.get("q"), Some("chuỗi \"trích dẫn\""));
        assert_eq!(parsed.get("missing"), None);
    }

    #[test]
    fn dynamic_macro_expands_date_and_time() {
        let expanded = expand_dynamic_vars("Date={{date}} Time={{time}}");
        assert!(!expanded.contains("{{date}}"));
        assert!(!expanded.contains("{{time}}"));
        assert!(expanded.starts_with("Date=20"));
    }
}

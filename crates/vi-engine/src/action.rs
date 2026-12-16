use crate::buffer::MAX_WORD_LEN;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyEvent {
    Char(char),
    Backspace,
    Escape,
    WordBreak,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InlineText {
    chars: [char; MAX_WORD_LEN],
    len: u8,
}

impl Default for InlineText {
    fn default() -> Self {
        Self::new()
    }
}

impl InlineText {
    pub const fn new() -> Self {
        Self {
            chars: ['\0'; MAX_WORD_LEN],
            len: 0,
        }
    }

    pub fn from_chars(src: &[char]) -> Self {
        let mut out = Self::new();
        let count = src.len().min(MAX_WORD_LEN);
        out.chars[..count].copy_from_slice(&src[..count]);
        out.len = count as u8;
        out
    }

    pub const fn len(&self) -> usize {
        self.len as usize
    }

    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn as_slice(&self) -> &[char] {
        &self.chars[..self.len as usize]
    }
}

impl core::fmt::Display for InlineText {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        for &ch in self.as_slice() {
            write!(f, "{ch}")?;
        }
        Ok(())
    }
}

// giữ inline trên stack thay vì box để hot path gõ phím không cấp phát heap
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyAction {
    PassThrough,
    Commit { backspaces: u8, text: InlineText },
    Reset,
}

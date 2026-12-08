pub const MAX_WORD_LEN: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawKey {
    pub ch: char,
    // đánh dấu phím dấu bị vô hiệu hóa khi người dùng gõ lặp để trả lại ký tự thô
    pub suppressed: bool,
}

impl Default for RawKey {
    fn default() -> Self {
        Self {
            ch: '\0',
            suppressed: false,
        }
    }
}

// dùng mảng tĩnh trên stack để tránh cấp phát heap trên luồng hook bàn phím
#[derive(Debug, Clone, Copy)]
pub struct RawKeyBuffer {
    items: [RawKey; MAX_WORD_LEN],
    len: u8,
}

impl Default for RawKeyBuffer {
    fn default() -> Self {
        Self::new()
    }
}

impl RawKeyBuffer {
    pub const fn new() -> Self {
        Self {
            items: [RawKey {
                ch: '\0',
                suppressed: false,
            }; MAX_WORD_LEN],
            len: 0,
        }
    }

    pub const fn len(&self) -> usize {
        self.len as usize
    }

    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn push(&mut self, key: RawKey) -> bool {
        let idx = self.len as usize;
        if idx >= MAX_WORD_LEN {
            return false;
        }
        self.items[idx] = key;
        self.len += 1;
        true
    }

    pub fn pop(&mut self) -> Option<RawKey> {
        if self.len == 0 {
            return None;
        }
        self.len -= 1;
        Some(self.items[self.len as usize])
    }

    pub fn as_slice(&self) -> &[RawKey] {
        &self.items[..self.len as usize]
    }

    pub fn clear(&mut self) {
        self.len = 0;
    }
}

// lưu chuỗi ký tự thực tế đang hiển thị ở ứng dụng đích để tính số backspace tối thiểu
#[derive(Debug, Clone, Copy)]
pub struct DisplayedBuffer {
    chars: [char; MAX_WORD_LEN],
    len: u8,
}

impl Default for DisplayedBuffer {
    fn default() -> Self {
        Self::new()
    }
}

impl DisplayedBuffer {
    pub const fn new() -> Self {
        Self {
            chars: ['\0'; MAX_WORD_LEN],
            len: 0,
        }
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

    pub fn set_chars(&mut self, src: &[char]) {
        let count = src.len().min(MAX_WORD_LEN);
        self.chars[..count].copy_from_slice(&src[..count]);
        self.len = count as u8;
    }

    pub fn clear(&mut self) {
        self.len = 0;
    }
}

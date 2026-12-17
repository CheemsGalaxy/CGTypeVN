#![forbid(unsafe_code)]

pub mod action;
pub mod buffer;
pub mod config;
pub mod parser;
pub mod renderer;
pub mod syllable;
pub mod validation;

pub use action::{InlineText, KeyAction, KeyEvent};
pub use buffer::{DisplayedBuffer, MAX_WORD_LEN, RawKey, RawKeyBuffer};
pub use config::{EngineConfig, InputMethod, ToneRule};
pub use syllable::{
    ComponentCase, FinalConsonant, InitialConsonant, Medial, Nucleus, Syllable, ToneMark,
};

use crate::parser::{ParserFlags, StepOutcome};

pub type WhitelistMatcher = fn(&str) -> bool;

const HISTORY_CAP: usize = 4;

// lưu tối đa 4 từ vừa gõ gần nhất trên stack để khi bấm backspace lùi qua dấu cách vẫn sửa tiếp được dấu
#[derive(Debug, Clone, Copy)]
struct WordHistoryEntry {
    chars: [char; MAX_WORD_LEN],
    len: u8,
    spaces: u8,
}

impl Default for WordHistoryEntry {
    fn default() -> Self {
        Self {
            chars: ['\0'; MAX_WORD_LEN],
            len: 0,
            spaces: 0,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ViEngine {
    config: EngineConfig,
    syllable: Syllable,
    parser_flags: ParserFlags,
    raw_buffer: RawKeyBuffer,
    displayed_buffer: DisplayedBuffer,
    whitelist: Option<WhitelistMatcher>,
    // khóa về chế độ gõ thô khi từ không còn là âm tiết tiếng việt hoặc vừa hủy dấu
    raw_mode: bool,
    transformed: bool,
    // đánh dấu từ đã bị sửa bằng backspace nên raw_buffer không còn phản ánh đúng chuỗi phím gốc
    raw_dirty: bool,
    history: [WordHistoryEntry; HISTORY_CAP],
    history_len: u8,
}

impl ViEngine {
    pub fn new(config: EngineConfig) -> Self {
        Self {
            config,
            ..Self::default()
        }
    }

    pub const fn config(&self) -> &EngineConfig {
        &self.config
    }

    pub fn set_config(&mut self, config: EngineConfig) {
        self.config = config;
    }

    pub fn set_whitelist(&mut self, matcher: Option<WhitelistMatcher>) {
        self.whitelist = matcher;
    }

    pub const fn syllable(&self) -> &Syllable {
        &self.syllable
    }

    pub const fn raw_buffer(&self) -> &RawKeyBuffer {
        &self.raw_buffer
    }

    pub const fn displayed_buffer(&self) -> &DisplayedBuffer {
        &self.displayed_buffer
    }

    pub fn reset(&mut self) {
        self.clear_current_word();
        self.history_len = 0;
    }

    fn clear_current_word(&mut self) {
        self.syllable.clear();
        self.parser_flags.clear();
        self.raw_buffer.clear();
        self.displayed_buffer.clear();
        self.raw_mode = false;
        self.transformed = false;
        self.raw_dirty = false;
    }

    pub fn process_key(&mut self, event: KeyEvent) -> KeyAction {
        if !self.config.enabled {
            if !self.raw_buffer.is_empty() || self.history_len > 0 {
                self.reset();
            }
            return KeyAction::PassThrough;
        }

        match event {
            KeyEvent::WordBreak => {
                self.push_word_break();
                KeyAction::Reset
            }
            KeyEvent::Escape => self.restore_raw_on_escape(),
            KeyEvent::Backspace => self.handle_backspace(),
            KeyEvent::Char(ch) => self.handle_char(ch),
        }
    }

    fn push_word_break(&mut self) {
        if !self.displayed_buffer.is_empty() {
            let mut entry = WordHistoryEntry {
                chars: ['\0'; MAX_WORD_LEN],
                len: self.displayed_buffer.len().min(MAX_WORD_LEN) as u8,
                spaces: 1,
            };
            let slice = self.displayed_buffer.as_slice();
            let count = entry.len as usize;
            entry.chars[..count].copy_from_slice(&slice[..count]);

            if (self.history_len as usize) < HISTORY_CAP {
                let idx = self.history_len as usize;
                self.history[idx] = entry;
                self.history_len += 1;
            } else {
                for i in 1..HISTORY_CAP {
                    self.history[i - 1] = self.history[i];
                }
                self.history[HISTORY_CAP - 1] = entry;
            }
            self.clear_current_word();
        } else if self.history_len > 0 {
            let top = &mut self.history[(self.history_len as usize) - 1];
            top.spaces = top.spaces.saturating_add(1);
        }
    }

    fn should_preserve_transformed_on_invalid(&self, ch: char) -> bool {
        !self.config.spell_check
            || !self.transformed
            || self.raw_dirty
            || matches!(self.syllable.initial, InitialConsonant::Dd)
            || is_repeating_last_displayed_char(&self.displayed_buffer, ch)
    }

    fn try_rehydrate_from_displayed(&mut self) {
        let current = self.displayed_buffer.as_slice();
        if let Some(rebuilt) = renderer::parse_displayed_syllable(current)
            && (!self.config.spell_check || validation::has_valid_orthography(&rebuilt))
        {
            self.syllable = rebuilt;
            self.parser_flags.clear();
            self.raw_mode = false;
            self.transformed = syllable_is_transformed(&rebuilt);
            self.raw_dirty = true;
            return;
        }
        self.syllable.clear();
        self.parser_flags.clear();
        self.raw_mode = true;
        self.raw_dirty = true;
    }

    fn handle_char(&mut self, ch: char) -> KeyAction {
        if !self.raw_buffer.push(RawKey {
            ch,
            suppressed: false,
        }) {
            self.reset();
            return KeyAction::PassThrough;
        }

        if self.raw_mode {
            if let Some(action) = self.try_auto_restore_english_or_whitelist(ch) {
                return action;
            }
            return self.append_to_displayed_passthrough(ch);
        }

        if let Some(action) = self.try_auto_restore_english_or_whitelist(ch) {
            self.raw_mode = true;
            self.transformed = false;
            return action;
        }

        match parser::step_char(&mut self.syllable, &mut self.parser_flags, ch, &self.config) {
            StepOutcome::Updated => {
                if self.config.spell_check && !validation::has_valid_orthography(&self.syllable) {
                    self.raw_mode = true;
                    if self.transformed && !self.raw_dirty {
                        let mut raw_chars = ['\0'; MAX_WORD_LEN];
                        let len = self.collect_raw_chars(&mut raw_chars);
                        let action = self.commit_target(&raw_chars[..len], ch);
                        self.transformed = false;
                        return action;
                    }
                    return self.append_to_displayed_passthrough(ch);
                }
                let mut target = ['\0'; MAX_WORD_LEN];
                let len =
                    renderer::render_syllable(&self.syllable, self.config.tone_rule, &mut target);
                self.commit_target(&target[..len], ch)
            }
            StepOutcome::Undone(literal) => {
                self.raw_mode = true;
                let mut target = ['\0'; MAX_WORD_LEN];
                let mut len =
                    renderer::render_syllable(&self.syllable, self.config.tone_rule, &mut target);
                if len < MAX_WORD_LEN {
                    target[len] = literal;
                    len += 1;
                }
                self.commit_target(&target[..len], ch)
            }
            StepOutcome::Invalid => {
                if self.should_preserve_transformed_on_invalid(ch) {
                    self.raw_mode = true;
                    return self.append_to_displayed_passthrough(ch);
                }
                self.raw_mode = true;
                let mut raw_chars = ['\0'; MAX_WORD_LEN];
                let len = self.collect_raw_chars(&mut raw_chars);
                let action = self.commit_target(&raw_chars[..len], ch);
                self.transformed = false;
                action
            }
        }
    }

    fn handle_backspace(&mut self) -> KeyAction {
        if self.displayed_buffer.is_empty() {
            if self.history_len > 0 {
                let top_idx = (self.history_len as usize) - 1;
                if self.history[top_idx].spaces > 1 {
                    self.history[top_idx].spaces -= 1;
                    return KeyAction::PassThrough;
                }
                let entry = self.history[top_idx];
                self.history_len -= 1;
                let count = (entry.len as usize).min(MAX_WORD_LEN);
                self.displayed_buffer.set_chars(&entry.chars[..count]);
                self.raw_buffer.clear();
                self.try_rehydrate_from_displayed();
                return KeyAction::PassThrough;
            }
            self.reset();
            return KeyAction::PassThrough;
        }

        if self.raw_mode {
            let _ = self.raw_buffer.pop();
            let new_len = self.displayed_buffer.len().saturating_sub(1);
            let mut buf = ['\0'; MAX_WORD_LEN];
            buf[..new_len].copy_from_slice(&self.displayed_buffer.as_slice()[..new_len]);
            self.displayed_buffer.set_chars(&buf[..new_len]);
            if new_len == 0 {
                self.clear_current_word();
                return KeyAction::PassThrough;
            }
            self.try_rehydrate_from_displayed();
            return KeyAction::PassThrough;
        }

        pop_syllable_char(
            &mut self.syllable,
            &mut self.parser_flags,
            self.config.tone_rule,
        );
        if self.transformed {
            self.raw_dirty = true;
        } else {
            let _ = self.raw_buffer.pop();
        }

        let mut target = ['\0'; MAX_WORD_LEN];
        let len = renderer::render_syllable(&self.syllable, self.config.tone_rule, &mut target);

        if len == 0 {
            self.clear_current_word();
            return KeyAction::PassThrough;
        }

        let current = self.displayed_buffer.as_slice();
        if len + 1 == current.len() && target[..len] == current[..len] {
            self.displayed_buffer.set_chars(&target[..len]);
            return KeyAction::PassThrough;
        }

        let action = renderer::compute_minimal_diff(&self.displayed_buffer, &target[..len]);
        self.displayed_buffer.set_chars(&target[..len]);
        action
    }

    fn restore_raw_on_escape(&mut self) -> KeyAction {
        if !self.config.restore_on_esc
            || !self.transformed
            || self.raw_dirty
            || self.raw_buffer.is_empty()
        {
            self.reset();
            return KeyAction::PassThrough;
        }

        let mut raw_chars = ['\0'; MAX_WORD_LEN];
        let count = self.collect_raw_chars(&mut raw_chars);
        let action = renderer::compute_minimal_diff(&self.displayed_buffer, &raw_chars[..count]);
        self.clear_current_word();
        match action {
            KeyAction::Commit {
                backspaces: 0,
                text,
            } if text.is_empty() => KeyAction::PassThrough,
            other => other,
        }
    }

    fn commit_target(&mut self, target: &[char], typed_ch: char) -> KeyAction {
        let current = self.displayed_buffer.as_slice();
        let is_plain_append = target.len() == current.len() + 1
            && &target[..current.len()] == current
            && target[current.len()] == typed_ch;

        if is_plain_append {
            self.displayed_buffer.set_chars(target);
            return KeyAction::PassThrough;
        }

        let action = renderer::compute_minimal_diff(&self.displayed_buffer, target);
        self.displayed_buffer.set_chars(target);
        if !matches!(action, KeyAction::PassThrough) {
            self.transformed = true;
        }
        action
    }

    fn append_to_displayed_passthrough(&mut self, ch: char) -> KeyAction {
        let current = self.displayed_buffer.as_slice();
        if current.len() < MAX_WORD_LEN {
            let mut next = ['\0'; MAX_WORD_LEN];
            next[..current.len()].copy_from_slice(current);
            next[current.len()] = ch;
            self.displayed_buffer.set_chars(&next[..current.len() + 1]);
        }
        KeyAction::PassThrough
    }

    fn try_auto_restore_english_or_whitelist(&mut self, typed_ch: char) -> Option<KeyAction> {
        if !self.config.spell_check || self.raw_dirty {
            return None;
        }
        // chỉ hoàn nguyên khi bộ đệm hiển thị đã bị biến đổi hoặc vừa thoát do undo/lỗi
        if !self.transformed && !self.raw_mode {
            return None;
        }
        let mut lower_buf = [0u8; MAX_WORD_LEN];
        let raw_slice = self.raw_buffer.as_slice();
        if raw_slice.len() < 2 || raw_slice.len() > MAX_WORD_LEN {
            return None;
        }
        for (idx, item) in raw_slice.iter().enumerate() {
            if !item.ch.is_ascii() {
                return None;
            }
            lower_buf[idx] = (item.ch as u8).to_ascii_lowercase();
        }
        let word = core::str::from_utf8(&lower_buf[..raw_slice.len()]).ok()?;
        let is_excluded = validation::is_common_english_word(word)
            || self.whitelist.is_some_and(|matcher| matcher(word));
        if !is_excluded {
            return None;
        }

        let mut raw_chars = ['\0'; MAX_WORD_LEN];
        let len = self.collect_raw_chars(&mut raw_chars);
        let action = self.commit_target(&raw_chars[..len], typed_ch);
        self.transformed = false;
        Some(action)
    }

    fn collect_raw_chars(&self, out: &mut [char; MAX_WORD_LEN]) -> usize {
        let mut count = 0;
        for item in self.raw_buffer.as_slice() {
            out[count] = item.ch;
            count += 1;
        }
        count
    }
}

fn is_repeating_last_displayed_char(displayed: &DisplayedBuffer, ch: char) -> bool {
    if !ch.is_ascii_alphabetic() {
        return false;
    }
    displayed
        .as_slice()
        .last()
        .is_some_and(|&prev| prev.is_ascii_alphabetic() && prev.eq_ignore_ascii_case(&ch))
}

const fn syllable_is_transformed(syllable: &Syllable) -> bool {
    matches!(syllable.initial, InitialConsonant::Dd)
        || !matches!(syllable.tone, ToneMark::Ngang)
        || syllable.nucleus.has_diacritic()
}

fn pop_syllable_char(syllable: &mut Syllable, flags: &mut ParserFlags, tone_rule: ToneRule) {
    if !matches!(syllable.final_consonant, FinalConsonant::None) {
        let prev = syllable.final_consonant;
        syllable.final_consonant = prev.pop_last();
        if matches!(syllable.final_consonant, FinalConsonant::None) {
            syllable.case.final_consonant = [false; 2];
        } else {
            syllable.case.final_consonant[1] = false;
        }
        return;
    }

    if !matches!(syllable.nucleus, Nucleus::None) {
        let keep_medial_tone = renderer::is_tone_on_medial(syllable, tone_rule);
        flags.auto_horn_o = false;
        flags.standalone_w = false;
        syllable.nucleus = match syllable.nucleus {
            Nucleus::DoubleO => Nucleus::O,
            Nucleus::Ia | Nucleus::IePlain | Nucleus::Ie => Nucleus::I,
            Nucleus::Ya | Nucleus::YePlain | Nucleus::Ye => Nucleus::Y,
            Nucleus::Ua | Nucleus::Uo => Nucleus::U,
            Nucleus::UaHorn | Nucleus::UoHorn => Nucleus::Uw,
            _ => {
                syllable.case.nucleus = [false; 2];
                if !keep_medial_tone && !matches!(syllable.initial, InitialConsonant::Gi) {
                    syllable.tone = ToneMark::Ngang;
                }
                match syllable.medial {
                    Medial::O => {
                        // hạ âm đệm o về âm chính o để tiếp tục nhận mũ/dấu sau khi xóa nguyên âm sau
                        syllable.medial = Medial::None;
                        syllable.case.nucleus[0] = syllable.case.medial;
                        syllable.case.medial = false;
                        Nucleus::O
                    }
                    Medial::U => {
                        syllable.medial = Medial::None;
                        syllable.case.nucleus[0] = syllable.case.medial;
                        syllable.case.medial = false;
                        Nucleus::U
                    }
                    Medial::None => Nucleus::None,
                }
            }
        };
        if !matches!(syllable.nucleus, Nucleus::None) {
            syllable.case.nucleus[1] = false;
        }
        return;
    }

    if !matches!(syllable.medial, Medial::None) {
        syllable.medial = Medial::None;
        syllable.case.medial = false;
        syllable.tone = ToneMark::Ngang;
        return;
    }

    if !matches!(syllable.initial, InitialConsonant::None) {
        let prev = syllable.initial;
        syllable.initial = prev.pop_last();
        if matches!(prev, InitialConsonant::Gi) {
            syllable.tone = ToneMark::Ngang;
        }
        let remain = syllable.initial.as_lowercase_chars().len();
        for idx in remain..3 {
            syllable.case.initial[idx] = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_displayed_syllable_roundtrips_diverse_vietnamese_words() {
        let samples = [
            "việt",
            "trường",
            "nghiêng",
            "nguyễn",
            "giường",
            "giếng",
            "gì",
            "gìn",
            "quốc",
            "quỵu",
            "hoà",
            "hòa",
            "thuỷ",
            "thủy",
            "xoóng",
            "đang",
            "ĐANG",
            "Đắc",
            "khuỷu",
            "khuấy",
            "rượu",
            "cười",
            "hiểu",
            "yêu",
            "gửi",
            "lưu",
            "tuần",
            "chuyện",
            "qu",
            "gi",
            "đ",
        ];

        for word in samples {
            let chars: Vec<char> = word.chars().collect();
            let parsed = renderer::parse_displayed_syllable(&chars)
                .unwrap_or_else(|| panic!("không giải mã được `{word}`"));
            let mut rendered = ['\0'; MAX_WORD_LEN];
            let rule = if word == "hòa" || word == "thủy" {
                ToneRule::Traditional
            } else {
                ToneRule::Modern
            };
            let len = renderer::render_syllable(&parsed, rule, &mut rendered);
            let roundtrip: String = rendered[..len].iter().collect();
            assert_eq!(roundtrip, word, "sai khác round-trip cho `{word}`");
        }
    }
}

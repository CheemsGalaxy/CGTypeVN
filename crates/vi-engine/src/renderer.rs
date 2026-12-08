use crate::action::{InlineText, KeyAction};
use crate::buffer::{DisplayedBuffer, MAX_WORD_LEN};
use crate::config::ToneRule;
use crate::syllable::{FinalConsonant, InitialConsonant, Medial, Nucleus, Syllable, ToneMark};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BaseVowel {
    A,
    Aw,
    Aa,
    E,
    Ee,
    I,
    O,
    Oo,
    Ow,
    U,
    Uw,
    Y,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ToneSlot {
    None,
    GiVowel,
    Medial,
    NucleusFirst,
    NucleusSecond,
}

const VOWEL_TABLE_LOWER: [[char; 6]; 12] = [
    ['a', 'á', 'à', 'ả', 'ã', 'ạ'],
    ['ă', 'ắ', 'ằ', 'ẳ', 'ẵ', 'ặ'],
    ['â', 'ấ', 'ầ', 'ẩ', 'ẫ', 'ậ'],
    ['e', 'é', 'è', 'ẻ', 'ẽ', 'ẹ'],
    ['ê', 'ế', 'ề', 'ể', 'ễ', 'ệ'],
    ['i', 'í', 'ì', 'ỉ', 'ĩ', 'ị'],
    ['o', 'ó', 'ò', 'ỏ', 'õ', 'ọ'],
    ['ô', 'ố', 'ồ', 'ổ', 'ỗ', 'ộ'],
    ['ơ', 'ớ', 'ờ', 'ở', 'ỡ', 'ợ'],
    ['u', 'ú', 'ù', 'ủ', 'ũ', 'ụ'],
    ['ư', 'ứ', 'ừ', 'ử', 'ữ', 'ự'],
    ['y', 'ý', 'ỳ', 'ỷ', 'ỹ', 'ỵ'],
];

const VOWEL_TABLE_UPPER: [[char; 6]; 12] = [
    ['A', 'Á', 'À', 'Ả', 'Ã', 'Ạ'],
    ['Ă', 'Ắ', 'Ằ', 'Ẳ', 'Ẵ', 'Ặ'],
    ['Â', 'Ấ', 'Ầ', 'Ẩ', 'Ẫ', 'Ậ'],
    ['E', 'É', 'È', 'Ẻ', 'Ẽ', 'Ẹ'],
    ['Ê', 'Ế', 'Ề', 'Ể', 'Ễ', 'Ệ'],
    ['I', 'Í', 'Ì', 'Ỉ', 'Ĩ', 'Ị'],
    ['O', 'Ó', 'Ò', 'Ỏ', 'Õ', 'Ọ'],
    ['Ô', 'Ố', 'Ồ', 'Ổ', 'Ỗ', 'Ộ'],
    ['Ơ', 'Ớ', 'Ờ', 'Ở', 'Ỡ', 'Ợ'],
    ['U', 'Ú', 'Ù', 'Ủ', 'Ũ', 'Ụ'],
    ['Ư', 'Ứ', 'Ừ', 'Ử', 'Ữ', 'Ự'],
    ['Y', 'Ý', 'Ỳ', 'Ỷ', 'Ỹ', 'Ỵ'],
];

const fn compose_vowel(vowel: BaseVowel, tone: ToneMark, uppercase: bool) -> char {
    let row = vowel as usize;
    let col = tone as usize;
    if uppercase {
        VOWEL_TABLE_UPPER[row][col]
    } else {
        VOWEL_TABLE_LOWER[row][col]
    }
}

const fn apply_consonant_case(ch: char, uppercase: bool) -> char {
    if !uppercase {
        return ch;
    }
    if ch == 'đ' {
        return 'Đ';
    }
    ch.to_ascii_uppercase()
}

fn resolve_tone_slot(syllable: &Syllable, tone_rule: ToneRule) -> ToneSlot {
    if matches!(syllable.tone, ToneMark::Ngang) {
        return ToneSlot::None;
    }

    if matches!(syllable.nucleus, Nucleus::None) {
        if matches!(syllable.initial, InitialConsonant::Gi)
            && matches!(syllable.medial, Medial::None)
        {
            return ToneSlot::GiVowel;
        }
        return ToneSlot::None;
    }

    match syllable.nucleus {
        Nucleus::DoubleO | Nucleus::Ie | Nucleus::Ye | Nucleus::Uo | Nucleus::UoHorn => {
            ToneSlot::NucleusSecond
        }
        Nucleus::IePlain | Nucleus::YePlain => {
            if !matches!(syllable.final_consonant, FinalConsonant::None) {
                ToneSlot::NucleusSecond
            } else {
                ToneSlot::NucleusFirst
            }
        }
        Nucleus::Ia | Nucleus::Ya | Nucleus::Ua | Nucleus::UaHorn => ToneSlot::NucleusFirst,
        _ => {
            if matches!(syllable.medial, Medial::None) {
                return ToneSlot::NucleusFirst;
            }

            if syllable.nucleus.has_diacritic()
                || !matches!(syllable.final_consonant, FinalConsonant::None)
            {
                return ToneSlot::NucleusFirst;
            }

            match tone_rule {
                ToneRule::Modern => ToneSlot::NucleusFirst,
                ToneRule::Traditional => ToneSlot::Medial,
            }
        }
    }
}

fn nucleus_vowels(nucleus: Nucleus) -> (Option<BaseVowel>, Option<BaseVowel>) {
    match nucleus {
        Nucleus::None => (None, None),
        Nucleus::A => (Some(BaseVowel::A), None),
        Nucleus::Aw => (Some(BaseVowel::Aw), None),
        Nucleus::Aa => (Some(BaseVowel::Aa), None),
        Nucleus::E => (Some(BaseVowel::E), None),
        Nucleus::Ee => (Some(BaseVowel::Ee), None),
        Nucleus::I => (Some(BaseVowel::I), None),
        Nucleus::Y => (Some(BaseVowel::Y), None),
        Nucleus::O => (Some(BaseVowel::O), None),
        Nucleus::Oo => (Some(BaseVowel::Oo), None),
        Nucleus::Ow => (Some(BaseVowel::Ow), None),
        Nucleus::DoubleO => (Some(BaseVowel::O), Some(BaseVowel::O)),
        Nucleus::U => (Some(BaseVowel::U), None),
        Nucleus::Uw => (Some(BaseVowel::Uw), None),
        Nucleus::Ia => (Some(BaseVowel::I), Some(BaseVowel::A)),
        Nucleus::IePlain => (Some(BaseVowel::I), Some(BaseVowel::E)),
        Nucleus::Ie => (Some(BaseVowel::I), Some(BaseVowel::Ee)),
        Nucleus::Ya => (Some(BaseVowel::Y), Some(BaseVowel::A)),
        Nucleus::YePlain => (Some(BaseVowel::Y), Some(BaseVowel::E)),
        Nucleus::Ye => (Some(BaseVowel::Y), Some(BaseVowel::Ee)),
        Nucleus::Ua => (Some(BaseVowel::U), Some(BaseVowel::A)),
        Nucleus::Uo => (Some(BaseVowel::U), Some(BaseVowel::Oo)),
        Nucleus::UaHorn => (Some(BaseVowel::Uw), Some(BaseVowel::A)),
        Nucleus::UoHorn => (Some(BaseVowel::Uw), Some(BaseVowel::Ow)),
    }
}

pub fn render_syllable(
    syllable: &Syllable,
    tone_rule: ToneRule,
    out: &mut [char; MAX_WORD_LEN],
) -> usize {
    let mut len = 0usize;
    let tone_slot = resolve_tone_slot(syllable, tone_rule);

    let initial_chars = syllable.initial.as_lowercase_chars();
    for (idx, &ch) in initial_chars.iter().enumerate() {
        let upper = syllable.case.initial[idx];
        let rendered = if idx == 1 && matches!(tone_slot, ToneSlot::GiVowel) {
            compose_vowel(BaseVowel::I, syllable.tone, upper)
        } else {
            apply_consonant_case(ch, upper)
        };
        out[len] = rendered;
        len += 1;
    }

    match syllable.medial {
        Medial::None => {}
        Medial::O => {
            let tone = if matches!(tone_slot, ToneSlot::Medial) {
                syllable.tone
            } else {
                ToneMark::Ngang
            };
            out[len] = compose_vowel(BaseVowel::O, tone, syllable.case.medial);
            len += 1;
        }
        Medial::U => {
            let tone = if matches!(tone_slot, ToneSlot::Medial) {
                syllable.tone
            } else {
                ToneMark::Ngang
            };
            out[len] = compose_vowel(BaseVowel::U, tone, syllable.case.medial);
            len += 1;
        }
    }

    let (first_v, second_v) = nucleus_vowels(syllable.nucleus);
    if let Some(v1) = first_v {
        let tone = if matches!(tone_slot, ToneSlot::NucleusFirst) {
            syllable.tone
        } else {
            ToneMark::Ngang
        };
        out[len] = compose_vowel(v1, tone, syllable.case.nucleus[0]);
        len += 1;
    }
    if let Some(v2) = second_v {
        let tone = if matches!(tone_slot, ToneSlot::NucleusSecond) {
            syllable.tone
        } else {
            ToneMark::Ngang
        };
        out[len] = compose_vowel(v2, tone, syllable.case.nucleus[1]);
        len += 1;
    }

    let final_chars = syllable.final_consonant.as_lowercase_chars();
    for (idx, &ch) in final_chars.iter().enumerate() {
        out[len] = apply_consonant_case(ch, syllable.case.final_consonant[idx]);
        len += 1;
    }

    len
}

// chỉ xóa phần hậu tố thay đổi để tránh làm nháy popup gợi ý trong trình duyệt và ide
pub fn compute_minimal_diff(displayed: &DisplayedBuffer, target: &[char]) -> KeyAction {
    let current = displayed.as_slice();
    let common = current
        .iter()
        .zip(target.iter())
        .take_while(|(a, b)| a == b)
        .count();

    let backspaces = (current.len().saturating_sub(common)) as u8;
    let suffix = &target[common..];

    KeyAction::Commit {
        backspaces,
        text: InlineText::from_chars(suffix),
    }
}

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

pub(crate) fn is_tone_on_medial(syllable: &Syllable, tone_rule: ToneRule) -> bool {
    matches!(resolve_tone_slot(syllable, tone_rule), ToneSlot::Medial)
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

const TONE_BY_COL: [ToneMark; 6] = [
    ToneMark::Ngang,
    ToneMark::Sac,
    ToneMark::Huyen,
    ToneMark::Hoi,
    ToneMark::Nga,
    ToneMark::Nang,
];

const VOWEL_BY_ROW: [BaseVowel; 12] = [
    BaseVowel::A,
    BaseVowel::Aw,
    BaseVowel::Aa,
    BaseVowel::E,
    BaseVowel::Ee,
    BaseVowel::I,
    BaseVowel::O,
    BaseVowel::Oo,
    BaseVowel::Ow,
    BaseVowel::U,
    BaseVowel::Uw,
    BaseVowel::Y,
];

#[derive(Clone, Copy)]
struct DecodedVowel {
    base: BaseVowel,
    tone: ToneMark,
    upper: bool,
}

fn decode_vowel(ch: char) -> Option<DecodedVowel> {
    for (row, &base) in VOWEL_BY_ROW.iter().enumerate() {
        for (col, &tone) in TONE_BY_COL.iter().enumerate() {
            if VOWEL_TABLE_LOWER[row][col] == ch {
                return Some(DecodedVowel {
                    base,
                    tone,
                    upper: false,
                });
            }
            if VOWEL_TABLE_UPPER[row][col] == ch {
                return Some(DecodedVowel {
                    base,
                    tone,
                    upper: true,
                });
            }
        }
    }
    None
}

// giải mã trực tiếp chuỗi hiển thị trên màn hình về Syllable để khôi phục gõ dấu sau khi backspace
pub(crate) fn parse_displayed_syllable(chars: &[char]) -> Option<Syllable> {
    if chars.is_empty() || chars.len() > 8 {
        return None;
    }

    let mut syllable = Syllable::default();
    let mut idx = 0usize;
    let mut gi_tone = ToneMark::Ngang;

    if let Some((init, consumed, tone, init_cases)) = parse_initial(chars) {
        syllable.initial = init;
        syllable.case.initial = init_cases;
        gi_tone = tone;
        idx = consumed;
    }

    let mut vowels = [DecodedVowel {
        base: BaseVowel::A,
        tone: ToneMark::Ngang,
        upper: false,
    }; 3];
    let mut vlen = 0usize;
    while idx < chars.len() {
        let Some(v) = decode_vowel(chars[idx]) else {
            break;
        };
        if vlen >= vowels.len() {
            return None;
        }
        vowels[vlen] = v;
        vlen += 1;
        idx += 1;
    }

    let mut total_tone = gi_tone;
    for v in &vowels[..vlen] {
        if !matches!(v.tone, ToneMark::Ngang) {
            if !matches!(total_tone, ToneMark::Ngang) {
                return None;
            }
            total_tone = v.tone;
        }
    }
    syllable.tone = total_tone;

    if vlen == 0 {
        if !matches!(
            syllable.initial,
            InitialConsonant::Gi | InitialConsonant::Qu
        ) && idx < chars.len()
        {
            return None;
        }
        if idx < chars.len() {
            if matches!(syllable.initial, InitialConsonant::Qu) {
                return None;
            }
            let (fin, fin_cases, consumed) = parse_final(&chars[idx..])?;
            syllable.final_consonant = fin;
            syllable.case.final_consonant = fin_cases;
            idx += consumed;
        }
        return (idx == chars.len()).then_some(syllable);
    }

    let (medial, nucleus, vowel_final, medial_upper, nuc_upper, vf_upper) =
        map_vowels(&vowels[..vlen])?;
    syllable.medial = medial;
    syllable.nucleus = nucleus;
    syllable.case.medial = medial_upper;
    syllable.case.nucleus = nuc_upper;

    if let Some(fin) = vowel_final {
        if idx < chars.len() {
            return None;
        }
        syllable.final_consonant = fin;
        syllable.case.final_consonant[0] = vf_upper;
        return Some(syllable);
    }

    if idx < chars.len() {
        let (fin, fin_cases, consumed) = parse_final(&chars[idx..])?;
        syllable.final_consonant = fin;
        syllable.case.final_consonant = fin_cases;
        idx += consumed;
    }

    (idx == chars.len()).then_some(syllable)
}

fn parse_initial(chars: &[char]) -> Option<(InitialConsonant, usize, ToneMark, [bool; 3])> {
    let c0 = chars[0];
    if c0 == 'đ' || c0 == 'Đ' {
        return Some((
            InitialConsonant::Dd,
            1,
            ToneMark::Ngang,
            [c0 == 'Đ', false, false],
        ));
    }
    if !c0.is_ascii_alphabetic() || decode_vowel(c0).is_some() {
        return None;
    }

    let l0 = c0.to_ascii_lowercase();
    let u0 = c0.is_ascii_uppercase();

    if chars.len() >= 3
        && l0 == 'n'
        && chars[1].eq_ignore_ascii_case(&'g')
        && chars[2].eq_ignore_ascii_case(&'h')
    {
        return Some((
            InitialConsonant::Ngh,
            3,
            ToneMark::Ngang,
            [
                u0,
                chars[1].is_ascii_uppercase(),
                chars[2].is_ascii_uppercase(),
            ],
        ));
    }

    if chars.len() >= 2 {
        let c1 = chars[1];
        if l0 == 'g'
            && let Some(v) = decode_vowel(c1)
            && matches!(v.base, BaseVowel::I)
        {
            return Some((InitialConsonant::Gi, 2, v.tone, [u0, v.upper, false]));
        }
        let l1 = c1.to_ascii_lowercase();
        let u1 = c1.is_ascii_uppercase();
        if let Some(init) = match (l0, l1) {
            ('c', 'h') => Some(InitialConsonant::Ch),
            ('g', 'h') => Some(InitialConsonant::Gh),
            ('k', 'h') => Some(InitialConsonant::Kh),
            ('n', 'g') => Some(InitialConsonant::Ng),
            ('n', 'h') => Some(InitialConsonant::Nh),
            ('p', 'h') => Some(InitialConsonant::Ph),
            ('q', 'u') => Some(InitialConsonant::Qu),
            ('t', 'h') => Some(InitialConsonant::Th),
            ('t', 'r') => Some(InitialConsonant::Tr),
            _ => None,
        } {
            return Some((init, 2, ToneMark::Ngang, [u0, u1, false]));
        }
    }

    let init = match l0 {
        'b' => InitialConsonant::B,
        'c' => InitialConsonant::C,
        'd' => InitialConsonant::D,
        'g' => InitialConsonant::G,
        'h' => InitialConsonant::H,
        'k' => InitialConsonant::K,
        'l' => InitialConsonant::L,
        'm' => InitialConsonant::M,
        'n' => InitialConsonant::N,
        'p' => InitialConsonant::P,
        'q' => InitialConsonant::Q,
        'r' => InitialConsonant::R,
        's' => InitialConsonant::S,
        't' => InitialConsonant::T,
        'v' => InitialConsonant::V,
        'x' => InitialConsonant::X,
        _ => return None,
    };
    Some((init, 1, ToneMark::Ngang, [u0, false, false]))
}

type MappedVowels = (
    Medial,
    Nucleus,
    Option<FinalConsonant>,
    bool,
    [bool; 2],
    bool,
);

fn map_vowels(vowels: &[DecodedVowel]) -> Option<MappedVowels> {
    match vowels {
        [v0] => {
            let nuc = match v0.base {
                BaseVowel::A => Nucleus::A,
                BaseVowel::Aw => Nucleus::Aw,
                BaseVowel::Aa => Nucleus::Aa,
                BaseVowel::E => Nucleus::E,
                BaseVowel::Ee => Nucleus::Ee,
                BaseVowel::I => Nucleus::I,
                BaseVowel::O => Nucleus::O,
                BaseVowel::Oo => Nucleus::Oo,
                BaseVowel::Ow => Nucleus::Ow,
                BaseVowel::U => Nucleus::U,
                BaseVowel::Uw => Nucleus::Uw,
                BaseVowel::Y => Nucleus::Y,
            };
            Some((Medial::None, nuc, None, false, [v0.upper, false], false))
        }
        [v0, v1] => {
            if let Some((nuc, fin)) = map_two_plain_or_diphthong(v0, v1) {
                if fin.is_some() {
                    return Some((Medial::None, nuc, fin, false, [v0.upper, false], v1.upper));
                }
                return Some((Medial::None, nuc, None, false, [v0.upper, v1.upper], false));
            }
            if matches!(v0.base, BaseVowel::O | BaseVowel::U) && matches!(v0.tone, ToneMark::Ngang)
                || (matches!(v0.base, BaseVowel::O | BaseVowel::U)
                    && matches!(
                        v1.base,
                        BaseVowel::A
                            | BaseVowel::Aw
                            | BaseVowel::Aa
                            | BaseVowel::E
                            | BaseVowel::Ee
                            | BaseVowel::O
                            | BaseVowel::Ow
                            | BaseVowel::Y
                    ))
            {
                let medial = if matches!(v0.base, BaseVowel::O) {
                    Medial::O
                } else {
                    Medial::U
                };
                let nuc = match (medial, v1.base) {
                    (Medial::O, BaseVowel::A) => Nucleus::A,
                    (Medial::O, BaseVowel::Aw) => Nucleus::Aw,
                    (Medial::O, BaseVowel::E) => Nucleus::E,
                    (Medial::O, BaseVowel::Ee) => Nucleus::Ee,
                    (Medial::U, BaseVowel::Aa) => Nucleus::Aa,
                    (Medial::U, BaseVowel::E) => Nucleus::E,
                    (Medial::U, BaseVowel::Ee) => Nucleus::Ee,
                    (Medial::U, BaseVowel::Y) => Nucleus::Y,
                    (Medial::U, BaseVowel::O) => Nucleus::O,
                    (Medial::U, BaseVowel::Ow) => Nucleus::Ow,
                    _ => return None,
                };
                return Some((medial, nuc, None, v0.upper, [v1.upper, false], false));
            }
            None
        }
        [v0, v1, v2] => {
            if matches!(v0.base, BaseVowel::Uw) && matches!(v1.base, BaseVowel::Ow) {
                let fin = match v2.base {
                    BaseVowel::I => FinalConsonant::I,
                    BaseVowel::U => FinalConsonant::U,
                    _ => return None,
                };
                return Some((
                    Medial::None,
                    Nucleus::UoHorn,
                    Some(fin),
                    false,
                    [v0.upper, v1.upper],
                    v2.upper,
                ));
            }
            if let Some((nuc, fin)) = match (v0.base, v1.base, v2.base) {
                (BaseVowel::I, BaseVowel::E, BaseVowel::U) => {
                    Some((Nucleus::IePlain, FinalConsonant::U))
                }
                (BaseVowel::I, BaseVowel::Ee, BaseVowel::U) => {
                    Some((Nucleus::Ie, FinalConsonant::U))
                }
                (BaseVowel::Y, BaseVowel::E, BaseVowel::U) => {
                    Some((Nucleus::YePlain, FinalConsonant::U))
                }
                (BaseVowel::Y, BaseVowel::Ee, BaseVowel::U) => {
                    Some((Nucleus::Ye, FinalConsonant::U))
                }
                _ => None,
            } {
                return Some((
                    Medial::None,
                    nuc,
                    Some(fin),
                    false,
                    [v0.upper, v1.upper],
                    v2.upper,
                ));
            }

            let medial = match v0.base {
                BaseVowel::O => Medial::O,
                BaseVowel::U => Medial::U,
                _ => return None,
            };
            let (nuc, fin) = map_medial_tail(medial, v1.base, v2.base)?;
            let Some(fin) = fin else {
                return Some((medial, nuc, None, v0.upper, [v1.upper, v2.upper], false));
            };
            if !matches!(v2.tone, ToneMark::Ngang) {
                return None;
            }
            Some((
                medial,
                nuc,
                Some(fin),
                v0.upper,
                [v1.upper, false],
                v2.upper,
            ))
        }
        _ => None,
    }
}

fn map_two_plain_or_diphthong(
    v0: &DecodedVowel,
    v1: &DecodedVowel,
) -> Option<(Nucleus, Option<FinalConsonant>)> {
    if let Some(nuc) = match (v0.base, v1.base) {
        (BaseVowel::O, BaseVowel::O) if matches!(v0.tone, ToneMark::Ngang) => {
            Some(Nucleus::DoubleO)
        }
        (BaseVowel::U, BaseVowel::A) => Some(Nucleus::Ua),
        (BaseVowel::U, BaseVowel::Oo) => Some(Nucleus::Uo),
        (BaseVowel::Uw, BaseVowel::A) => Some(Nucleus::UaHorn),
        (BaseVowel::Uw, BaseVowel::Ow) => Some(Nucleus::UoHorn),
        (BaseVowel::I, BaseVowel::A) => Some(Nucleus::Ia),
        (BaseVowel::I, BaseVowel::E) => Some(Nucleus::IePlain),
        (BaseVowel::I, BaseVowel::Ee) => Some(Nucleus::Ie),
        (BaseVowel::Y, BaseVowel::A) => Some(Nucleus::Ya),
        (BaseVowel::Y, BaseVowel::E) => Some(Nucleus::YePlain),
        (BaseVowel::Y, BaseVowel::Ee) => Some(Nucleus::Ye),
        _ => None,
    } {
        return Some((nuc, None));
    }

    if !matches!(v1.tone, ToneMark::Ngang) {
        return None;
    }

    match (v0.base, v1.base) {
        (BaseVowel::O, BaseVowel::I) => Some((Nucleus::O, Some(FinalConsonant::I))),
        (BaseVowel::Oo, BaseVowel::I) => Some((Nucleus::Oo, Some(FinalConsonant::I))),
        (BaseVowel::Ow, BaseVowel::I) => Some((Nucleus::Ow, Some(FinalConsonant::I))),
        (BaseVowel::U, BaseVowel::I) => Some((Nucleus::U, Some(FinalConsonant::I))),
        (BaseVowel::U, BaseVowel::U) => Some((Nucleus::U, Some(FinalConsonant::U))),
        (BaseVowel::Uw, BaseVowel::I) => Some((Nucleus::Uw, Some(FinalConsonant::I))),
        (BaseVowel::Uw, BaseVowel::U) => Some((Nucleus::Uw, Some(FinalConsonant::U))),
        (BaseVowel::I, BaseVowel::U) => Some((Nucleus::I, Some(FinalConsonant::U))),
        (BaseVowel::Y, BaseVowel::U) => Some((Nucleus::Y, Some(FinalConsonant::U))),
        (BaseVowel::A, BaseVowel::I) => Some((Nucleus::A, Some(FinalConsonant::I))),
        (BaseVowel::Aa, BaseVowel::I) => Some((Nucleus::Aa, Some(FinalConsonant::I))),
        (BaseVowel::A, BaseVowel::Y) => Some((Nucleus::A, Some(FinalConsonant::Y))),
        (BaseVowel::Aa, BaseVowel::Y) => Some((Nucleus::Aa, Some(FinalConsonant::Y))),
        (BaseVowel::A, BaseVowel::O) => Some((Nucleus::A, Some(FinalConsonant::O))),
        (BaseVowel::E, BaseVowel::O) => Some((Nucleus::E, Some(FinalConsonant::O))),
        (BaseVowel::A, BaseVowel::U) => Some((Nucleus::A, Some(FinalConsonant::U))),
        (BaseVowel::Aa, BaseVowel::U) => Some((Nucleus::Aa, Some(FinalConsonant::U))),
        (BaseVowel::E, BaseVowel::U) => Some((Nucleus::E, Some(FinalConsonant::U))),
        (BaseVowel::Ee, BaseVowel::U) => Some((Nucleus::Ee, Some(FinalConsonant::U))),
        _ => None,
    }
}

fn map_medial_tail(
    medial: Medial,
    b1: BaseVowel,
    b2: BaseVowel,
) -> Option<(Nucleus, Option<FinalConsonant>)> {
    match (medial, b1, b2) {
        (Medial::O, BaseVowel::A, BaseVowel::I) => Some((Nucleus::A, Some(FinalConsonant::I))),
        (Medial::O, BaseVowel::A, BaseVowel::Y) => Some((Nucleus::A, Some(FinalConsonant::Y))),
        (Medial::O, BaseVowel::A, BaseVowel::O) => Some((Nucleus::A, Some(FinalConsonant::O))),
        (Medial::O, BaseVowel::A, BaseVowel::U) => Some((Nucleus::A, Some(FinalConsonant::U))),
        (Medial::O, BaseVowel::E, BaseVowel::O) => Some((Nucleus::E, Some(FinalConsonant::O))),
        (Medial::O, BaseVowel::E, BaseVowel::U) => Some((Nucleus::E, Some(FinalConsonant::U))),
        (Medial::O, BaseVowel::Ee, BaseVowel::U) => Some((Nucleus::Ee, Some(FinalConsonant::U))),
        (Medial::U, BaseVowel::A, BaseVowel::I) => Some((Nucleus::A, Some(FinalConsonant::I))),
        (Medial::U, BaseVowel::A, BaseVowel::Y) => Some((Nucleus::A, Some(FinalConsonant::Y))),
        (Medial::U, BaseVowel::A, BaseVowel::U) => Some((Nucleus::A, Some(FinalConsonant::U))),
        (Medial::U, BaseVowel::Aa, BaseVowel::I) => Some((Nucleus::Aa, Some(FinalConsonant::I))),
        (Medial::U, BaseVowel::Aa, BaseVowel::Y) => Some((Nucleus::Aa, Some(FinalConsonant::Y))),
        (Medial::U, BaseVowel::Aa, BaseVowel::U) => Some((Nucleus::Aa, Some(FinalConsonant::U))),
        (Medial::U, BaseVowel::E, BaseVowel::U) => Some((Nucleus::E, Some(FinalConsonant::U))),
        (Medial::U, BaseVowel::Ee, BaseVowel::U) => Some((Nucleus::Ee, Some(FinalConsonant::U))),
        (Medial::U, BaseVowel::O, BaseVowel::I) => Some((Nucleus::O, Some(FinalConsonant::I))),
        (Medial::U, BaseVowel::O, BaseVowel::U) => Some((Nucleus::O, Some(FinalConsonant::U))),
        (Medial::U, BaseVowel::Y, BaseVowel::A) => Some((Nucleus::Ya, None)),
        (Medial::U, BaseVowel::Y, BaseVowel::E) => Some((Nucleus::YePlain, None)),
        (Medial::U, BaseVowel::Y, BaseVowel::Ee) => Some((Nucleus::Ye, None)),
        (Medial::U, BaseVowel::Y, BaseVowel::U) => Some((Nucleus::Y, Some(FinalConsonant::U))),
        _ => None,
    }
}

fn parse_final(chars: &[char]) -> Option<(FinalConsonant, [bool; 2], usize)> {
    if chars.is_empty() || chars.len() > 2 {
        return None;
    }
    let c0 = chars[0];
    if !c0.is_ascii_alphabetic() {
        return None;
    }
    let l0 = c0.to_ascii_lowercase();
    let u0 = c0.is_ascii_uppercase();

    if chars.len() == 2 {
        let c1 = chars[1];
        if !c1.is_ascii_alphabetic() {
            return None;
        }
        let l1 = c1.to_ascii_lowercase();
        let u1 = c1.is_ascii_uppercase();
        let fin = match (l0, l1) {
            ('n', 'g') => FinalConsonant::Ng,
            ('n', 'h') => FinalConsonant::Nh,
            ('c', 'h') => FinalConsonant::Ch,
            _ => return None,
        };
        return Some((fin, [u0, u1], 2));
    }

    let fin = match l0 {
        'm' => FinalConsonant::M,
        'n' => FinalConsonant::N,
        'p' => FinalConsonant::P,
        't' => FinalConsonant::T,
        'c' => FinalConsonant::C,
        _ => return None,
    };
    Some((fin, [u0, false], 1))
}

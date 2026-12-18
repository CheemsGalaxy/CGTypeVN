pub mod telex;
pub mod vni;

use crate::config::{EngineConfig, InputMethod};
use crate::syllable::{FinalConsonant, InitialConsonant, Medial, Nucleus, Syllable, ToneMark};
use crate::validation;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModifyOutcome {
    Applied,
    Undone,
    NotApplicable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepOutcome {
    Updated,
    // người dùng gõ lặp phím biến âm hoặc dấu nên trả lại ký tự gốc và thoát chế độ biến đổi
    Undone(char),
    Invalid,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ParserFlags {
    // ghi nhận ươ được tự động nâng từ ư+o để không bị hủy khi người dùng gõ thêm w theo thói quen duwowng
    pub auto_horn_o: bool,
    // ghi nhận ư được tạo từ w đơn lẻ để gõ lặp w trả lại đúng ký tự w
    pub standalone_w: bool,
}

impl ParserFlags {
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

pub fn step_char(
    syllable: &mut Syllable,
    flags: &mut ParserFlags,
    ch: char,
    config: &EngineConfig,
) -> StepOutcome {
    match config.input_method {
        InputMethod::Telex => telex::step(syllable, flags, ch, config),
        InputMethod::Vni => vni::step(syllable, flags, ch, config),
    }
}

pub(crate) fn apply_tone(
    syllable: &mut Syllable,
    tone: ToneMark,
    config: &EngineConfig,
) -> ModifyOutcome {
    if !syllable.has_vowel() {
        return ModifyOutcome::NotApplicable;
    }
    if !config.free_tone_marking && !matches!(syllable.final_consonant, FinalConsonant::None) {
        return ModifyOutcome::NotApplicable;
    }

    if matches!(tone, ToneMark::Ngang) {
        if !matches!(syllable.tone, ToneMark::Ngang) {
            syllable.tone = ToneMark::Ngang;
            return ModifyOutcome::Applied;
        }
        return ModifyOutcome::NotApplicable;
    }

    if syllable.tone == tone {
        syllable.tone = ToneMark::Ngang;
        return ModifyOutcome::Undone;
    }

    if !validation::can_apply_tone(syllable, tone, config.spell_check) {
        return ModifyOutcome::NotApplicable;
    }

    syllable.tone = tone;
    ModifyOutcome::Applied
}

pub(crate) fn apply_bar_d(syllable: &mut Syllable, config: &EngineConfig) -> ModifyOutcome {
    if !config.free_tone_marking
        && (!matches!(syllable.medial, Medial::None)
            || !matches!(syllable.nucleus, Nucleus::None)
            || !matches!(syllable.final_consonant, FinalConsonant::None))
    {
        return ModifyOutcome::NotApplicable;
    }

    match syllable.initial {
        InitialConsonant::D => {
            syllable.initial = InitialConsonant::Dd;
            ModifyOutcome::Applied
        }
        InitialConsonant::Dd => {
            syllable.initial = InitialConsonant::D;
            ModifyOutcome::Undone
        }
        _ => ModifyOutcome::NotApplicable,
    }
}

pub(crate) fn apply_circumflex_a(syllable: &mut Syllable, config: &EngineConfig) -> ModifyOutcome {
    if !config.free_tone_marking && !matches!(syllable.final_consonant, FinalConsonant::None) {
        return ModifyOutcome::NotApplicable;
    }

    match (syllable.medial, syllable.nucleus) {
        (Medial::None, Nucleus::A | Nucleus::Aw) | (Medial::U, Nucleus::A | Nucleus::Aw) => {
            syllable.nucleus = Nucleus::Aa;
            ModifyOutcome::Applied
        }
        (Medial::None, Nucleus::Aa) => {
            syllable.nucleus = Nucleus::A;
            ModifyOutcome::Undone
        }
        (Medial::None, Nucleus::Ua) => {
            syllable.medial = Medial::U;
            syllable.nucleus = Nucleus::Aa;
            syllable.case.medial = syllable.case.nucleus[0];
            syllable.case.nucleus[0] = syllable.case.nucleus[1];
            syllable.case.nucleus[1] = false;
            ModifyOutcome::Applied
        }
        (Medial::U, Nucleus::Aa) => {
            if matches!(syllable.final_consonant, FinalConsonant::None) {
                syllable.medial = Medial::None;
                syllable.nucleus = Nucleus::Ua;
                syllable.case.nucleus[1] = syllable.case.nucleus[0];
                syllable.case.nucleus[0] = syllable.case.medial;
                syllable.case.medial = false;
            } else {
                syllable.nucleus = Nucleus::A;
            }
            ModifyOutcome::Undone
        }
        _ => ModifyOutcome::NotApplicable,
    }
}

pub(crate) fn apply_circumflex_e(syllable: &mut Syllable, config: &EngineConfig) -> ModifyOutcome {
    if !config.free_tone_marking && !matches!(syllable.final_consonant, FinalConsonant::None) {
        return ModifyOutcome::NotApplicable;
    }

    match syllable.nucleus {
        Nucleus::E => {
            syllable.nucleus = Nucleus::Ee;
            ModifyOutcome::Applied
        }
        Nucleus::Ee => {
            syllable.nucleus = Nucleus::E;
            ModifyOutcome::Undone
        }
        Nucleus::IePlain => {
            syllable.nucleus = Nucleus::Ie;
            ModifyOutcome::Applied
        }
        Nucleus::Ie => {
            syllable.nucleus = Nucleus::IePlain;
            ModifyOutcome::Undone
        }
        Nucleus::YePlain => {
            syllable.nucleus = Nucleus::Ye;
            ModifyOutcome::Applied
        }
        Nucleus::Ye => {
            syllable.nucleus = Nucleus::YePlain;
            ModifyOutcome::Undone
        }
        _ => ModifyOutcome::NotApplicable,
    }
}

pub(crate) fn apply_circumflex_o(
    syllable: &mut Syllable,
    config: &EngineConfig,
    telex_double_o: bool,
    is_upper: bool,
) -> ModifyOutcome {
    if !config.free_tone_marking && !matches!(syllable.final_consonant, FinalConsonant::None) {
        return ModifyOutcome::NotApplicable;
    }

    match (syllable.medial, syllable.nucleus) {
        (Medial::None, Nucleus::O | Nucleus::Ow) => {
            syllable.nucleus = Nucleus::Oo;
            ModifyOutcome::Applied
        }
        (Medial::None, Nucleus::Oo) => {
            if telex_double_o && matches!(syllable.final_consonant, FinalConsonant::None) {
                syllable.nucleus = Nucleus::DoubleO;
                syllable.case.nucleus[1] = is_upper;
                return ModifyOutcome::Applied;
            }
            syllable.nucleus = Nucleus::O;
            ModifyOutcome::Undone
        }
        (Medial::U, Nucleus::O | Nucleus::Ow) => {
            syllable.medial = Medial::None;
            syllable.nucleus = Nucleus::Uo;
            syllable.case.nucleus[1] = syllable.case.nucleus[0];
            syllable.case.nucleus[0] = syllable.case.medial;
            syllable.case.medial = false;
            ModifyOutcome::Applied
        }
        (Medial::None, Nucleus::Uo) => {
            syllable.medial = Medial::U;
            syllable.nucleus = Nucleus::O;
            syllable.case.medial = syllable.case.nucleus[0];
            syllable.case.nucleus[0] = syllable.case.nucleus[1];
            syllable.case.nucleus[1] = false;
            ModifyOutcome::Undone
        }
        (Medial::None, Nucleus::UoHorn) => {
            syllable.nucleus = Nucleus::Uo;
            ModifyOutcome::Applied
        }
        _ => ModifyOutcome::NotApplicable,
    }
}

pub(crate) fn apply_breve_a(syllable: &mut Syllable, config: &EngineConfig) -> ModifyOutcome {
    if !config.free_tone_marking && !matches!(syllable.final_consonant, FinalConsonant::None) {
        return ModifyOutcome::NotApplicable;
    }

    match syllable.nucleus {
        Nucleus::A | Nucleus::Aa => {
            syllable.nucleus = Nucleus::Aw;
            ModifyOutcome::Applied
        }
        Nucleus::Aw => {
            syllable.nucleus = Nucleus::A;
            ModifyOutcome::Undone
        }
        _ => ModifyOutcome::NotApplicable,
    }
}

pub(crate) fn apply_horn(
    syllable: &mut Syllable,
    flags: &mut ParserFlags,
    config: &EngineConfig,
    allow_breve_a: bool,
    allow_standalone_u: bool,
    is_upper: bool,
) -> ModifyOutcome {
    if allow_standalone_u
        && matches!(syllable.medial, Medial::None)
        && matches!(syllable.nucleus, Nucleus::None)
        && matches!(syllable.final_consonant, FinalConsonant::None)
        && !matches!(syllable.initial, InitialConsonant::Q)
    {
        syllable.nucleus = Nucleus::Uw;
        syllable.case.nucleus[0] = is_upper;
        flags.standalone_w = true;
        return ModifyOutcome::Applied;
    }

    if !config.free_tone_marking && !matches!(syllable.final_consonant, FinalConsonant::None) {
        return ModifyOutcome::NotApplicable;
    }

    match (syllable.medial, syllable.nucleus) {
        (Medial::U, Nucleus::O) => {
            if matches!(syllable.initial, InitialConsonant::H | InitialConsonant::Th)
                && matches!(syllable.final_consonant, FinalConsonant::None)
            {
                syllable.nucleus = Nucleus::Ow;
            } else {
                syllable.medial = Medial::None;
                syllable.nucleus = Nucleus::UoHorn;
                syllable.case.nucleus[1] = syllable.case.nucleus[0];
                syllable.case.nucleus[0] = syllable.case.medial;
                syllable.case.medial = false;
            }
            ModifyOutcome::Applied
        }
        (Medial::U, Nucleus::Ow) => {
            syllable.nucleus = Nucleus::O;
            ModifyOutcome::Undone
        }
        (Medial::None, Nucleus::Uo) => {
            syllable.nucleus = Nucleus::UoHorn;
            ModifyOutcome::Applied
        }
        (Medial::None, Nucleus::UoHorn) => {
            if flags.auto_horn_o {
                flags.auto_horn_o = false;
                return ModifyOutcome::Applied;
            }
            syllable.medial = Medial::U;
            syllable.nucleus = Nucleus::O;
            syllable.case.medial = syllable.case.nucleus[0];
            syllable.case.nucleus[0] = syllable.case.nucleus[1];
            syllable.case.nucleus[1] = false;
            ModifyOutcome::Undone
        }
        (Medial::None, Nucleus::Ua) => {
            syllable.nucleus = Nucleus::UaHorn;
            ModifyOutcome::Applied
        }
        (Medial::None, Nucleus::UaHorn) => {
            syllable.nucleus = Nucleus::Ua;
            ModifyOutcome::Undone
        }
        (_, Nucleus::O | Nucleus::Oo) => {
            syllable.nucleus = Nucleus::Ow;
            ModifyOutcome::Applied
        }
        (_, Nucleus::Ow) => {
            syllable.nucleus = Nucleus::O;
            ModifyOutcome::Undone
        }
        (Medial::None, Nucleus::U) => {
            syllable.nucleus = Nucleus::Uw;
            ModifyOutcome::Applied
        }
        (Medial::None, Nucleus::Uw) => {
            if flags.standalone_w {
                flags.standalone_w = false;
                syllable.nucleus = Nucleus::None;
                syllable.case.nucleus[0] = false;
            } else {
                syllable.nucleus = Nucleus::U;
            }
            ModifyOutcome::Undone
        }
        (_, Nucleus::A | Nucleus::Aa) if allow_breve_a => {
            syllable.nucleus = Nucleus::Aw;
            ModifyOutcome::Applied
        }
        (_, Nucleus::Aw) if allow_breve_a => {
            syllable.nucleus = Nucleus::A;
            ModifyOutcome::Undone
        }
        _ => ModifyOutcome::NotApplicable,
    }
}

pub(crate) fn append_letter(
    syllable: &mut Syllable,
    flags: &mut ParserFlags,
    ch: char,
    allow_double_o: bool,
) -> bool {
    if !ch.is_ascii_alphabetic() {
        return false;
    }

    let lower = ch.to_ascii_lowercase();
    let upper = ch.is_ascii_uppercase();

    if matches!(lower, 'a' | 'e' | 'i' | 'o' | 'u' | 'y') {
        return append_vowel(syllable, flags, lower, upper, allow_double_o);
    }

    if !syllable.has_vowel() {
        return append_initial_consonant(syllable, lower, upper);
    }

    append_final_consonant(syllable, lower, upper)
}

fn append_initial_consonant(syllable: &mut Syllable, lower: char, upper: bool) -> bool {
    match (syllable.initial, lower) {
        (InitialConsonant::None, 'b') => {
            syllable.initial = InitialConsonant::B;
            syllable.case.initial[0] = upper;
            true
        }
        (InitialConsonant::None, 'c') => {
            syllable.initial = InitialConsonant::C;
            syllable.case.initial[0] = upper;
            true
        }
        (InitialConsonant::None, 'd') => {
            syllable.initial = InitialConsonant::D;
            syllable.case.initial[0] = upper;
            true
        }
        (InitialConsonant::None, 'g') => {
            syllable.initial = InitialConsonant::G;
            syllable.case.initial[0] = upper;
            true
        }
        (InitialConsonant::None, 'h') => {
            syllable.initial = InitialConsonant::H;
            syllable.case.initial[0] = upper;
            true
        }
        (InitialConsonant::None, 'k') => {
            syllable.initial = InitialConsonant::K;
            syllable.case.initial[0] = upper;
            true
        }
        (InitialConsonant::None, 'l') => {
            syllable.initial = InitialConsonant::L;
            syllable.case.initial[0] = upper;
            true
        }
        (InitialConsonant::None, 'm') => {
            syllable.initial = InitialConsonant::M;
            syllable.case.initial[0] = upper;
            true
        }
        (InitialConsonant::None, 'n') => {
            syllable.initial = InitialConsonant::N;
            syllable.case.initial[0] = upper;
            true
        }
        (InitialConsonant::None, 'p') => {
            syllable.initial = InitialConsonant::P;
            syllable.case.initial[0] = upper;
            true
        }
        (InitialConsonant::None, 'q') => {
            syllable.initial = InitialConsonant::Q;
            syllable.case.initial[0] = upper;
            true
        }
        (InitialConsonant::None, 'r') => {
            syllable.initial = InitialConsonant::R;
            syllable.case.initial[0] = upper;
            true
        }
        (InitialConsonant::None, 's') => {
            syllable.initial = InitialConsonant::S;
            syllable.case.initial[0] = upper;
            true
        }
        (InitialConsonant::None, 't') => {
            syllable.initial = InitialConsonant::T;
            syllable.case.initial[0] = upper;
            true
        }
        (InitialConsonant::None, 'v') => {
            syllable.initial = InitialConsonant::V;
            syllable.case.initial[0] = upper;
            true
        }
        (InitialConsonant::None, 'x') => {
            syllable.initial = InitialConsonant::X;
            syllable.case.initial[0] = upper;
            true
        }
        (InitialConsonant::C, 'h') => {
            syllable.initial = InitialConsonant::Ch;
            syllable.case.initial[1] = upper;
            true
        }
        (InitialConsonant::G, 'h') => {
            syllable.initial = InitialConsonant::Gh;
            syllable.case.initial[1] = upper;
            true
        }
        (InitialConsonant::K, 'h') => {
            syllable.initial = InitialConsonant::Kh;
            syllable.case.initial[1] = upper;
            true
        }
        (InitialConsonant::N, 'g') => {
            syllable.initial = InitialConsonant::Ng;
            syllable.case.initial[1] = upper;
            true
        }
        (InitialConsonant::Ng, 'h') => {
            syllable.initial = InitialConsonant::Ngh;
            syllable.case.initial[2] = upper;
            true
        }
        (InitialConsonant::N, 'h') => {
            syllable.initial = InitialConsonant::Nh;
            syllable.case.initial[1] = upper;
            true
        }
        (InitialConsonant::P, 'h') => {
            syllable.initial = InitialConsonant::Ph;
            syllable.case.initial[1] = upper;
            true
        }
        (InitialConsonant::T, 'h') => {
            syllable.initial = InitialConsonant::Th;
            syllable.case.initial[1] = upper;
            true
        }
        (InitialConsonant::T, 'r') => {
            syllable.initial = InitialConsonant::Tr;
            syllable.case.initial[1] = upper;
            true
        }
        _ => false,
    }
}

fn append_vowel(
    syllable: &mut Syllable,
    flags: &mut ParserFlags,
    lower: char,
    upper: bool,
    allow_double_o: bool,
) -> bool {
    if !matches!(syllable.final_consonant, FinalConsonant::None) {
        return false;
    }

    if matches!(syllable.medial, Medial::None) && matches!(syllable.nucleus, Nucleus::None) {
        if matches!(syllable.initial, InitialConsonant::G) && lower == 'i' {
            syllable.initial = InitialConsonant::Gi;
            syllable.case.initial[1] = upper;
            return true;
        }
        if matches!(syllable.initial, InitialConsonant::Q) {
            if lower == 'u' {
                syllable.initial = InitialConsonant::Qu;
                syllable.case.initial[1] = upper;
                return true;
            }
            return false;
        }

        syllable.nucleus = match lower {
            'a' => Nucleus::A,
            'e' => Nucleus::E,
            'i' => Nucleus::I,
            'o' => Nucleus::O,
            'u' => Nucleus::U,
            'y' => Nucleus::Y,
            _ => return false,
        };
        syllable.case.nucleus[0] = upper;
        return true;
    }

    flags.standalone_w = false;

    match (syllable.medial, syllable.nucleus, lower) {
        (Medial::None, Nucleus::O, 'a') => {
            syllable.medial = Medial::O;
            syllable.nucleus = Nucleus::A;
            syllable.case.medial = syllable.case.nucleus[0];
            syllable.case.nucleus[0] = upper;
            true
        }
        (Medial::None, Nucleus::O, 'e') => {
            syllable.medial = Medial::O;
            syllable.nucleus = Nucleus::E;
            syllable.case.medial = syllable.case.nucleus[0];
            syllable.case.nucleus[0] = upper;
            true
        }
        (Medial::None, Nucleus::O, 'o') if allow_double_o => {
            syllable.nucleus = Nucleus::DoubleO;
            syllable.case.nucleus[1] = upper;
            true
        }
        (Medial::None, Nucleus::O | Nucleus::Oo | Nucleus::Ow, 'i') => {
            syllable.final_consonant = FinalConsonant::I;
            syllable.case.final_consonant[0] = upper;
            true
        }
        (Medial::None, Nucleus::Ua, 'y') => {
            // tách ua thành đệm u + âm chính a để nhận bán nguyên âm cuối y trong khuây/khuấy
            syllable.medial = Medial::U;
            syllable.nucleus = Nucleus::A;
            syllable.case.medial = syllable.case.nucleus[0];
            syllable.case.nucleus[0] = syllable.case.nucleus[1];
            syllable.case.nucleus[1] = false;
            syllable.final_consonant = FinalConsonant::Y;
            syllable.case.final_consonant[0] = upper;
            true
        }
        (Medial::None, Nucleus::Ua, 'i') => {
            syllable.medial = Medial::U;
            syllable.nucleus = Nucleus::A;
            syllable.case.medial = syllable.case.nucleus[0];
            syllable.case.nucleus[0] = syllable.case.nucleus[1];
            syllable.case.nucleus[1] = false;
            syllable.final_consonant = FinalConsonant::I;
            syllable.case.final_consonant[0] = upper;
            true
        }
        (Medial::None, Nucleus::U, 'a') => {
            syllable.nucleus = Nucleus::Ua;
            syllable.case.nucleus[1] = upper;
            true
        }
        (Medial::None, Nucleus::U, 'e') => {
            syllable.medial = Medial::U;
            syllable.nucleus = Nucleus::E;
            syllable.case.medial = syllable.case.nucleus[0];
            syllable.case.nucleus[0] = upper;
            true
        }
        (Medial::None, Nucleus::U, 'y') => {
            syllable.medial = Medial::U;
            syllable.nucleus = Nucleus::Y;
            syllable.case.medial = syllable.case.nucleus[0];
            syllable.case.nucleus[0] = upper;
            true
        }
        (Medial::None, Nucleus::U, 'o') => {
            syllable.medial = Medial::U;
            syllable.nucleus = Nucleus::O;
            syllable.case.medial = syllable.case.nucleus[0];
            syllable.case.nucleus[0] = upper;
            true
        }
        (Medial::None, Nucleus::U, 'i') => {
            syllable.final_consonant = FinalConsonant::I;
            syllable.case.final_consonant[0] = upper;
            true
        }
        (Medial::None, Nucleus::U, 'u') => {
            // cho phép gõ uu trước rồi thêm w/7 ở cuối để tạo ưu (cứu, lưu, hữu, cựu)
            syllable.final_consonant = FinalConsonant::U;
            syllable.case.final_consonant[0] = upper;
            true
        }
        (Medial::None, Nucleus::Uw, 'a') => {
            syllable.nucleus = Nucleus::UaHorn;
            syllable.case.nucleus[1] = upper;
            true
        }
        (Medial::None, Nucleus::Uw, 'o') => {
            syllable.nucleus = Nucleus::UoHorn;
            syllable.case.nucleus[1] = upper;
            flags.auto_horn_o = true;
            true
        }
        (Medial::None, Nucleus::Uw, 'i') => {
            syllable.final_consonant = FinalConsonant::I;
            syllable.case.final_consonant[0] = upper;
            true
        }
        (Medial::None, Nucleus::Uw, 'u') => {
            syllable.final_consonant = FinalConsonant::U;
            syllable.case.final_consonant[0] = upper;
            true
        }
        (Medial::None, Nucleus::I, 'a') => {
            syllable.nucleus = Nucleus::Ia;
            syllable.case.nucleus[1] = upper;
            true
        }
        (Medial::None, Nucleus::I, 'e') => {
            syllable.nucleus = Nucleus::IePlain;
            syllable.case.nucleus[1] = upper;
            true
        }
        (Medial::None, Nucleus::I, 'u') => {
            syllable.final_consonant = FinalConsonant::U;
            syllable.case.final_consonant[0] = upper;
            true
        }
        (Medial::None, Nucleus::Y, 'a') => {
            syllable.nucleus = Nucleus::Ya;
            syllable.case.nucleus[1] = upper;
            true
        }
        (Medial::None, Nucleus::Y, 'e') => {
            syllable.nucleus = Nucleus::YePlain;
            syllable.case.nucleus[1] = upper;
            true
        }
        (_, Nucleus::A | Nucleus::Aa, 'i') => {
            syllable.final_consonant = FinalConsonant::I;
            syllable.case.final_consonant[0] = upper;
            true
        }
        (_, Nucleus::A | Nucleus::Aa, 'y') => {
            syllable.final_consonant = FinalConsonant::Y;
            syllable.case.final_consonant[0] = upper;
            true
        }
        (_, Nucleus::A | Nucleus::E, 'o') => {
            syllable.final_consonant = FinalConsonant::O;
            syllable.case.final_consonant[0] = upper;
            true
        }
        (_, Nucleus::A | Nucleus::Aa | Nucleus::E | Nucleus::Ee, 'u') => {
            syllable.final_consonant = FinalConsonant::U;
            syllable.case.final_consonant[0] = upper;
            true
        }
        (_, Nucleus::IePlain | Nucleus::Ie | Nucleus::YePlain | Nucleus::Ye, 'u') => {
            syllable.final_consonant = FinalConsonant::U;
            syllable.case.final_consonant[0] = upper;
            true
        }
        (Medial::None, Nucleus::Uo | Nucleus::UoHorn, 'i') => {
            syllable.final_consonant = FinalConsonant::I;
            syllable.case.final_consonant[0] = upper;
            true
        }
        (Medial::None, Nucleus::UoHorn, 'u') => {
            syllable.final_consonant = FinalConsonant::U;
            syllable.case.final_consonant[0] = upper;
            true
        }
        (Medial::U, Nucleus::Y, 'a') => {
            syllable.nucleus = Nucleus::Ya;
            syllable.case.nucleus[1] = upper;
            true
        }
        (Medial::U, Nucleus::Y, 'e') => {
            syllable.nucleus = Nucleus::YePlain;
            syllable.case.nucleus[1] = upper;
            true
        }
        (_, Nucleus::Y, 'u') => {
            syllable.final_consonant = FinalConsonant::U;
            syllable.case.final_consonant[0] = upper;
            true
        }
        (Medial::U, Nucleus::O, 'i') => {
            syllable.final_consonant = FinalConsonant::I;
            syllable.case.final_consonant[0] = upper;
            true
        }
        (Medial::U, Nucleus::O, 'u') => {
            syllable.final_consonant = FinalConsonant::U;
            syllable.case.final_consonant[0] = upper;
            true
        }
        (Medial::U, Nucleus::Ow, 'i') => {
            promote_uo_horn(syllable);
            syllable.final_consonant = FinalConsonant::I;
            syllable.case.final_consonant[0] = upper;
            true
        }
        (Medial::U, Nucleus::Ow, 'u') => {
            promote_uo_horn(syllable);
            syllable.final_consonant = FinalConsonant::U;
            syllable.case.final_consonant[0] = upper;
            true
        }
        _ => false,
    }
}

fn append_final_consonant(syllable: &mut Syllable, lower: char, upper: bool) -> bool {
    let updated = match (syllable.final_consonant, lower) {
        (FinalConsonant::None, 'm') => {
            syllable.final_consonant = FinalConsonant::M;
            syllable.case.final_consonant[0] = upper;
            true
        }
        (FinalConsonant::None, 'n') => {
            syllable.final_consonant = FinalConsonant::N;
            syllable.case.final_consonant[0] = upper;
            true
        }
        (FinalConsonant::None, 'p') => {
            syllable.final_consonant = FinalConsonant::P;
            syllable.case.final_consonant[0] = upper;
            true
        }
        (FinalConsonant::None, 't') => {
            syllable.final_consonant = FinalConsonant::T;
            syllable.case.final_consonant[0] = upper;
            true
        }
        (FinalConsonant::None, 'c') => {
            syllable.final_consonant = FinalConsonant::C;
            syllable.case.final_consonant[0] = upper;
            true
        }
        (FinalConsonant::N, 'g') => {
            syllable.final_consonant = FinalConsonant::Ng;
            syllable.case.final_consonant[1] = upper;
            true
        }
        (FinalConsonant::N, 'h') => {
            syllable.final_consonant = FinalConsonant::Nh;
            syllable.case.final_consonant[1] = upper;
            true
        }
        (FinalConsonant::C, 'h') => {
            syllable.final_consonant = FinalConsonant::Ch;
            syllable.case.final_consonant[1] = upper;
            true
        }
        _ => false,
    };

    if updated
        && matches!(
            (syllable.medial, syllable.nucleus),
            (Medial::U, Nucleus::Ow)
        )
    {
        // vần đóng với uơ tự chuyển thành ươ để hỗ trợ chuỗi gõ thuowng -> thương
        promote_uo_horn(syllable);
    }

    updated
}

fn promote_uo_horn(syllable: &mut Syllable) {
    syllable.medial = Medial::None;
    syllable.nucleus = Nucleus::UoHorn;
    syllable.case.nucleus[1] = syllable.case.nucleus[0];
    syllable.case.nucleus[0] = syllable.case.medial;
    syllable.case.medial = false;
}

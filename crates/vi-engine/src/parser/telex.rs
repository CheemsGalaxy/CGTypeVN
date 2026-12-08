use crate::config::EngineConfig;
use crate::parser::{
    ModifyOutcome, ParserFlags, StepOutcome, append_letter, apply_bar_d, apply_circumflex_a,
    apply_circumflex_e, apply_circumflex_o, apply_horn, apply_tone,
};
use crate::syllable::{Syllable, ToneMark};

pub fn step(
    syllable: &mut Syllable,
    flags: &mut ParserFlags,
    ch: char,
    config: &EngineConfig,
) -> StepOutcome {
    let lower = ch.to_ascii_lowercase();
    let upper = ch.is_ascii_uppercase();

    let mod_outcome = match lower {
        's' => apply_tone(syllable, ToneMark::Sac, config),
        'f' => apply_tone(syllable, ToneMark::Huyen, config),
        'r' => apply_tone(syllable, ToneMark::Hoi, config),
        'x' => apply_tone(syllable, ToneMark::Nga, config),
        'j' => apply_tone(syllable, ToneMark::Nang, config),
        'z' => apply_tone(syllable, ToneMark::Ngang, config),
        'd' => apply_bar_d(syllable, config),
        'a' => apply_circumflex_a(syllable, config),
        'e' => apply_circumflex_e(syllable, config),
        'o' => apply_circumflex_o(syllable, config, true, upper),
        'w' => apply_horn(syllable, flags, config, true, config.smart_w, upper),
        _ => ModifyOutcome::NotApplicable,
    };

    match mod_outcome {
        ModifyOutcome::Applied => return StepOutcome::Updated,
        ModifyOutcome::Undone => return StepOutcome::Undone(ch),
        ModifyOutcome::NotApplicable => {}
    }

    if append_letter(syllable, flags, ch, false) {
        StepOutcome::Updated
    } else {
        StepOutcome::Invalid
    }
}

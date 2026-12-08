use crate::config::EngineConfig;
use crate::parser::{
    ModifyOutcome, ParserFlags, StepOutcome, append_letter, apply_bar_d, apply_breve_a,
    apply_circumflex_a, apply_circumflex_e, apply_circumflex_o, apply_horn, apply_tone,
};
use crate::syllable::{Syllable, ToneMark};

pub fn step(
    syllable: &mut Syllable,
    flags: &mut ParserFlags,
    ch: char,
    config: &EngineConfig,
) -> StepOutcome {
    let mod_outcome = match ch {
        '1' => apply_tone(syllable, ToneMark::Sac, config),
        '2' => apply_tone(syllable, ToneMark::Huyen, config),
        '3' => apply_tone(syllable, ToneMark::Hoi, config),
        '4' => apply_tone(syllable, ToneMark::Nga, config),
        '5' => apply_tone(syllable, ToneMark::Nang, config),
        '0' => apply_tone(syllable, ToneMark::Ngang, config),
        '6' => apply_vni_circumflex(syllable, config),
        '7' => apply_horn(syllable, flags, config, false, false, false),
        '8' => apply_breve_a(syllable, config),
        '9' => apply_bar_d(syllable, config),
        _ => ModifyOutcome::NotApplicable,
    };

    match mod_outcome {
        ModifyOutcome::Applied => return StepOutcome::Updated,
        ModifyOutcome::Undone => return StepOutcome::Undone(ch),
        ModifyOutcome::NotApplicable => {}
    }

    if append_letter(syllable, flags, ch, true) {
        StepOutcome::Updated
    } else {
        StepOutcome::Invalid
    }
}

fn apply_vni_circumflex(syllable: &mut Syllable, config: &EngineConfig) -> ModifyOutcome {
    let outcome = apply_circumflex_a(syllable, config);
    if outcome != ModifyOutcome::NotApplicable {
        return outcome;
    }
    let outcome = apply_circumflex_e(syllable, config);
    if outcome != ModifyOutcome::NotApplicable {
        return outcome;
    }
    apply_circumflex_o(syllable, config, false, false)
}

use vi_engine::{EngineConfig, InputMethod, KeyAction, KeyEvent, ToneRule, ViEngine};

fn feed_word(engine: &mut ViEngine, input: &str, out: &mut String) {
    out.clear();
    for ch in input.chars() {
        let action = if ch == '\x08' {
            engine.process_key(KeyEvent::Backspace)
        } else if ch == '\x1b' {
            engine.process_key(KeyEvent::Escape)
        } else {
            engine.process_key(KeyEvent::Char(ch))
        };

        match action {
            KeyAction::PassThrough => {
                if ch != '\x08' && ch != '\x1b' {
                    out.push(ch);
                }
            }
            KeyAction::Reset => {
                if ch == '\x08' {
                    out.pop();
                } else if ch != '\x1b' {
                    out.push(ch);
                }
            }
            KeyAction::Commit { backspaces, text } => {
                for _ in 0..backspaces {
                    out.pop();
                }
                for &c in text.as_slice() {
                    out.push(c);
                }
            }
        }
    }
}

#[test]
fn rapid_vietnamese_burst_stress_no_panics_or_corruption() {
    let words = [
        "tieengs",
        "vieetj",
        "truwowngf",
        "nguoowi",
        "khuyeen",
        "duwowng",
        "quoocs",
        "hoaf",
        "toans",
        "giuwowngf",
        "Vieetj",
        "TRUWOWNGF",
        "NGUOWIF",
        "nguyeexn",
        "thieen",
        "huwowng",
        "phuwowng",
        "chuwowng",
        "khuaayx",
        "ngoawcf",
        "uwas",
        "oaf",
        "uys",
        "password",
        "window",
        "keyboard",
        "localhost",
    ];
    let tricky_bursts = [
        "tieengs\x08\x08ngf",
        "truwowng\x1b",
        "duwowngww",
        "tieengsss",
        "ddi\x08\x08\x08\x08",
        "aawsxjrfs",
        "uwowngfj",
        "Giw",
        "Quoos",
    ];

    let mut engine = ViEngine::new(EngineConfig {
        enabled: true,
        input_method: InputMethod::Telex,
        tone_rule: ToneRule::Modern,
        free_tone_marking: true,
        spell_check: true,
        restore_on_esc: true,
        smart_w: true,
    });

    let mut out = String::new();
    for round in 0..250 {
        for &w in &words {
            feed_word(&mut engine, w, &mut out);
            assert!(!out.contains('\0'));
            engine.reset();
        }
        for &b in &tricky_bursts {
            feed_word(&mut engine, b, &mut out);
            engine.reset();
        }
        if round % 50 == 0 {
            engine.set_config(EngineConfig {
                input_method: if round % 100 == 0 {
                    InputMethod::Telex
                } else {
                    InputMethod::Vni
                },
                ..*engine.config()
            });
        }
    }
}

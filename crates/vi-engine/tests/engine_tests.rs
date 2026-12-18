use vi_engine::{EngineConfig, InputMethod, KeyAction, KeyEvent, ToneRule, ViEngine};

// mô phỏng bộ đệm văn bản trên cửa sổ ứng dụng đích để kiểm chứng chính xác hành vi sendinput
struct ScreenSim {
    engine: ViEngine,
    screen: Vec<char>,
}

impl ScreenSim {
    fn new(config: EngineConfig) -> Self {
        Self {
            engine: ViEngine::new(config),
            screen: Vec::new(),
        }
    }

    fn feed(&mut self, event: KeyEvent) -> KeyAction {
        let action = self.engine.process_key(event);
        match action {
            KeyAction::PassThrough => match event {
                KeyEvent::Char(ch) => self.screen.push(ch),
                KeyEvent::Backspace => {
                    self.screen.pop();
                }
                KeyEvent::Escape | KeyEvent::WordBreak => {}
            },
            KeyAction::Commit { backspaces, text } => {
                for _ in 0..backspaces {
                    self.screen.pop();
                }
                self.screen.extend_from_slice(text.as_slice());
            }
            KeyAction::Reset => {
                self.screen.push(' ');
            }
        }
        action
    }

    fn type_str(&mut self, input: &str) {
        for ch in input.chars() {
            if ch == ' ' {
                self.feed(KeyEvent::WordBreak);
            } else {
                self.feed(KeyEvent::Char(ch));
            }
        }
    }

    fn text(&self) -> String {
        self.screen.iter().collect()
    }
}

fn type_telex(input: &str) -> String {
    let mut sim = ScreenSim::new(EngineConfig::default());
    sim.type_str(input);
    sim.text()
}

fn type_vni(input: &str) -> String {
    let cfg = EngineConfig {
        input_method: InputMethod::Vni,
        ..EngineConfig::default()
    };
    let mut sim = ScreenSim::new(cfg);
    sim.type_str(input);
    sim.text()
}

#[test]
fn telex_basic_and_free_tone_marking() {
    assert_eq!(type_telex("vieetj"), "việt");
    assert_eq!(type_telex("vietej"), "việt");
    assert_eq!(type_telex("toanf"), "toàn");
    assert_eq!(type_telex("toafn"), "toàn");
    assert_eq!(type_telex("ddang"), "đang");
    assert_eq!(type_telex("dangd"), "đang");
    assert_eq!(type_telex("dongdof"), "đồng");
    assert_eq!(type_telex("tieengs"), "tiếng");
    assert_eq!(type_telex("tienges"), "tiếng");
    assert_eq!(type_telex("nguowif"), "người");
    assert_eq!(type_telex("nguoifw"), "người");
    assert_eq!(type_telex("hoawcj"), "hoặc");
    assert_eq!(type_telex("hoacwj"), "hoặc");
    assert_eq!(type_telex("xin chaof vieetj nam"), "xin chào việt nam");
}

#[test]
fn vni_basic_and_free_tone_marking() {
    assert_eq!(type_vni("vie6t5"), "việt");
    assert_eq!(type_vni("viet65"), "việt");
    assert_eq!(type_vni("toan2"), "toàn");
    assert_eq!(type_vni("toa2n"), "toàn");
    assert_eq!(type_vni("d9ang"), "đang");
    assert_eq!(type_vni("dang9"), "đang");
    assert_eq!(type_vni("duong7"), "dương");
    assert_eq!(type_vni("du7o7ng"), "dương");
    assert_eq!(type_vni("hoa8c5"), "hoặc");
    assert_eq!(type_vni("hoac85"), "hoặc");
    assert_eq!(type_vni("nguoi72"), "người");
    assert_eq!(type_vni("xin chao2 vie6t5 nam"), "xin chào việt nam");
}

#[test]
fn tone_switching_and_double_key_undo() {
    assert_eq!(type_telex("as"), "á");
    assert_eq!(type_telex("asf"), "à");
    assert_eq!(type_telex("asfs"), "á");
    assert_eq!(type_telex("ass"), "as");
    assert_eq!(type_telex("asff"), "af");
    assert_eq!(type_telex("asz"), "a");
    assert_eq!(type_telex("asfz"), "a");
    assert_eq!(type_telex("aaa"), "aa");
    assert_eq!(type_telex("eee"), "ee");
    assert_eq!(type_telex("ddd"), "dd");
    assert_eq!(type_telex("uww"), "uw");
    assert_eq!(type_telex("ww"), "w");

    assert_eq!(type_vni("a1"), "á");
    assert_eq!(type_vni("a12"), "à");
    assert_eq!(type_vni("a121"), "á");
    assert_eq!(type_vni("a11"), "a1");
    assert_eq!(type_vni("a10"), "a");
    assert_eq!(type_vni("a66"), "a6");
    assert_eq!(type_vni("a88"), "a8");
    assert_eq!(type_vni("d99"), "d9");
    assert_eq!(type_vni("o77"), "o7");
}

#[test]
fn tricky_clusters_gi_qu_uo_ie_ye_oo() {
    assert_eq!(type_telex("gif"), "gì");
    assert_eq!(type_telex("ginf"), "gìn");
    assert_eq!(type_telex("giuwx"), "giữ");
    assert_eq!(type_telex("giwx"), "giữ");
    assert_eq!(type_telex("giaf"), "già");
    assert_eq!(type_telex("giuaxw"), "giữa");
    assert_eq!(type_telex("gieengs"), "giếng");
    assert_eq!(type_telex("giuongwf"), "giường");
    assert_eq!(type_telex("giayas"), "giấy");

    assert_eq!(type_telex("quar"), "quả");
    assert_eq!(type_telex("quys"), "quý");
    assert_eq!(type_telex("quoocs"), "quốc");
    assert_eq!(type_telex("quow"), "quơ");
    assert_eq!(type_telex("quyeenf"), "quyền");
    assert_eq!(type_telex("quanas"), "quấn");

    assert_eq!(type_telex("huow"), "huơ");
    assert_eq!(type_telex("thuowr"), "thuở");
    assert_eq!(type_telex("thuowng"), "thương");
    assert_eq!(type_telex("huowngs"), "hướng");
    assert_eq!(type_telex("duongw"), "dương");
    assert_eq!(type_telex("duowng"), "dương");
    assert_eq!(type_telex("duwong"), "dương");
    assert_eq!(type_telex("duwowng"), "dương");
    assert_eq!(type_telex("muaw"), "mưa");
    assert_eq!(type_telex("cuoiwf"), "cười");
    assert_eq!(type_telex("ruoujw"), "rượu");

    assert_eq!(type_telex("tieens"), "tiến");
    assert_eq!(type_telex("yeen"), "yên");
    assert_eq!(type_telex("yeeus"), "yếu");
    assert_eq!(type_telex("tuyeenr"), "tuyển");
    assert_eq!(type_telex("nguyeenx"), "nguyễn");
    assert_eq!(type_telex("khuyar"), "khuỷa");
    assert_eq!(type_telex("khuyur"), "khuỷu");

    assert_eq!(type_telex("xooong"), "xoong");
    assert_eq!(type_telex("xooongs"), "xoóng");
    assert_eq!(type_vni("xoong"), "xoong");
    assert_eq!(type_vni("xoong1"), "xoóng");
}

#[test]
fn modern_vs_traditional_tone_placement_and_dynamic_shift() {
    assert_eq!(type_telex("hoaf"), "hoà");
    assert_eq!(type_telex("khoef"), "khoè");
    assert_eq!(type_telex("thuyr"), "thuỷ");
    assert_eq!(type_telex("hoafn"), "hoàn");
    assert_eq!(type_telex("hoafi"), "hoài");

    let traditional = EngineConfig {
        tone_rule: ToneRule::Traditional,
        ..EngineConfig::default()
    };
    let mut sim = ScreenSim::new(traditional);
    sim.type_str("hoaf");
    assert_eq!(sim.text(), "hòa");

    sim.feed(KeyEvent::Char('n'));
    assert_eq!(sim.text(), "hoàn");

    sim.feed(KeyEvent::Backspace);
    assert_eq!(sim.text(), "hòa");

    let mut sim_open = ScreenSim::new(traditional);
    sim_open.type_str("khoef thuyr quaf quys giaf hueej thuowr");
    assert_eq!(sim_open.text(), "khòe thủy quà quý già huệ thuở");
}

#[test]
fn preserves_letter_casing() {
    assert_eq!(type_telex("VIETEJ"), "VIỆT");
    assert_eq!(type_telex("Vietej"), "Việt");
    assert_eq!(type_telex("DDANG"), "ĐANG");
    assert_eq!(type_telex("Ddang"), "Đang");
    assert_eq!(type_telex("NGUYEENX"), "NGUYỄN");
    assert_eq!(type_telex("Thuowr"), "Thuở");
}

#[test]
fn escape_restores_exact_raw_keystrokes() {
    let mut sim = ScreenSim::new(EngineConfig::default());
    sim.type_str("vietej");
    assert_eq!(sim.text(), "việt");
    sim.feed(KeyEvent::Escape);
    assert_eq!(sim.text(), "vietej");

    let mut sim_upper = ScreenSim::new(EngineConfig::default());
    sim_upper.type_str("VIETEJ");
    assert_eq!(sim_upper.text(), "VIỆT");
    sim_upper.feed(KeyEvent::Escape);
    assert_eq!(sim_upper.text(), "VIETEJ");

    let mut sim_vni = ScreenSim::new(EngineConfig {
        input_method: InputMethod::Vni,
        ..EngineConfig::default()
    });
    sim_vni.type_str("viet65");
    assert_eq!(sim_vni.text(), "việt");
    sim_vni.feed(KeyEvent::Escape);
    assert_eq!(sim_vni.text(), "viet65");

    let mut sim_plain = ScreenSim::new(EngineConfig::default());
    sim_plain.type_str("hello");
    let esc_action = sim_plain.feed(KeyEvent::Escape);
    assert_eq!(esc_action, KeyAction::PassThrough);
    assert_eq!(sim_plain.text(), "hello");
}

#[test]
fn english_words_auto_restore_and_backspace_edits_cleanly() {
    assert_eq!(type_telex("window"), "window");
    assert_eq!(type_telex("style"), "style");

    let mut sim = ScreenSim::new(EngineConfig::default());
    sim.type_str("vietej");
    assert_eq!(sim.text(), "việt");
    sim.feed(KeyEvent::Backspace);
    assert_eq!(sim.text(), "việ");
    sim.feed(KeyEvent::Char('c'));
    assert_eq!(sim.text(), "việc");
}

#[test]
fn real_world_100_plus_vietnamese_words_and_phrases() {
    let cases: &[(&str, &str)] = &[
        // 1-20: từ ghép & cụm từ hành chính, công nghệ
        (
            "coongj hoaf xax hooij chur nghiax vieetj nam",
            "cộng hoà xã hội chủ nghĩa việt nam",
        ),
        (
            "ddoocj laapj tuwj do hanhj phucs",
            "độc lập tự do hạnh phúc",
        ),
        (
            "chieens luowcj phats trieenr coong ngheej",
            "chiến lược phát triển công nghệ",
        ),
        ("tris tueej nhaan taoj", "trí tuệ nhân tạo"),
        ("chuyeenr ddoori soos quoocs gia", "chuyển đổi số quốc gia"),
        (
            "an ninh mangj vaf baor maatj thoong tin",
            "an ninh mạng và bảo mật thông tin",
        ),
        ("heej ddieeuf hanhf", "hệ điều hành"),
        ("giao dieenj nguowif dungf", "giao diện người dùng"),
        ("booj gox tieengs vieetj", "bộ gõ tiếng việt"),
        ("kieemr tra chinhs tar", "kiểm tra chính tả"),
        // 21-40: chữ hoa đầu câu & CAPS LOCK
        ("VIEETJ NAM", "VIỆT NAM"),
        ("Truowngf", "Trường"),
        ("DDANG", "ĐANG"),
        ("NGUYEENX VAWN A", "NGUYỄN VĂN A"),
        ("TP Hoof Chis Minh", "TP Hồ Chí Minh"),
        ("Haf Nooij", "Hà Nội"),
        ("DDaf Nawngx", "Đà Nẵng"),
        ("Quangr Ninh", "Quảng Ninh"),
        ("Thuwaf Thieen Huees", "Thừa Thiên Huế"),
        ("Caafn Thow", "Cần Thơ"),
        // 41-60: từ mượn & âm tiết đặc biệt
        ("xooong nooif", "xoong nồi"),
        ("booong tauf", "boong tàu"),
        ("ca cao", "ca cao"),
        ("caf phee", "cà phê"),
        ("xichs loo", "xích lô"),
        ("oow", "ơ"),
        ("uw", "ư"),
        ("thuowr", "thuở"),
        ("khuay", "khuay"),
        ("khuyar", "khuỷa"),
        ("khuyur", "khuỷu"),
        ("quynhf", "quỳnh"),
        ("giuowngf", "giường"),
        ("gieengs", "giếng"),
        ("giuwax", "giữa"),
        ("quaanf", "quần"),
        ("quyeenr", "quyển"),
        ("ngoaif", "ngoài"),
        ("ngoer", "ngoẻ"),
        ("hoanf", "hoàn"),
        // 61-80: từ có vần phức tạp & bỏ dấu cuối từ
        ("nghieeng", "nghiêng"),
        ("nghieengs", "nghiếng"),
        ("nguyeenx", "nguyễn"),
        ("tuyeetj vowif", "tuyệt vời"),
        ("thuyeets phucj", "thuyết phục"),
        ("khuyeens khichs", "khuyến khích"),
        ("chuooij", "chuội"),
        ("nguooij", "nguội"),
        ("ruowuj", "rượu"),
        ("buowir", "bưởi"),
        ("cuowif", "cười"),
        ("duowis", "dưới"),
        ("muowif", "mười"),
        ("tuowir", "tưởi"),
        ("suowngr", "sưởng"),
        ("huowngs", "hướng"),
        ("thuowng", "thương"),
        ("chuowng", "chương"),
        ("truowng", "trương"),
        ("luowng", "lương"),
        // 81-105: từ thường gặp hàng ngày
        ("xin chaof", "xin chào"),
        ("carm own", "cảm ơn"),
        ("khoong cos chi", "không có chi"),
        ("lamf vieecj", "làm việc"),
        ("hocj taapj", "học tập"),
        ("gia ddinhf", "gia đình"),
        ("banj bef", "bạn bè"),
        ("thowif gian", "thời gian"),
        ("tieenf bacj", "tiền bạc"),
        ("suwcs khoer", "sức khoẻ"),
        ("hieenj ddaij", "hiện đại"),
        ("truyeenf thoongs", "truyền thống"),
        ("phats huy", "phát huy"),
        ("sangs taoj", "sáng tạo"),
        ("hoaf binhf", "hoà bình"),
        ("thinhj vuowngj", "thịnh vượng"),
        ("vawn hoas", "văn hoá"),
        ("giaos ducj", "giáo dục"),
        ("kinh tees", "kinh tế"),
        ("xax hooij", "xã hội"),
        ("mooi truowngf", "môi trường"),
        ("thieen nhieen", "thiên nhiên"),
        ("tinhf yeeu", "tình yêu"),
        ("kyr nieemj", "kỷ niệm"),
        ("tuowng lai", "tương lai"),
    ];

    for &(input, expected) in cases {
        assert_eq!(type_telex(input), expected, "failed for input `{input}`");
    }
}

#[test]
fn non_vietnamese_english_words_stay_intact() {
    let english_words = [
        "world",
        "push",
        "server",
        "fix",
        "password",
        "buffer",
        "window",
        "keyboard",
        "software",
        "developer",
        "function",
        "struct",
        "compile",
        "release",
        "system",
        "tray",
        "config",
        "mouse",
        "hook",
        "thread",
        "atomic",
        "channel",
        "kernel",
        "engine",
        "browser",
        "cell",
        "center",
        "get",
        "kotlin",
    ];

    for word in english_words {
        assert_eq!(
            type_telex(word),
            word,
            "english word `{word}` was distorted"
        );
    }
}

#[test]
fn custom_whitelist_auto_restores_technical_terms() {
    fn custom_wl(word: &str) -> bool {
        matches!(word, "ddata" | "myvar")
    }

    let mut sim = ScreenSim::new(EngineConfig::default());
    sim.engine.set_whitelist(Some(custom_wl));
    sim.type_str("ddata");
    assert_eq!(sim.text(), "ddata");
}

#[test]
fn typo_correction_with_backspace() {
    let mut sim = ScreenSim::new(EngineConfig::default());
    sim.type_str("vieetj");
    assert_eq!(sim.text(), "việt");
    sim.feed(KeyEvent::Backspace);
    sim.feed(KeyEvent::Char('c'));
    assert_eq!(sim.text(), "việc");

    let mut sim2 = ScreenSim::new(EngineConfig::default());
    sim2.type_str("toanf");
    assert_eq!(sim2.text(), "toàn");
    sim2.feed(KeyEvent::Backspace);
    sim2.feed(KeyEvent::Char('m'));
    assert_eq!(sim2.text(), "toàm");
}

#[test]
fn preserves_dd_shorthand_repeated_chars_and_missing_rhymes() {
    assert_eq!(type_telex("ddc"), "đc");
    assert_eq!(type_telex("ddt"), "đt");
    assert_eq!(type_telex("ddk"), "đk");
    assert_eq!(type_telex("ddm"), "đm");
    assert_eq!(type_telex("ddg"), "đg");
    assert_eq!(type_telex("DDc"), "Đc");
    assert_eq!(type_telex("DDawk"), "Đăk");
    assert_eq!(type_telex("DDawsk"), "Đắk");

    assert_eq!(type_telex("khoongg"), "khôngg");
    assert_eq!(type_telex("tieengsg"), "tiếngg");
    assert_eq!(type_telex("ddangg"), "đangg");
    assert_eq!(type_telex("banjn"), "bạnn");
    assert_eq!(type_telex("chaofo"), "chàoo");
    assert_eq!(type_telex("vieetjt"), "việtt");

    assert_eq!(type_telex("quyuj"), "quỵu");
    assert_eq!(type_telex("quyju"), "quỵu");
    assert_eq!(type_telex("khuayas"), "khuấy");
    assert_eq!(type_telex("khuaays"), "khuấy");

    let no_spell = EngineConfig {
        spell_check: false,
        ..EngineConfig::default()
    };
    let mut sim = ScreenSim::new(no_spell);
    sim.type_str("mafk");
    assert_eq!(sim.text(), "màk");
    sim.feed(KeyEvent::WordBreak);
    sim.type_str("ook");
    assert_eq!(sim.text(), "màk ôk");
}

#[test]
fn backspace_recovers_from_raw_mode_medial_and_word_break() {
    // 1. khôi phục từ raw_mode sau chữ viết tắt hoặc sai vần
    let mut s1 = ScreenSim::new(EngineConfig::default());
    s1.type_str("ddc");
    assert_eq!(s1.text(), "đc");
    s1.feed(KeyEvent::Backspace);
    s1.type_str("ang");
    assert_eq!(s1.text(), "đang");

    let mut s2 = ScreenSim::new(EngineConfig::default());
    s2.type_str("ko");
    assert_eq!(s2.text(), "ko");
    s2.feed(KeyEvent::Backspace);
    s2.type_str("eeu");
    assert_eq!(s2.text(), "kêu");

    let mut s3 = ScreenSim::new(EngineConfig::default());
    s3.type_str("ass");
    assert_eq!(s3.text(), "as");
    s3.feed(KeyEvent::Backspace);
    s3.feed(KeyEvent::Char('s'));
    assert_eq!(s3.text(), "á");

    let mut s4 = ScreenSim::new(EngineConfig::default());
    s4.type_str("khoongg");
    assert_eq!(s4.text(), "khôngg");
    s4.feed(KeyEvent::Backspace);
    s4.feed(KeyEvent::Backspace);
    s4.feed(KeyEvent::Char('s'));
    assert_eq!(s4.text(), "khốn");

    let mut s5 = ScreenSim::new(EngineConfig::default());
    s5.type_str("vieetj");
    assert_eq!(s5.text(), "việt");
    s5.feed(KeyEvent::Backspace);
    s5.feed(KeyEvent::Char('k'));
    assert_eq!(s5.text(), "việk");
    s5.feed(KeyEvent::Backspace);
    s5.feed(KeyEvent::Char('c'));
    assert_eq!(s5.text(), "việc");

    // 2. xóa qua âm đệm o/u phải hạ về âm chính o/u để gõ tiếp dấu bình thường
    let mut m1 = ScreenSim::new(EngineConfig::default());
    m1.type_str("toanf");
    m1.feed(KeyEvent::Backspace);
    m1.feed(KeyEvent::Backspace);
    m1.feed(KeyEvent::Char('o'));
    assert_eq!(m1.text(), "tô");

    let mut m2 = ScreenSim::new(EngineConfig::default());
    m2.type_str("toanf");
    m2.feed(KeyEvent::Backspace);
    m2.feed(KeyEvent::Backspace);
    m2.feed(KeyEvent::Char('e'));
    m2.feed(KeyEvent::Char('f'));
    assert_eq!(m2.text(), "toè");

    let mut m3 = ScreenSim::new(EngineConfig::default());
    m3.type_str("tuanaf");
    m3.feed(KeyEvent::Backspace);
    m3.feed(KeyEvent::Backspace);
    m3.type_str("wf");
    assert_eq!(m3.text(), "từ");

    let mut m4 = ScreenSim::new(EngineConfig::default());
    m4.type_str("nguyeenx");
    m4.feed(KeyEvent::Backspace);
    m4.feed(KeyEvent::Backspace);
    m4.feed(KeyEvent::Backspace);
    m4.feed(KeyEvent::Char('w'));
    assert_eq!(m4.text(), "ngư");
    m4.feed(KeyEvent::Char('x'));
    assert_eq!(m4.text(), "ngữ");

    // 3. xóa lùi qua dấu cách quay lại sửa dấu ở từ trước
    let mut wb1 = ScreenSim::new(EngineConfig::default());
    wb1.type_str("xin chaof ");
    assert_eq!(wb1.text(), "xin chào ");
    wb1.feed(KeyEvent::Backspace);
    wb1.feed(KeyEvent::Backspace);
    wb1.type_str("os");
    assert_eq!(wb1.text(), "xin cháo");

    let mut wb2 = ScreenSim::new(EngineConfig::default());
    wb2.type_str("tieengs ");
    assert_eq!(wb2.text(), "tiếng ");
    wb2.feed(KeyEvent::Backspace);
    wb2.feed(KeyEvent::Backspace);
    wb2.feed(KeyEvent::Backspace);
    wb2.type_str("nf");
    assert_eq!(wb2.text(), "tiền");

    let mut wb3 = ScreenSim::new(EngineConfig::default());
    wb3.type_str("a  ");
    wb3.feed(KeyEvent::Backspace);
    wb3.feed(KeyEvent::Backspace);
    wb3.feed(KeyEvent::Char('s'));
    assert_eq!(wb3.text(), "á");
}

#[test]
fn double_u_supports_late_horn_and_tone_in_telex_and_vni() {
    assert_eq!(type_telex("cuuws"), "cứu");
    assert_eq!(type_telex("cuusw"), "cứu");
    assert_eq!(type_telex("luuw"), "lưu");
    assert_eq!(type_telex("huuwx"), "hữu");
    assert_eq!(type_telex("cuuwj"), "cựu");
    assert_eq!(type_telex("buuw"), "bưu");
    assert_eq!(type_telex("uuw"), "ưu");
    assert_eq!(type_telex("cuuww"), "cuuw");

    assert_eq!(type_vni("cuu71"), "cứu");
    assert_eq!(type_vni("luu7"), "lưu");

    let mut sim = ScreenSim::new(EngineConfig::default());
    sim.type_str("cuuk");
    assert_eq!(sim.text(), "cuuk");
    sim.feed(KeyEvent::Backspace);
    sim.type_str("ws");
    assert_eq!(sim.text(), "cứu");
}

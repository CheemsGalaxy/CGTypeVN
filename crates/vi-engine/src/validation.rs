use crate::syllable::{FinalConsonant, InitialConsonant, Medial, Nucleus, Syllable, ToneMark};

// danh sách từ tiếng anh phổ biến sắp xếp theo thứ tự từ điển để binary_search không cấp phát heap
const COMMON_ENGLISH_WORDS: &[&str] = &[
    "about",
    "admin",
    "after",
    "allow",
    "also",
    "alt",
    "always",
    "api",
    "array",
    "ascii",
    "async",
    "atomic",
    "await",
    "back",
    "because",
    "before",
    "bench",
    "best",
    "between",
    "block",
    "body",
    "border",
    "borrow",
    "box",
    "branch",
    "break",
    "browser",
    "buffer",
    "bug",
    "build",
    "button",
    "bypass",
    "cargo",
    "cell",
    "center",
    "channel",
    "check",
    "chrome",
    "circle",
    "class",
    "clean",
    "clear",
    "cli",
    "client",
    "clippy",
    "clone",
    "close",
    "code",
    "color",
    "commit",
    "compile",
    "config",
    "const",
    "continue",
    "copy",
    "could",
    "count",
    "cpu",
    "crate",
    "create",
    "css",
    "ctrl",
    "debug",
    "default",
    "delete",
    "deny",
    "developer",
    "disable",
    "discord",
    "docker",
    "docs",
    "down",
    "drop",
    "dyn",
    "edge",
    "email",
    "enable",
    "end",
    "engine",
    "enter",
    "enum",
    "err",
    "error",
    "esc",
    "event",
    "every",
    "export",
    "extern",
    "false",
    "fast",
    "feat",
    "file",
    "filter",
    "final",
    "firefox",
    "first",
    "fix",
    "fixed",
    "flush",
    "fn",
    "focus",
    "font",
    "for",
    "force",
    "format",
    "fresh",
    "from",
    "function",
    "get",
    "git",
    "github",
    "gitlab",
    "glass",
    "global",
    "good",
    "gpu",
    "group",
    "guard",
    "guest",
    "handle",
    "have",
    "header",
    "heap",
    "height",
    "home",
    "hook",
    "html",
    "http",
    "https",
    "icon",
    "ignore",
    "impl",
    "import",
    "index",
    "input",
    "insert",
    "invalid",
    "issue",
    "join",
    "json",
    "just",
    "kafka",
    "kernel",
    "key",
    "keyboard",
    "know",
    "kotlin",
    "kubernetes",
    "large",
    "last",
    "layout",
    "left",
    "light",
    "like",
    "limit",
    "linux",
    "load",
    "local",
    "lock",
    "login",
    "logout",
    "look",
    "loop",
    "lower",
    "macos",
    "macro",
    "make",
    "margin",
    "match",
    "memory",
    "menu",
    "merge",
    "mod",
    "module",
    "more",
    "most",
    "mouse",
    "move",
    "mutex",
    "need",
    "never",
    "next",
    "none",
    "notes",
    "notion",
    "null",
    "ok",
    "only",
    "open",
    "option",
    "order",
    "other",
    "output",
    "over",
    "owned",
    "package",
    "padding",
    "page",
    "parse",
    "passwd",
    "password",
    "patch",
    "perf",
    "phone",
    "pointer",
    "post",
    "press",
    "print",
    "println",
    "private",
    "process",
    "profile",
    "pub",
    "public",
    "pull",
    "push",
    "query",
    "quick",
    "range",
    "read",
    "recv",
    "ref",
    "release",
    "render",
    "replace",
    "request",
    "reset",
    "response",
    "result",
    "return",
    "right",
    "root",
    "rules",
    "rust",
    "save",
    "script",
    "sdk",
    "search",
    "secret",
    "select",
    "self",
    "send",
    "server",
    "share",
    "shift",
    "should",
    "slack",
    "sleep",
    "slice",
    "small",
    "smart",
    "socket",
    "software",
    "some",
    "space",
    "spawn",
    "split",
    "sql",
    "ssd",
    "stack",
    "start",
    "state",
    "static",
    "status",
    "still",
    "stop",
    "stream",
    "string",
    "strip",
    "struct",
    "style",
    "super",
    "switch",
    "sync",
    "system",
    "tab",
    "table",
    "take",
    "test",
    "their",
    "there",
    "these",
    "this",
    "those",
    "thread",
    "through",
    "time",
    "title",
    "toggle",
    "token",
    "toml",
    "total",
    "trait",
    "tray",
    "trim",
    "true",
    "type",
    "under",
    "unicode",
    "unsafe",
    "update",
    "upper",
    "uri",
    "url",
    "use",
    "user",
    "utf",
    "valid",
    "value",
    "vec",
    "verify",
    "version",
    "void",
    "wait",
    "want",
    "warn",
    "what",
    "when",
    "where",
    "which",
    "while",
    "width",
    "will",
    "window",
    "windows",
    "with",
    "without",
    "word",
    "work",
    "world",
    "would",
    "write",
    "yaml",
    "year",
    "your",
];

pub fn is_common_english_word(word_lower: &str) -> bool {
    COMMON_ENGLISH_WORDS.binary_search(&word_lower).is_ok()
}

const fn is_front_vowel(medial: Medial, nucleus: Nucleus) -> bool {
    matches!(medial, Medial::None)
        && matches!(
            nucleus,
            Nucleus::E
                | Nucleus::Ee
                | Nucleus::I
                | Nucleus::Y
                | Nucleus::Ia
                | Nucleus::IePlain
                | Nucleus::Ie
                | Nucleus::Ya
                | Nucleus::YePlain
                | Nucleus::Ye
        )
}

const fn is_back_or_open_vowel(medial: Medial, nucleus: Nucleus) -> bool {
    !matches!(medial, Medial::None)
        || matches!(
            nucleus,
            Nucleus::A
                | Nucleus::Aw
                | Nucleus::Aa
                | Nucleus::O
                | Nucleus::Oo
                | Nucleus::Ow
                | Nucleus::DoubleO
                | Nucleus::U
                | Nucleus::Uw
                | Nucleus::Ua
                | Nucleus::Uo
                | Nucleus::UaHorn
                | Nucleus::UoHorn
        )
}

pub fn has_valid_orthography(syllable: &Syllable) -> bool {
    if matches!(syllable.medial, Medial::None) && matches!(syllable.nucleus, Nucleus::None) {
        return true;
    }

    match syllable.initial {
        // c không đứng trước e/ê/i/y trong chính tả tiếng việt
        InitialConsonant::C if is_front_vowel(syllable.medial, syllable.nucleus) => false,
        // k chỉ đứng trước e/ê/i/y
        InitialConsonant::K if is_back_or_open_vowel(syllable.medial, syllable.nucleus) => false,
        // gh và ngh chỉ đứng trước e/ê/i
        InitialConsonant::Gh | InitialConsonant::Ngh
            if is_back_or_open_vowel(syllable.medial, syllable.nucleus) =>
        {
            false
        }
        // g và ng không đứng trực tiếp trước e/ê/i
        InitialConsonant::G | InitialConsonant::Ng
            if is_front_vowel(syllable.medial, syllable.nucleus) =>
        {
            false
        }
        _ => true,
    }
}

pub fn can_apply_tone(syllable: &Syllable, tone: ToneMark, spell_check: bool) -> bool {
    if !syllable.has_vowel() {
        return false;
    }
    if spell_check && !has_valid_orthography(syllable) {
        return false;
    }
    if spell_check
        && syllable.final_consonant.is_stop()
        && !matches!(tone, ToneMark::Ngang | ToneMark::Sac | ToneMark::Nang)
    {
        return false;
    }
    true
}

pub fn is_valid_vietnamese(syllable: &Syllable) -> bool {
    if !has_valid_orthography(syllable) {
        return false;
    }

    if syllable.final_consonant.is_stop()
        && !matches!(
            syllable.tone,
            ToneMark::Ngang | ToneMark::Sac | ToneMark::Nang
        )
    {
        return false;
    }

    if matches!(syllable.initial, InitialConsonant::Q)
        && (!matches!(syllable.medial, Medial::None)
            || !matches!(syllable.nucleus, Nucleus::None)
            || !matches!(syllable.final_consonant, FinalConsonant::None))
    {
        return false;
    }

    true
}

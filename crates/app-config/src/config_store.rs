use std::fs;
use std::path::PathBuf;
use std::time::SystemTime;

use vi_engine::{EngineConfig, InputMethod, ToneRule};
use win_hook::{DEFAULT_CLIPBOARD_RESTORE_DELAY_MS, GameProfile, ToggleHotkey};

use crate::macros::MacroTable;

const VK_RMENU_DEFAULT: u16 = 0xA5;
pub const MAX_APP_RULES: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AppRuleMode {
    #[default]
    RememberLast,
    AlwaysVi,
    AlwaysEn,
    Ignore,
}

impl AppRuleMode {
    pub const fn to_index(self) -> i32 {
        match self {
            Self::RememberLast => 0,
            Self::AlwaysVi => 1,
            Self::AlwaysEn => 2,
            Self::Ignore => 3,
        }
    }

    pub const fn from_index(idx: i32) -> Self {
        match idx {
            1 => Self::AlwaysVi,
            2 => Self::AlwaysEn,
            3 => Self::Ignore,
            _ => Self::RememberLast,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RememberLast => "remember",
            Self::AlwaysVi => "always_vi",
            Self::AlwaysEn => "always_en",
            Self::Ignore => "ignore",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw.trim() {
            "always_vi" => Self::AlwaysVi,
            "always_en" => Self::AlwaysEn,
            "ignore" => Self::Ignore,
            _ => Self::RememberLast,
        }
    }

    pub const fn is_pinned(self) -> bool {
        matches!(self, Self::AlwaysVi | Self::AlwaysEn | Self::Ignore)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppRule {
    pub name: Box<str>,
    pub executable: Box<str>,
    pub exe_path: Box<str>,
    pub mode: AppRuleMode,
    pub last_enabled: Option<bool>,
    pub input_method: Option<InputMethod>,
    pub charset: Option<Charset>,
    pub auto_learned: bool,
}

pub fn derive_app_name(executable: &str) -> String {
    let base = executable
        .trim()
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or("")
        .trim();
    let stem = if base.len() > 4 && base[base.len() - 4..].eq_ignore_ascii_case(".exe") {
        &base[..base.len() - 4]
    } else {
        base
    };
    let clean = stem.trim_matches(|c| c == '-' || c == '_');
    if clean.is_empty() {
        return if base.is_empty() {
            "App".to_string()
        } else {
            base.to_string()
        };
    }
    let mut chars = clean.chars();
    let Some(first) = chars.next() else {
        return "App".to_string();
    };
    let mut out = String::with_capacity(clean.len());
    for ch in first.to_uppercase() {
        out.push(ch);
    }
    out.push_str(chars.as_str());
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Charset {
    #[default]
    Unicode,
    Tcvn3,
    VniWindows,
}

impl Charset {
    pub const fn to_index(self) -> i32 {
        match self {
            Self::Unicode => 0,
            Self::Tcvn3 => 1,
            Self::VniWindows => 2,
        }
    }

    pub const fn from_index(idx: i32) -> Self {
        match idx {
            1 => Self::Tcvn3,
            2 => Self::VniWindows,
            _ => Self::Unicode,
        }
    }

    const fn as_str(self) -> &'static str {
        match self {
            Self::Unicode => "unicode",
            Self::Tcvn3 => "tcvn3",
            Self::VniWindows => "vni_windows",
        }
    }

    fn parse(raw: &str) -> Self {
        match raw.trim() {
            "tcvn3" => Self::Tcvn3,
            "vni_windows" => Self::VniWindows,
            _ => Self::Unicode,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExclusionRule {
    pub exe: Box<str>,
    pub title: Box<str>,
    pub control_type: Box<str>,
    // true = cho phép tiếng việt (ưu tiên override), false = tự động tắt tiếng việt
    pub allow: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppConfig {
    pub engine: EngineConfig,
    pub charset: Charset,
    pub hotkey: ToggleHotkey,
    pub hold_bypass_vk: u16,
    pub macro_enabled: bool,
    pub trigger_on_tab_only: bool,
    pub auto_start: bool,
    pub run_as_admin: bool,
    pub smart_switch: bool,
    pub smart_switch_fixed_only: bool,
    pub clipboard_fallback_enabled: bool,
    pub clipboard_restore_delay_ms: u32,
    pub paced_apps: Box<[Box<str>]>,
    pub clipboard_fallback_apps: Box<[Box<str>]>,
    pub game_profiles: Box<[GameProfile]>,
    pub exclusions: Box<[ExclusionRule]>,
    pub app_rules: Box<[AppRule]>,
    pub macros: MacroTable,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            engine: EngineConfig::default(),
            charset: Charset::Unicode,
            hotkey: ToggleHotkey::ctrl_shift(),
            hold_bypass_vk: VK_RMENU_DEFAULT,
            macro_enabled: false,
            trigger_on_tab_only: true,
            auto_start: false,
            run_as_admin: false,
            smart_switch: true,
            smart_switch_fixed_only: false,
            clipboard_fallback_enabled: true,
            clipboard_restore_delay_ms: DEFAULT_CLIPBOARD_RESTORE_DELAY_MS,
            paced_apps: default_paced_apps(),
            clipboard_fallback_apps: default_clipboard_fallback_apps(),
            game_profiles: Box::default(),
            exclusions: default_exclusion_rules(),
            app_rules: Box::default(),
            macros: MacroTable::default(),
        }
    }
}

impl AppConfig {
    pub fn get_app_rule(&self, exe_lower: &str) -> Option<&AppRule> {
        let needle = exe_lower.trim();
        if needle.is_empty() {
            return None;
        }
        self.app_rules
            .iter()
            .find(|r| r.executable.eq_ignore_ascii_case(needle))
    }

    pub fn get_app_mode(&self, exe_lower: &str) -> Option<bool> {
        let rule = self.get_app_rule(exe_lower)?;
        match rule.mode {
            AppRuleMode::AlwaysVi => Some(true),
            AppRuleMode::AlwaysEn => Some(false),
            AppRuleMode::RememberLast => rule.last_enabled,
            AppRuleMode::Ignore => None,
        }
    }

    pub fn record_auto_app_mode(&mut self, exe_lower: &str, exe_path: &str, enabled: bool) -> bool {
        let key = exe_lower.trim().to_ascii_lowercase();
        if key.is_empty() {
            return false;
        }
        let mut list = self.app_rules.to_vec();
        if let Some(pos) = list
            .iter()
            .position(|r| r.executable.eq_ignore_ascii_case(&key))
        {
            let mut changed = false;
            if list[pos].exe_path.is_empty() && !exe_path.is_empty() {
                list[pos].exe_path = Box::from(exe_path);
                changed = true;
            }
            if list[pos].mode == AppRuleMode::RememberLast && !self.smart_switch_fixed_only {
                let state_changed = list[pos].last_enabled != Some(enabled);
                if state_changed {
                    list[pos].last_enabled = Some(enabled);
                    let updated = list.remove(pos);
                    list.push(updated);
                    changed = true;
                }
            }
            if changed {
                self.app_rules = list.into_boxed_slice();
            }
            return changed;
        }

        if self.smart_switch_fixed_only {
            return false;
        }

        list.push(AppRule {
            name: derive_app_name(&key).into_boxed_str(),
            executable: key.into_boxed_str(),
            exe_path: Box::from(exe_path),
            mode: AppRuleMode::RememberLast,
            last_enabled: Some(enabled),
            input_method: None,
            charset: None,
            auto_learned: true,
        });
        trim_app_rules_to_cap(&mut list);
        self.app_rules = list.into_boxed_slice();
        true
    }

    pub fn upsert_app_rule(&mut self, mut rule: AppRule) {
        let key = rule.executable.trim().to_ascii_lowercase();
        if key.is_empty() {
            return;
        }
        rule.executable = key.clone().into_boxed_str();
        if rule.name.trim().is_empty() {
            rule.name = derive_app_name(&key).into_boxed_str();
        }
        let mut list = self.app_rules.to_vec();
        if let Some(pos) = list
            .iter()
            .position(|r| r.executable.eq_ignore_ascii_case(&key))
        {
            list[pos] = rule;
        } else {
            list.push(rule);
            trim_app_rules_to_cap(&mut list);
        }
        self.app_rules = list.into_boxed_slice();
    }

    pub fn remove_app_rule(&mut self, exe_lower: &str) -> bool {
        let needle = exe_lower.trim();
        if needle.is_empty() {
            return false;
        }
        let mut list = self.app_rules.to_vec();
        let prev_len = list.len();
        list.retain(|r| !r.executable.eq_ignore_ascii_case(needle));
        if list.len() != prev_len {
            self.app_rules = list.into_boxed_slice();
            true
        } else {
            false
        }
    }

    pub fn clear_auto_learned_app_rules(&mut self) {
        let mut list: Vec<AppRule> = self
            .app_rules
            .iter()
            .filter(|r| {
                !(r.auto_learned
                    && r.mode == AppRuleMode::RememberLast
                    && r.input_method.is_none()
                    && r.charset.is_none())
            })
            .cloned()
            .collect();
        for rule in &mut list {
            if rule.mode == AppRuleMode::RememberLast {
                rule.last_enabled = None;
            }
        }
        self.app_rules = list.into_boxed_slice();
    }

    pub fn reset_app_rules_to_default(&mut self) {
        self.smart_switch = true;
        self.smart_switch_fixed_only = false;
        self.app_rules = Box::default();
    }
}

fn trim_app_rules_to_cap(list: &mut Vec<AppRule>) {
    while list.len() > MAX_APP_RULES {
        let evict_idx = list
            .iter()
            .position(|r| r.auto_learned && r.mode == AppRuleMode::RememberLast)
            .unwrap_or(0);
        list.remove(evict_idx);
    }
}

fn upsert_legacy_app_mode(list: &mut Vec<(Box<str>, bool)>, key: String, enabled: bool) -> bool {
    if let Some(pos) = list.iter().position(|(exe, _)| exe.as_ref() == key) {
        if list[pos].1 == enabled {
            return false;
        }
        let mut item = list.remove(pos);
        item.1 = enabled;
        list.push(item);
        return true;
    }
    list.push((key.into_boxed_str(), enabled));
    while list.len() > MAX_APP_RULES {
        list.remove(0);
    }
    true
}

pub fn format_hotkey_display(hotkey: ToggleHotkey) -> String {
    if hotkey.modifiers == 0 && hotkey.virtual_key == 0 {
        return "Chưa gán".to_string();
    }
    let mut parts: Vec<String> = Vec::with_capacity(5);
    if (hotkey.modifiers & ToggleHotkey::MOD_CTRL) != 0 {
        parts.push("Ctrl".to_string());
    }
    if (hotkey.modifiers & ToggleHotkey::MOD_ALT) != 0 {
        parts.push("Alt".to_string());
    }
    if (hotkey.modifiers & ToggleHotkey::MOD_SHIFT) != 0 {
        parts.push("Shift".to_string());
    }
    if (hotkey.modifiers & ToggleHotkey::MOD_WIN) != 0 {
        parts.push("Win".to_string());
    }
    if hotkey.virtual_key != 0 {
        parts.push(vk_to_name(hotkey.virtual_key));
    }
    parts.join(" + ")
}

pub fn format_hotkey_toml(hotkey: ToggleHotkey) -> String {
    if hotkey.modifiers == 0 && hotkey.virtual_key == 0 {
        "none".to_string()
    } else {
        format_hotkey_display(hotkey)
    }
}

pub fn parse_hotkey(raw: &str) -> ToggleHotkey {
    let trimmed = raw.trim();
    if trimmed.eq_ignore_ascii_case("none")
        || trimmed.eq_ignore_ascii_case("off")
        || trimmed == "Chưa gán"
    {
        return ToggleHotkey {
            modifiers: 0,
            virtual_key: 0,
        };
    }
    if trimmed.eq_ignore_ascii_case("ctrl_shift") {
        return ToggleHotkey::ctrl_shift();
    }
    if trimmed.eq_ignore_ascii_case("alt_z") {
        return ToggleHotkey::alt_z();
    }

    let mut modifiers = 0u8;
    let mut virtual_key = 0u16;
    for part in trimmed.split('+') {
        let token = part.trim();
        if token.is_empty() {
            continue;
        }
        match token.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => modifiers |= ToggleHotkey::MOD_CTRL,
            "alt" | "menu" => modifiers |= ToggleHotkey::MOD_ALT,
            "shift" => modifiers |= ToggleHotkey::MOD_SHIFT,
            "win" | "super" | "meta" => modifiers |= ToggleHotkey::MOD_WIN,
            _ => {
                if let Some(vk) = name_to_vk(token) {
                    virtual_key = vk;
                }
            }
        }
    }

    if modifiers == 0 && virtual_key == 0 {
        ToggleHotkey::ctrl_shift()
    } else {
        ToggleHotkey {
            modifiers,
            virtual_key,
        }
    }
}

fn vk_to_name(vk: u16) -> String {
    match vk {
        0x08 => "Backspace".into(),
        0x09 => "Tab".into(),
        0x0D => "Enter".into(),
        0x13 => "Pause".into(),
        0x14 => "CapsLock".into(),
        0x1B => "Esc".into(),
        0x20 => "Space".into(),
        0x21 => "PageUp".into(),
        0x22 => "PageDown".into(),
        0x23 => "End".into(),
        0x24 => "Home".into(),
        0x25 => "Left".into(),
        0x26 => "Up".into(),
        0x27 => "Right".into(),
        0x28 => "Down".into(),
        0x2C => "PrintScreen".into(),
        0x2D => "Insert".into(),
        0x2E => "Delete".into(),
        0x30..=0x39 => ((vk as u8) as char).to_string(),
        0x41..=0x5A => ((vk as u8) as char).to_string(),
        0x60..=0x69 => format!("Numpad{}", vk - 0x60),
        0x6A => "Numpad*".into(),
        0x6B => "Numpad+".into(),
        0x6D => "Numpad-".into(),
        0x6E => "Numpad.".into(),
        0x6F => "Numpad/".into(),
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        0x90 => "NumLock".into(),
        0x91 => "ScrollLock".into(),
        0xBA => ";".into(),
        0xBB => "=".into(),
        0xBC => ",".into(),
        0xBD => "-".into(),
        0xBE => ".".into(),
        0xBF => "/".into(),
        0xC0 => "`".into(),
        0xDB => "[".into(),
        0xDC => "\\".into(),
        0xDD => "]".into(),
        0xDE => "'".into(),
        _ => format!("VK_0x{vk:02X}"),
    }
}

fn name_to_vk(token: &str) -> Option<u16> {
    if token.len() == 1 {
        let b = token.as_bytes()[0];
        if b.is_ascii_alphabetic() {
            return Some(b.to_ascii_uppercase() as u16);
        }
        if b.is_ascii_digit() {
            return Some(b as u16);
        }
    }
    let lower = token.to_ascii_lowercase();
    if let Some(hex) = lower.strip_prefix("vk_0x") {
        return u16::from_str_radix(hex, 16).ok();
    }
    if let Some(num) = lower.strip_prefix('f')
        && let Ok(n) = num.parse::<u16>()
        && (1..=24).contains(&n)
    {
        return Some(0x6F + n);
    }
    if let Some(num) = lower.strip_prefix("numpad")
        && num.len() == 1
        && let Some(d) = num.chars().next().and_then(|c| c.to_digit(10))
    {
        return Some(0x60 + d as u16);
    }
    match lower.as_str() {
        "backspace" | "back" => Some(0x08),
        "tab" => Some(0x09),
        "enter" | "return" => Some(0x0D),
        "pause" => Some(0x13),
        "capslock" => Some(0x14),
        "esc" | "escape" => Some(0x1B),
        "space" => Some(0x20),
        "pageup" | "pgup" => Some(0x21),
        "pagedown" | "pgdn" => Some(0x22),
        "end" => Some(0x23),
        "home" => Some(0x24),
        "left" => Some(0x25),
        "up" => Some(0x26),
        "right" => Some(0x27),
        "down" => Some(0x28),
        "printscreen" | "prtsc" => Some(0x2C),
        "insert" | "ins" => Some(0x2D),
        "delete" | "del" => Some(0x2E),
        "numpad*" => Some(0x6A),
        "numpad+" => Some(0x6B),
        "numpad-" => Some(0x6D),
        "numpad." => Some(0x6E),
        "numpad/" => Some(0x6F),
        "numlock" => Some(0x90),
        "scrolllock" => Some(0x91),
        ";" | "semicolon" => Some(0xBA),
        "=" | "equal" => Some(0xBB),
        "," | "comma" => Some(0xBC),
        "-" | "minus" => Some(0xBD),
        "." | "period" => Some(0xBE),
        "/" | "slash" => Some(0xBF),
        "`" | "~" | "tilde" | "oem3" => Some(0xC0),
        "[" | "lbracket" => Some(0xDB),
        "\\" | "backslash" => Some(0xDC),
        "]" | "rbracket" => Some(0xDD),
        "'" | "quote" => Some(0xDE),
        _ => None,
    }
}

pub fn default_paced_apps() -> Box<[Box<str>]> {
    vec![
        Box::from("notepad.exe"),
        Box::from("code.exe"),
        Box::from("msedgewebview2.exe"),
        Box::from("windowsterminal.exe"),
    ]
    .into_boxed_slice()
}

pub fn default_clipboard_fallback_apps() -> Box<[Box<str>]> {
    vec![Box::from("GenshinImpact.exe")].into_boxed_slice()
}

pub fn default_exclusion_rules() -> Box<[ExclusionRule]> {
    vec![
        ExclusionRule {
            exe: Box::from("*"),
            title: Box::from("*Google Docs*"),
            control_type: Box::from("*"),
            allow: true,
        },
        ExclusionRule {
            exe: Box::from("*"),
            title: Box::from("*Facebook*"),
            control_type: Box::from("*"),
            allow: true,
        },
        ExclusionRule {
            exe: Box::from("*"),
            title: Box::from("*Google Colab*"),
            control_type: Box::from("*"),
            allow: false,
        },
        ExclusionRule {
            exe: Box::from("*"),
            title: Box::from("*Overleaf*"),
            control_type: Box::from("*"),
            allow: false,
        },
        ExclusionRule {
            exe: Box::from("windowsterminal.exe"),
            title: Box::from("*"),
            control_type: Box::from("*"),
            allow: false,
        },
    ]
    .into_boxed_slice()
}

// lưu cấu hình portable cạnh file thực thi thay vì lưu vào registry windows
pub fn default_config_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    Some(dir.join("config.toml"))
}

pub fn config_mtime() -> Option<SystemTime> {
    let path = default_config_path()?;
    fs::metadata(path).ok()?.modified().ok()
}

pub fn load_or_default() -> AppConfig {
    let Some(path) = default_config_path() else {
        return AppConfig::default();
    };
    let Ok(content) = fs::read_to_string(path) else {
        return AppConfig {
            macros: MacroTable::load_or_default(),
            ..AppConfig::default()
        };
    };
    let mut cfg = parse_toml(&content);
    if cfg.macros.is_empty() {
        cfg.macros = MacroTable::load_or_default();
    }
    cfg
}

pub fn save(cfg: &AppConfig) {
    let Some(path) = default_config_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(path, serialize_toml(cfg));
}

pub fn serialize_toml(cfg: &AppConfig) -> String {
    let method = match cfg.engine.input_method {
        InputMethod::Telex => "telex",
        InputMethod::Vni => "vni",
    };
    let tone_rule = match cfg.engine.tone_rule {
        ToneRule::Modern => "modern",
        ToneRule::Traditional => "traditional",
    };
    let hotkey = format_hotkey_toml(cfg.hotkey);

    let mut out = format!(
        "enabled = {}\ninput_method = \"{}\"\ncharset = \"{}\"\ntone_rule = \"{}\"\nfree_tone_marking = {}\nspell_check = {}\nrestore_on_esc = {}\nsmart_w = {}\nmacro_enabled = {}\ntrigger_on_tab_only = {}\nhotkey = \"{}\"\nhold_bypass_vk = {}\nauto_start = {}\nrun_as_admin = {}\nsmart_switch = {}\nsmart_switch_fixed_only = {}\nclipboard_fallback_enabled = {}\nclipboard_restore_delay_ms = {}\n",
        cfg.engine.enabled,
        method,
        cfg.charset.as_str(),
        tone_rule,
        cfg.engine.free_tone_marking,
        cfg.engine.spell_check,
        cfg.engine.restore_on_esc,
        cfg.engine.smart_w,
        cfg.macro_enabled,
        cfg.trigger_on_tab_only,
        hotkey,
        cfg.hold_bypass_vk,
        cfg.auto_start,
        cfg.run_as_admin,
        cfg.smart_switch,
        cfg.smart_switch_fixed_only,
        cfg.clipboard_fallback_enabled,
        cfg.clipboard_restore_delay_ms,
    );

    if !cfg.paced_apps.is_empty() {
        push_string_array_line(&mut out, "paced_apps", &cfg.paced_apps);
    }
    push_string_array_line(
        &mut out,
        "clipboard_fallback_apps",
        &cfg.clipboard_fallback_apps,
    );

    if !cfg.macros.is_empty() {
        out.push_str("\n[macros]\n");
        for (k, v) in cfg.macros.iter() {
            out.push_str(k);
            out.push_str(" = \"");
            push_toml_escaped(&mut out, v);
            out.push_str("\"\n");
        }
    }

    for rule in cfg.exclusions.iter() {
        out.push_str("\n[[exclusions]]\n");
        out.push_str("exe = \"");
        push_toml_escaped(&mut out, &rule.exe);
        out.push_str("\"\ntitle = \"");
        push_toml_escaped(&mut out, &rule.title);
        out.push_str("\"\ncontrol_type = \"");
        push_toml_escaped(&mut out, &rule.control_type);
        out.push_str("\"\nallow = ");
        out.push_str(if rule.allow { "true\n" } else { "false\n" });
    }

    for profile in cfg.game_profiles.iter() {
        out.push_str("\n[[game_profiles]]\n");
        out.push_str("name = \"");
        push_toml_escaped(&mut out, &profile.name);
        out.push_str("\"\nexecutable = \"");
        push_toml_escaped(&mut out, &profile.executable);
        out.push_str("\"\nenabled = ");
        out.push_str(if profile.enabled { "true\n" } else { "false\n" });
        let act: Vec<Box<str>> = profile
            .activate_keys
            .iter()
            .map(|&hk| format_hotkey_toml(hk).into_boxed_str())
            .collect();
        push_string_array_line(&mut out, "activate_keys", &act);
        let deact: Vec<Box<str>> = profile
            .deactivate_keys
            .iter()
            .map(|&hk| format_hotkey_toml(hk).into_boxed_str())
            .collect();
        push_string_array_line(&mut out, "deactivate_keys", &deact);
    }

    for rule in cfg.app_rules.iter() {
        if rule.executable.trim().is_empty() {
            continue;
        }
        out.push_str("\n[[app_rules]]\n");
        out.push_str("name = \"");
        push_toml_escaped(&mut out, &rule.name);
        out.push_str("\"\nexecutable = \"");
        push_toml_escaped(&mut out, &rule.executable);
        out.push_str("\"\n");
        if !rule.exe_path.is_empty() {
            out.push_str("exe_path = \"");
            push_toml_escaped(&mut out, &rule.exe_path);
            out.push_str("\"\n");
        }
        out.push_str("mode = \"");
        out.push_str(rule.mode.as_str());
        out.push_str("\"\n");
        if let Some(last) = rule.last_enabled {
            out.push_str("last_enabled = ");
            out.push_str(if last { "true\n" } else { "false\n" });
        }
        if let Some(m) = rule.input_method {
            out.push_str("input_method = \"");
            out.push_str(match m {
                InputMethod::Telex => "telex",
                InputMethod::Vni => "vni",
            });
            out.push_str("\"\n");
        }
        if let Some(c) = rule.charset {
            out.push_str("charset = \"");
            out.push_str(c.as_str());
            out.push_str("\"\n");
        }
        out.push_str("auto_learned = ");
        out.push_str(if rule.auto_learned {
            "true\n"
        } else {
            "false\n"
        });
    }

    out
}

pub fn parse_toml(content: &str) -> AppConfig {
    let mut cfg = AppConfig::default();
    let mut section = Section::Root;
    let mut parsed_macros: Vec<(Box<str>, Box<str>)> = Vec::new();
    let mut parsed_rules: Vec<ExclusionRule> = Vec::new();
    let mut parsed_games: Vec<GameProfile> = Vec::new();
    let mut parsed_app_rules: Vec<AppRule> = Vec::new();
    let mut parsed_app_modes: Vec<(Box<str>, bool)> = Vec::new();
    let mut saw_exclusions = false;

    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed == "[macros]" {
            section = Section::Macros;
            continue;
        }
        if trimmed == "[app_modes]" {
            section = Section::AppModes;
            continue;
        }
        if trimmed == "[[app_rules]]" {
            section = Section::AppRule;
            parsed_app_rules.push(AppRule {
                name: Box::from(""),
                executable: Box::from(""),
                exe_path: Box::from(""),
                mode: AppRuleMode::RememberLast,
                last_enabled: None,
                input_method: None,
                charset: None,
                auto_learned: false,
            });
            continue;
        }
        if trimmed == "[[exclusions]]" {
            saw_exclusions = true;
            section = Section::Exclusion;
            parsed_rules.push(ExclusionRule {
                exe: Box::from("*"),
                title: Box::from("*"),
                control_type: Box::from("*"),
                allow: false,
            });
            continue;
        }
        if trimmed == "[[game_profiles]]" {
            section = Section::GameProfile;
            parsed_games.push(GameProfile {
                name: Box::from(""),
                executable: Box::from(""),
                enabled: true,
                activate_keys: Box::default(),
                deactivate_keys: Box::default(),
            });
            continue;
        }
        if trimmed.starts_with('[') {
            section = Section::Other;
            continue;
        }

        let Some((raw_key, raw_val)) = trimmed.split_once('=') else {
            continue;
        };
        let key = raw_key.trim();
        let val = unescape_toml_string(raw_val.trim());

        match section {
            Section::Root => match key {
                "enabled" => cfg.engine.enabled = parse_bool(&val, cfg.engine.enabled),
                "input_method" => {
                    cfg.engine.input_method = match val.as_str() {
                        "vni" => InputMethod::Vni,
                        _ => InputMethod::Telex,
                    };
                }
                "charset" => cfg.charset = Charset::parse(&val),
                "tone_rule" => {
                    cfg.engine.tone_rule = match val.as_str() {
                        "traditional" => ToneRule::Traditional,
                        _ => ToneRule::Modern,
                    };
                }
                "free_tone_marking" => {
                    cfg.engine.free_tone_marking = parse_bool(&val, cfg.engine.free_tone_marking)
                }
                "spell_check" => cfg.engine.spell_check = parse_bool(&val, cfg.engine.spell_check),
                "restore_on_esc" => {
                    cfg.engine.restore_on_esc = parse_bool(&val, cfg.engine.restore_on_esc)
                }
                "smart_w" => cfg.engine.smart_w = parse_bool(&val, cfg.engine.smart_w),
                "macro_enabled" => cfg.macro_enabled = parse_bool(&val, cfg.macro_enabled),
                "trigger_on_tab_only" => {
                    cfg.trigger_on_tab_only = parse_bool(&val, cfg.trigger_on_tab_only)
                }
                "hotkey" => cfg.hotkey = parse_hotkey(&val),
                "hold_bypass_vk" => {
                    cfg.hold_bypass_vk = parse_hold_vk(&val).unwrap_or(cfg.hold_bypass_vk);
                }
                "auto_start" => cfg.auto_start = parse_bool(&val, cfg.auto_start),
                "run_as_admin" => cfg.run_as_admin = parse_bool(&val, cfg.run_as_admin),
                "smart_switch" => cfg.smart_switch = parse_bool(&val, cfg.smart_switch),
                "smart_switch_fixed_only" => {
                    cfg.smart_switch_fixed_only = parse_bool(&val, cfg.smart_switch_fixed_only)
                }
                "clipboard_fallback_enabled" => {
                    cfg.clipboard_fallback_enabled =
                        parse_bool(&val, cfg.clipboard_fallback_enabled)
                }
                "clipboard_restore_delay_ms" => {
                    if let Ok(ms) = val.parse::<u32>() {
                        cfg.clipboard_restore_delay_ms = ms;
                    }
                }
                "paced_apps" => {
                    if let Some(list) = parse_string_array(raw_val.trim(), true) {
                        cfg.paced_apps = list;
                    }
                }
                "clipboard_fallback_apps" => {
                    if let Some(list) = parse_string_array(raw_val.trim(), false) {
                        cfg.clipboard_fallback_apps = list;
                    }
                }
                _ => {}
            },
            Section::Macros => {
                let trigger = key.trim_matches('"');
                if !trigger.is_empty() {
                    parsed_macros.push((Box::from(trigger), val.into_boxed_str()));
                }
            }
            Section::Exclusion => {
                if let Some(rule) = parsed_rules.last_mut() {
                    match key {
                        "exe" => rule.exe = val.into_boxed_str(),
                        "title" => rule.title = val.into_boxed_str(),
                        "control_type" => rule.control_type = val.into_boxed_str(),
                        "allow" => rule.allow = parse_bool(&val, rule.allow),
                        _ => {}
                    }
                }
            }
            Section::GameProfile => {
                if let Some(profile) = parsed_games.last_mut() {
                    match key {
                        "name" => profile.name = val.into_boxed_str(),
                        "executable" => profile.executable = val.into_boxed_str(),
                        "enabled" => profile.enabled = parse_bool(&val, profile.enabled),
                        "activate_keys" => {
                            if let Some(keys) = parse_hotkey_array(raw_val.trim()) {
                                profile.activate_keys = keys;
                            }
                        }
                        "deactivate_keys" => {
                            if let Some(keys) = parse_hotkey_array(raw_val.trim()) {
                                profile.deactivate_keys = keys;
                            }
                        }
                        _ => {}
                    }
                }
            }
            Section::AppRule => {
                if let Some(rule) = parsed_app_rules.last_mut() {
                    match key {
                        "name" => rule.name = val.into_boxed_str(),
                        "executable" => {
                            rule.executable = val.trim().to_ascii_lowercase().into_boxed_str()
                        }
                        "exe_path" => rule.exe_path = val.into_boxed_str(),
                        "mode" => rule.mode = AppRuleMode::parse(&val),
                        "last_enabled" => {
                            rule.last_enabled = match val.as_str() {
                                "true" => Some(true),
                                "false" => Some(false),
                                _ => None,
                            };
                        }
                        "input_method" => {
                            rule.input_method = match val.as_str() {
                                "telex" => Some(InputMethod::Telex),
                                "vni" => Some(InputMethod::Vni),
                                _ => None,
                            };
                        }
                        "charset" => {
                            rule.charset = match val.as_str() {
                                "unicode" => Some(Charset::Unicode),
                                "tcvn3" => Some(Charset::Tcvn3),
                                "vni_windows" => Some(Charset::VniWindows),
                                _ => None,
                            };
                        }
                        "auto_learned" => rule.auto_learned = parse_bool(&val, rule.auto_learned),
                        _ => {}
                    }
                }
            }
            Section::AppModes => {
                let exe_key = unescape_toml_string(key).trim().to_ascii_lowercase();
                if !exe_key.is_empty() {
                    let parsed = match val.as_str() {
                        "true" => Some(true),
                        "false" => Some(false),
                        _ => None,
                    };
                    if let Some(enabled) = parsed {
                        upsert_legacy_app_mode(&mut parsed_app_modes, exe_key, enabled);
                    }
                }
            }
            Section::Other => {}
        }
    }

    if !parsed_macros.is_empty() {
        cfg.macros = MacroTable::from_pairs(parsed_macros);
    }
    if saw_exclusions {
        cfg.exclusions = parsed_rules.into_boxed_slice();
    }
    if !parsed_games.is_empty() {
        cfg.game_profiles = parsed_games.into_boxed_slice();
    }

    let mut final_app_rules: Vec<AppRule> = Vec::with_capacity(parsed_app_rules.len());
    for mut rule in parsed_app_rules {
        let exe = rule.executable.trim().to_ascii_lowercase();
        if exe.is_empty() {
            continue;
        }
        rule.executable = exe.clone().into_boxed_str();
        if rule.name.trim().is_empty() {
            rule.name = derive_app_name(&exe).into_boxed_str();
        }
        if let Some(pos) = final_app_rules
            .iter()
            .position(|existing| existing.executable.eq_ignore_ascii_case(&exe))
        {
            final_app_rules[pos] = rule;
        } else {
            final_app_rules.push(rule);
        }
    }
    // chuyển dữ liệu [app_modes] cũ sang [[app_rules]] mà không ghi đè rule mới
    for (exe, enabled) in parsed_app_modes {
        if !final_app_rules
            .iter()
            .any(|r| r.executable.eq_ignore_ascii_case(&exe))
        {
            final_app_rules.push(AppRule {
                name: derive_app_name(&exe).into_boxed_str(),
                executable: exe,
                exe_path: Box::from(""),
                mode: AppRuleMode::RememberLast,
                last_enabled: Some(enabled),
                input_method: None,
                charset: None,
                auto_learned: true,
            });
        }
    }
    if !final_app_rules.is_empty() {
        trim_app_rules_to_cap(&mut final_app_rules);
        cfg.app_rules = final_app_rules.into_boxed_slice();
    }
    cfg
}

#[derive(Clone, Copy)]
enum Section {
    Root,
    Macros,
    Exclusion,
    GameProfile,
    AppRule,
    AppModes,
    Other,
}

fn parse_hotkey_array(raw: &str) -> Option<Box<[ToggleHotkey]>> {
    let items = parse_string_array(raw, false)?;
    let keys: Vec<ToggleHotkey> = items
        .iter()
        .map(|s| parse_hotkey(s))
        .filter(|hk| !(hk.modifiers == 0 && hk.virtual_key == 0))
        .collect();
    Some(keys.into_boxed_slice())
}

fn parse_bool(raw: &str, default_val: bool) -> bool {
    match raw {
        "true" => true,
        "false" => false,
        _ => default_val,
    }
}

fn parse_hold_vk(raw: &str) -> Option<u16> {
    match raw.to_ascii_lowercase().as_str() {
        "ralt" | "right_alt" => Some(0xA5),
        "rctrl" | "right_ctrl" => Some(0xA3),
        "none" | "off" => Some(0),
        other => other.parse::<u16>().ok(),
    }
}

fn push_string_array_line(out: &mut String, key: &str, items: &[Box<str>]) {
    out.push_str(key);
    out.push_str(" = [");
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        out.push('"');
        push_toml_escaped(out, item);
        out.push('"');
    }
    out.push_str("]\n");
}

fn parse_string_array(raw: &str, force_lowercase: bool) -> Option<Box<[Box<str>]>> {
    let inner = raw.strip_prefix('[')?.strip_suffix(']')?;
    let mut items: Vec<Box<str>> = Vec::new();
    for part in inner.split(',') {
        let item = part.trim().trim_matches('"');
        if !item.is_empty() {
            let owned = if force_lowercase {
                item.to_ascii_lowercase()
            } else {
                item.to_string()
            };
            items.push(owned.into_boxed_str());
        }
    }
    Some(items.into_boxed_slice())
}

fn push_toml_escaped(out: &mut String, text: &str) {
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
}

fn unescape_toml_string(raw: &str) -> String {
    let inner = raw
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(raw);
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some(other) => out.push(other),
                None => break,
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portable_config_toml_roundtrip_preserves_macros_and_rules() {
        let mut lol = GameProfile::default_for_exe("League of Legends", "League of Legends.exe");
        lol.activate_keys = vec![
            parse_hotkey("Enter"),
            parse_hotkey("Shift + Enter"),
            parse_hotkey("T"),
            parse_hotkey("/"),
        ]
        .into_boxed_slice();
        let cfg = AppConfig {
            macro_enabled: true,
            trigger_on_tab_only: true,
            run_as_admin: true,
            clipboard_fallback_enabled: false,
            clipboard_restore_delay_ms: 40,
            clipboard_fallback_apps: vec![Box::from("GenshinImpact.exe"), Box::from("Honkai.exe")]
                .into_boxed_slice(),
            game_profiles: vec![lol].into_boxed_slice(),
            macros: MacroTable::from_pairs(vec![
                ("dt".into(), "Ngày {{date}} lúc {{time}}".into()),
                ("vn".into(), "Việt Nam".into()),
            ]),
            ..AppConfig::default()
        };

        let text = serialize_toml(&cfg);
        assert!(text.contains("clipboard_fallback_enabled = false"));
        assert!(text.contains("clipboard_fallback_apps = [\"GenshinImpact.exe\", \"Honkai.exe\"]"));
        assert!(text.contains("clipboard_restore_delay_ms = 40"));
        assert!(text.contains("[[game_profiles]]"));
        let parsed = parse_toml(&text);
        assert_eq!(parsed, cfg);
    }

    #[test]
    fn config_hot_reload_roundtrip_stress_ten_thousand_times() {
        let mut cfg = AppConfig {
            clipboard_fallback_enabled: true,
            macro_enabled: true,
            ..AppConfig::default()
        };
        for i in 0..10_000usize {
            cfg.engine.enabled = i % 2 == 0;
            cfg.clipboard_fallback_enabled = i % 3 == 0;
            let serialized = serialize_toml(&cfg);
            let parsed = parse_toml(&serialized);
            assert_eq!(parsed.engine.enabled, cfg.engine.enabled);
            assert_eq!(
                parsed.clipboard_fallback_enabled,
                cfg.clipboard_fallback_enabled
            );
        }
    }

    #[test]
    fn custom_hotkey_roundtrip_and_legacy_aliases_work() {
        assert_eq!(parse_hotkey("ctrl_shift"), ToggleHotkey::ctrl_shift());
        assert_eq!(parse_hotkey("alt_z"), ToggleHotkey::alt_z());
        assert_eq!(
            parse_hotkey("none"),
            ToggleHotkey {
                modifiers: 0,
                virtual_key: 0
            }
        );

        let custom = ToggleHotkey {
            modifiers: ToggleHotkey::MOD_CTRL | ToggleHotkey::MOD_ALT,
            virtual_key: 0x20,
        };
        let label = format_hotkey_toml(custom);
        assert_eq!(label, "Ctrl + Alt + Space");
        assert_eq!(parse_hotkey(&label), custom);

        let f8 = ToggleHotkey {
            modifiers: 0,
            virtual_key: 0x77,
        };
        assert_eq!(parse_hotkey(&format_hotkey_toml(f8)), f8);
    }

    #[test]
    fn smart_switch_app_rules_roundtrip_migration_and_eviction() {
        let mut cfg = AppConfig {
            smart_switch: true,
            smart_switch_fixed_only: false,
            ..AppConfig::default()
        };
        assert!(cfg.record_auto_app_mode("Code.exe", "C:\\VSCode\\Code.exe", false));
        assert!(!cfg.record_auto_app_mode("code.exe", "", false));
        assert!(cfg.record_auto_app_mode("chrome.exe", "", true));
        assert_eq!(cfg.get_app_mode("code.exe"), Some(false));
        assert_eq!(cfg.get_app_mode("CHROME.EXE"), Some(true));

        cfg.upsert_app_rule(AppRule {
            name: Box::from("Terminal"),
            executable: Box::from("WindowsTerminal.exe"),
            exe_path: Box::from("C:\\Windows\\wt.exe"),
            mode: AppRuleMode::AlwaysEn,
            last_enabled: None,
            input_method: Some(InputMethod::Telex),
            charset: Some(Charset::Unicode),
            auto_learned: false,
        });
        cfg.upsert_app_rule(AppRule {
            name: Box::from("Word"),
            executable: Box::from("WINWORD.EXE"),
            exe_path: Box::from(""),
            mode: AppRuleMode::AlwaysVi,
            last_enabled: None,
            input_method: Some(InputMethod::Vni),
            charset: Some(Charset::VniWindows),
            auto_learned: false,
        });
        cfg.upsert_app_rule(AppRule {
            name: Box::from("Notepad"),
            executable: Box::from("notepad.exe"),
            exe_path: Box::from(""),
            mode: AppRuleMode::Ignore,
            last_enabled: None,
            input_method: None,
            charset: None,
            auto_learned: false,
        });

        assert_eq!(cfg.get_app_mode("windowsterminal.exe"), Some(false));
        assert_eq!(cfg.get_app_mode("winword.exe"), Some(true));
        assert_eq!(cfg.get_app_mode("notepad.exe"), None);

        let text = serialize_toml(&cfg);
        assert!(text.contains("smart_switch_fixed_only = false"));
        assert!(text.contains("[[app_rules]]"));
        let parsed = parse_toml(&text);
        assert_eq!(parsed, cfg);

        // kiểm tra di trú từ [app_modes] cũ không ghi đè rule mới đã có
        let legacy_toml = r#"
enabled = true
[[app_rules]]
name = "VS Code"
executable = "code.exe"
mode = "always_en"
auto_learned = false

[app_modes]
"code.exe" = true
"discord.exe" = true
"#;
        let migrated = parse_toml(legacy_toml);
        assert_eq!(migrated.get_app_mode("code.exe"), Some(false));
        assert_eq!(migrated.get_app_mode("discord.exe"), Some(true));

        // xóa lịch sử tự nhớ phải giữ lại các rule cố định
        cfg.clear_auto_learned_app_rules();
        assert_eq!(cfg.get_app_rule("code.exe"), None);
        assert_eq!(cfg.get_app_rule("chrome.exe"), None);
        assert!(cfg.get_app_rule("windowsterminal.exe").is_some());
        assert!(cfg.get_app_rule("notepad.exe").is_some());

        // khi đầy MAX_APP_RULES, ưu tiên đẩy app tự nhớ cũ nhất trước khi đụng rule cố định
        let mut capped = AppConfig::default();
        capped.upsert_app_rule(AppRule {
            name: Box::from("Pinned"),
            executable: Box::from("pinned.exe"),
            exe_path: Box::from(""),
            mode: AppRuleMode::AlwaysVi,
            last_enabled: None,
            input_method: None,
            charset: None,
            auto_learned: false,
        });
        for i in 0..MAX_APP_RULES {
            assert!(capped.record_auto_app_mode(&format!("app{i}.exe"), "", i % 2 == 0));
        }
        assert_eq!(capped.app_rules.len(), MAX_APP_RULES);
        assert!(capped.get_app_rule("pinned.exe").is_some());
        assert_eq!(capped.get_app_rule("app0.exe"), None);
        assert_eq!(capped.get_app_mode("app1.exe"), Some(false));
    }
}

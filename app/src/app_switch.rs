use core::ptr;

use app_config::{AppConfig, AppRuleMode, Charset};
use vi_engine::InputMethod;
use windows_sys::Win32::Foundation::{CloseHandle, HWND};
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowExW, GetWindowThreadProcessId};

const CACHE_CAPACITY: usize = 64;
const CORE_WINDOW_CLASS_WIDE: &[u16] = &[
    b'W' as u16,
    b'i' as u16,
    b'n' as u16,
    b'd' as u16,
    b'o' as u16,
    b'w' as u16,
    b's' as u16,
    b'.' as u16,
    b'U' as u16,
    b'I' as u16,
    b'.' as u16,
    b'C' as u16,
    b'o' as u16,
    b'r' as u16,
    b'e' as u16,
    b'.' as u16,
    b'C' as u16,
    b'o' as u16,
    b'r' as u16,
    b'e' as u16,
    b'W' as u16,
    b'i' as u16,
    b'n' as u16,
    b'd' as u16,
    b'o' as u16,
    b'w' as u16,
    0,
];

#[derive(Debug, Clone)]
struct CacheEntry {
    hwnd: usize,
    pid: u32,
    exe_path_lower: Box<str>,
    exe_name_lower: Box<str>,
    tick: u64,
}

// bộ nhớ đệm lru theo cặp (hwnd, pid) giúp alt+tab giữa các cửa sổ đang mở không cần gọi syscall
#[derive(Debug, Default)]
pub struct ProcessExeCache {
    entries: Vec<CacheEntry>,
    clock: u64,
}

impl ProcessExeCache {
    pub fn resolve(&mut self, hwnd: HWND, pid: u32) -> Option<(&str, &str)> {
        if hwnd.is_null() || pid == 0 {
            return None;
        }
        let hwnd_key = hwnd as usize;
        self.clock = self.clock.wrapping_add(1);
        let now = self.clock;

        if let Some(pos) = self
            .entries
            .iter()
            .position(|e| e.hwnd == hwnd_key && e.pid == pid)
        {
            self.entries[pos].tick = now;
            let entry = &self.entries[pos];
            return Some((&entry.exe_path_lower, &entry.exe_name_lower));
        }

        let (mut exe_path_lower, mut exe_name_lower) = query_process_exe_lower(pid)?;

        // tách tiến trình thực của app uwp (whatsapp, store...) thay vì gộp chung applicationframehost.exe
        if exe_name_lower.as_ref() == "applicationframehost.exe"
            && let Some(core_hwnd) = unsafe {
                let child = FindWindowExW(
                    hwnd,
                    ptr::null_mut(),
                    CORE_WINDOW_CLASS_WIDE.as_ptr(),
                    ptr::null(),
                );
                if child.is_null() { None } else { Some(child) }
            }
        {
            let mut child_pid = 0u32;
            unsafe { GetWindowThreadProcessId(core_hwnd, &mut child_pid) };
            if child_pid != 0
                && child_pid != pid
                && let Some((child_path, child_name)) = query_process_exe_lower(child_pid)
            {
                exe_path_lower = child_path;
                exe_name_lower = child_name;
            }
        }

        let new_entry = CacheEntry {
            hwnd: hwnd_key,
            pid,
            exe_path_lower,
            exe_name_lower,
            tick: now,
        };

        let idx = if self.entries.len() < CACHE_CAPACITY {
            self.entries.push(new_entry);
            self.entries.len() - 1
        } else {
            let lru_pos = self
                .entries
                .iter()
                .enumerate()
                .min_by_key(|(_, e)| e.tick)
                .map(|(i, _)| i)
                .unwrap_or(0);
            self.entries[lru_pos] = new_entry;
            lru_pos
        };

        let entry = &self.entries[idx];
        Some((&entry.exe_path_lower, &entry.exe_name_lower))
    }
}

fn query_process_exe_lower(pid: u32) -> Option<(Box<str>, Box<str>)> {
    let proc_handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if proc_handle.is_null() {
        return None;
    }

    let mut path_buf = [0u16; 260];
    let mut len = path_buf.len() as u32;
    let ok = unsafe { QueryFullProcessImageNameW(proc_handle, 0, path_buf.as_mut_ptr(), &mut len) };
    unsafe { CloseHandle(proc_handle) };
    if ok == 0 || len == 0 {
        return None;
    }

    let full_lower = String::from_utf16_lossy(&path_buf[..len as usize]).to_ascii_lowercase();
    let name_lower = full_lower.rsplit('\\').next().unwrap_or(&full_lower);
    if name_lower.is_empty() {
        return None;
    }
    Some((Box::from(full_lower.as_str()), Box::from(name_lower)))
}

pub fn is_ignored_self_exe(exe_name_lower: &str) -> bool {
    matches!(exe_name_lower, "cgtypevn.exe" | "cgtypevn-settings.exe")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SwitchOutcome {
    pub new_enabled: Option<bool>,
    pub input_method_override: Option<InputMethod>,
    pub charset_override: Option<Charset>,
    pub modes_dirty: bool,
}

#[derive(Debug, Default)]
pub struct SmartSwitchTracker {
    active_app_exe: Option<Box<str>>,
    active_app_path: Option<Box<str>>,
    in_game_mode: bool,
}

impl SmartSwitchTracker {
    pub const fn in_game_mode(&self) -> bool {
        self.in_game_mode
    }

    #[cfg(test)]
    pub fn active_app_exe(&self) -> Option<&str> {
        self.active_app_exe.as_deref()
    }

    pub fn on_process_focus(
        &mut self,
        cfg: &mut AppConfig,
        current_enabled: bool,
        exe_name_lower: &str,
        exe_path_lower: &str,
        game_active: bool,
        game_transition_enabled: Option<bool>,
    ) -> SwitchOutcome {
        if exe_name_lower.is_empty() || is_ignored_self_exe(exe_name_lower) {
            return SwitchOutcome {
                new_enabled: None,
                input_method_override: None,
                charset_override: None,
                modes_dirty: false,
            };
        }

        let mut modes_dirty = false;
        let was_in_game = self.in_game_mode;
        let same_app = !was_in_game && self.active_app_exe.as_deref() == Some(exe_name_lower);

        if cfg.smart_switch
            && !was_in_game
            && !same_app
            && let Some(prev_exe) = self.active_app_exe.as_deref()
        {
            let prev_pinned = cfg
                .get_app_rule(prev_exe)
                .is_some_and(|r| r.mode.is_pinned());
            if !prev_pinned && !cfg.smart_switch_fixed_only {
                let prev_path = self.active_app_path.as_deref().unwrap_or("");
                if cfg.record_auto_app_mode(prev_exe, prev_path, current_enabled) {
                    modes_dirty = true;
                }
            }
        }

        self.active_app_exe = Some(Box::from(exe_name_lower));
        self.active_app_path = if exe_path_lower.is_empty() {
            None
        } else {
            Some(Box::from(exe_path_lower))
        };

        if game_active {
            self.in_game_mode = true;
            return SwitchOutcome {
                new_enabled: game_transition_enabled,
                input_method_override: None,
                charset_override: None,
                modes_dirty,
            };
        }

        self.in_game_mode = false;
        let effective_enabled = game_transition_enabled.unwrap_or(current_enabled);
        let mut final_new_enabled = game_transition_enabled;
        let mut input_method_override = None;
        let mut charset_override = None;

        if cfg.smart_switch
            && let Some(rule_pos) = cfg
                .app_rules
                .iter()
                .position(|r| r.executable.eq_ignore_ascii_case(exe_name_lower))
        {
            let (rule_mode, rule_last, needs_path_backfill, rule_method, rule_charset) = {
                let rule = &cfg.app_rules[rule_pos];
                (
                    rule.mode,
                    rule.last_enabled,
                    rule.exe_path.is_empty() && !exe_path_lower.is_empty(),
                    rule.input_method,
                    rule.charset,
                )
            };
            input_method_override = rule_method;
            charset_override = rule_charset;

            if needs_path_backfill {
                let mut list = cfg.app_rules.to_vec();
                list[rule_pos].exe_path = Box::from(exe_path_lower);
                cfg.app_rules = list.into_boxed_slice();
                modes_dirty = true;
            }

            match rule_mode {
                AppRuleMode::AlwaysVi => {
                    if !effective_enabled {
                        final_new_enabled = Some(true);
                    }
                }
                AppRuleMode::AlwaysEn => {
                    if effective_enabled {
                        final_new_enabled = Some(false);
                    }
                }
                AppRuleMode::Ignore => {}
                AppRuleMode::RememberLast => {
                    if !cfg.smart_switch_fixed_only
                        && !same_app
                        && let Some(saved_enabled) = rule_last
                        && saved_enabled != effective_enabled
                    {
                        final_new_enabled = Some(saved_enabled);
                    }
                }
            }
        }

        SwitchOutcome {
            new_enabled: final_new_enabled,
            input_method_override,
            charset_override,
            modes_dirty,
        }
    }

    pub fn record_manual_toggle(&self, cfg: &mut AppConfig, enabled: bool) -> bool {
        if !cfg.smart_switch || cfg.smart_switch_fixed_only || self.in_game_mode {
            return false;
        }
        let Some(active) = self.active_app_exe.as_deref() else {
            return false;
        };
        if cfg.get_app_rule(active).is_some_and(|r| r.mode.is_pinned()) {
            return false;
        }
        let path = self.active_app_path.as_deref().unwrap_or("");
        cfg.record_auto_app_mode(active, path, enabled)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_config::AppRule;

    fn make_rule(exe: &str, mode: AppRuleMode) -> AppRule {
        AppRule {
            name: Box::from(exe),
            executable: Box::from(exe),
            exe_path: Box::from(""),
            mode,
            last_enabled: None,
            input_method: None,
            charset: None,
            auto_learned: false,
        }
    }

    #[test]
    fn smart_switch_saves_on_leave_and_restores_on_return() {
        let mut cfg = AppConfig::default();
        let mut tracker = SmartSwitchTracker::default();
        let mut enabled = true;

        // bắt đầu ở trình duyệt với tiếng việt (true)
        let out = tracker.on_process_focus(
            &mut cfg,
            enabled,
            "chrome.exe",
            "c:\\chrome.exe",
            false,
            None,
        );
        assert_eq!(out.new_enabled, None);
        assert!(!out.modes_dirty);

        // chuyển sang vs code (chưa có trong lịch sử) -> lưu chrome.exe = true và giữ nguyên true
        let out =
            tracker.on_process_focus(&mut cfg, enabled, "code.exe", "c:\\code.exe", false, None);
        assert_eq!(out.new_enabled, None);
        assert!(out.modes_dirty);
        assert_eq!(cfg.get_app_mode("chrome.exe"), Some(true));

        // người dùng tắt tiếng việt ở vs code
        enabled = false;
        assert!(tracker.record_manual_toggle(&mut cfg, enabled));
        assert_eq!(cfg.get_app_mode("code.exe"), Some(false));

        // quay lại chrome.exe -> tự động bật lại tiếng việt (true)
        let out = tracker.on_process_focus(
            &mut cfg,
            enabled,
            "chrome.exe",
            "c:\\chrome.exe",
            false,
            None,
        );
        assert_eq!(out.new_enabled, Some(true));
        enabled = out.new_enabled.unwrap_or(enabled);

        // chuyển sang vs code -> tự động tắt về tiếng anh (false)
        let out =
            tracker.on_process_focus(&mut cfg, enabled, "code.exe", "c:\\code.exe", false, None);
        assert_eq!(out.new_enabled, Some(false));
    }

    #[test]
    fn smart_switch_handles_game_mode_and_unseen_apps_without_polluting_game_exe() {
        let mut cfg = AppConfig::default();
        cfg.record_auto_app_mode("code.exe", "c:\\code.exe", false);
        let mut tracker = SmartSwitchTracker::default();

        let _ = tracker.on_process_focus(&mut cfg, true, "chrome.exe", "", false, None);

        // ưu tiên 1: game mode thắng cả quy tắc app cố định
        let out = tracker.on_process_focus(&mut cfg, true, "game.exe", "", true, Some(false));
        assert_eq!(out.new_enabled, Some(false));
        assert!(tracker.in_game_mode());
        assert_eq!(cfg.get_app_mode("chrome.exe"), Some(true));
        assert_eq!(cfg.get_app_mode("game.exe"), None);

        // từ game alt-tab sang code.exe (đã lưu false) -> dùng false chứ không dùng true của chrome
        let out = tracker.on_process_focus(&mut cfg, false, "code.exe", "", false, Some(true));
        assert_eq!(out.new_enabled, Some(false));
        assert!(!tracker.in_game_mode());
        assert_eq!(cfg.get_app_mode("game.exe"), None);

        // alt-tab từ game sang app chưa lưu -> khôi phục trạng thái trước game
        let _ = tracker.on_process_focus(&mut cfg, false, "game.exe", "", true, Some(false));
        let out = tracker.on_process_focus(&mut cfg, false, "notepad.exe", "", false, Some(true));
        assert_eq!(out.new_enabled, Some(true));
    }

    #[test]
    fn pinned_rules_fixed_only_ignore_and_per_app_overrides_work_strictly() {
        let mut cfg = AppConfig {
            smart_switch: true,
            smart_switch_fixed_only: true,
            ..AppConfig::default()
        };
        let mut word = make_rule("winword.exe", AppRuleMode::AlwaysVi);
        word.input_method = Some(InputMethod::Vni);
        word.charset = Some(Charset::VniWindows);
        cfg.upsert_app_rule(word);
        cfg.upsert_app_rule(make_rule("windowsterminal.exe", AppRuleMode::AlwaysEn));
        cfg.upsert_app_rule(make_rule("obs64.exe", AppRuleMode::Ignore));

        let mut tracker = SmartSwitchTracker::default();

        // fixed_only bật -> app lạ không được tự thêm vào danh sách
        let out = tracker.on_process_focus(&mut cfg, true, "notepad.exe", "", false, None);
        assert_eq!(out.new_enabled, None);
        assert!(!out.modes_dirty);
        assert_eq!(cfg.get_app_rule("notepad.exe"), None);

        // vào terminal (luôn tiếng anh) -> ép false, manual toggle không ghi đè rule cố định
        let out = tracker.on_process_focus(&mut cfg, true, "windowsterminal.exe", "", false, None);
        assert_eq!(out.new_enabled, Some(false));
        assert!(!tracker.record_manual_toggle(&mut cfg, true));
        assert_eq!(cfg.get_app_mode("windowsterminal.exe"), Some(false));

        // vào word (luôn tiếng việt + override VNI / VniWindows) -> ép true và bật override
        let out = tracker.on_process_focus(&mut cfg, false, "winword.exe", "", false, None);
        assert_eq!(out.new_enabled, Some(true));
        assert_eq!(out.input_method_override, Some(InputMethod::Vni));
        assert_eq!(out.charset_override, Some(Charset::VniWindows));

        // sang obs64 (bỏ qua) -> không đổi trạng thái V/E hiện tại và gỡ override của word
        let out = tracker.on_process_focus(&mut cfg, true, "obs64.exe", "", false, None);
        assert_eq!(out.new_enabled, None);
        assert_eq!(out.input_method_override, None);
        assert_eq!(out.charset_override, None);
    }

    #[test]
    fn smart_switch_disabled_and_ignores_settings_ui_process() {
        let mut cfg = AppConfig {
            smart_switch: false,
            ..AppConfig::default()
        };
        let mut tracker = SmartSwitchTracker::default();

        let out = tracker.on_process_focus(&mut cfg, true, "chrome.exe", "", false, None);
        assert_eq!(out.new_enabled, None);
        let out = tracker.on_process_focus(&mut cfg, true, "code.exe", "", false, None);
        assert_eq!(out.new_enabled, None);
        assert!(!tracker.record_manual_toggle(&mut cfg, false));
        assert!(cfg.app_rules.is_empty());

        cfg.smart_switch = true;
        let _ = tracker.on_process_focus(&mut cfg, true, "chrome.exe", "", false, None);
        let ignored =
            tracker.on_process_focus(&mut cfg, true, "cgtypevn-settings.exe", "", false, None);
        assert_eq!(ignored.new_enabled, None);
        assert_eq!(tracker.active_app_exe(), Some("chrome.exe"));
        assert_eq!(cfg.get_app_rule("cgtypevn-settings.exe"), None);
    }
}

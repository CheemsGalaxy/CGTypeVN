pub mod autostart;
pub mod clipboard;
pub mod config_store;
pub mod crash_log;
pub mod elevation;
pub mod macros;
pub mod whitelist;

use windows_sys::Win32::System::Memory::SetProcessWorkingSetSizeEx;
use windows_sys::Win32::System::Threading::GetCurrentProcess;
use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW, WM_APP};

pub const DAEMON_WINDOW_CLASS: &str = "CGTypeVN_TrayDaemon_Class";
pub const WM_APP_RELOAD_CONFIG: u32 = WM_APP + 10;
pub const WM_APP_SETTINGS_CLOSED: u32 = WM_APP + 11;
pub const WM_APP_TOGGLE_ADMIN: u32 = WM_APP + 12;
pub const WM_APP_HOTKEY_RECORDING: u32 = WM_APP + 13;
pub const WM_APP_OPEN_SETTINGS: u32 = WM_APP + 14;

pub use autostart::{
    SingleInstanceGuard, ensure_autostart_silent, is_auto_start_enabled,
    is_registry_autostart_enabled, set_auto_start,
};
pub use clipboard::{
    ClipboardAction, convert_clipboard_preserving_rich_text, convert_legacy_vietnamese_to_unicode,
    toggle_vietnamese_case, transform_cf_html, transform_rtf,
};
pub use config_store::{
    AppConfig, AppRule, AppRuleMode, Charset, ExclusionRule, MAX_APP_RULES, config_mtime,
    default_config_path, derive_app_name, format_hotkey_display, format_hotkey_toml,
    load_or_default, parse_hotkey, save,
};
pub use crash_log::{crash_log_path, install_crash_hook};
pub use elevation::{is_elevated, relaunch_de_elevated, relaunch_elevated};
pub use macros::{MacroTable, default_macros_path, expand_dynamic_vars};
pub use whitelist::{Whitelist, default_whitelist_path, whitelist_mtime};
pub use win_hook::GameProfile;

// ép windows thu hồi trang bộ nhớ chưa dùng về mức working set tối thiểu
pub fn trim_working_set() {
    unsafe {
        SetProcessWorkingSetSizeEx(GetCurrentProcess(), usize::MAX, usize::MAX, 0);
    }
}

pub fn notify_daemon_reload() -> bool {
    post_to_daemon(WM_APP_RELOAD_CONFIG, 0, 0)
}

pub fn notify_daemon_settings_closed() -> bool {
    post_to_daemon(WM_APP_SETTINGS_CLOSED, 0, 0)
}

pub fn notify_daemon_toggle_admin(enable_admin: bool, reopen_settings: bool) -> bool {
    post_to_daemon(
        WM_APP_TOGGLE_ADMIN,
        enable_admin as usize,
        reopen_settings as isize,
    )
}

pub fn notify_daemon_hotkey_recording(recording: bool) -> bool {
    post_to_daemon(WM_APP_HOTKEY_RECORDING, recording as usize, 0)
}

pub fn notify_daemon_open_settings() -> bool {
    post_to_daemon(WM_APP_OPEN_SETTINGS, 0, 0)
}

pub fn mark_reopen_settings() {
    if let Some(path) = marker_path(".cgtypevn-reopen-settings") {
        let _ = std::fs::write(path, b"1");
    }
}

pub fn take_reopen_settings_marker() -> bool {
    take_marker(".cgtypevn-reopen-settings")
}

pub fn mark_silent_restart() {
    if let Some(path) = marker_path(".cgtypevn-silent-restart") {
        let _ = std::fs::write(path, b"1");
    }
}

pub fn take_silent_restart_marker() -> bool {
    take_marker(".cgtypevn-silent-restart")
}

fn take_marker(name: &str) -> bool {
    let Some(path) = marker_path(name) else {
        return false;
    };
    if path.exists() {
        let _ = std::fs::remove_file(path);
        true
    } else {
        false
    }
}

fn marker_path(name: &str) -> Option<std::path::PathBuf> {
    Some(default_config_path()?.with_file_name(name))
}

fn post_to_daemon(msg: u32, wparam: usize, lparam: isize) -> bool {
    let class_wide = to_wide_null(DAEMON_WINDOW_CLASS);
    let hwnd = unsafe { FindWindowW(class_wide.as_ptr(), core::ptr::null()) };
    if hwnd.is_null() {
        return false;
    }
    unsafe { PostMessageW(hwnd, msg, wparam, lparam) != 0 }
}

pub(crate) fn to_wide_null(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(core::iter::once(0)).collect()
}

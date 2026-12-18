use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Accessibility::HWINEVENTHOOK;
use windows_sys::Win32::UI::WindowsAndMessaging::{GetClassNameW, GetForegroundWindow};

use crate::channel::HookEvent;
use crate::worker::with_hook_context;

const CLASS_NAME_BUF_LEN: usize = 64;

pub fn current_foreground_window() -> HWND {
    unsafe { GetForegroundWindow() }
}

pub fn is_browser_autocomplete_class(class_name: &str) -> bool {
    matches!(
        class_name,
        "Chrome_WidgetWin_1" | "Chrome_WidgetWin_0" | "MozillaWindowClass"
    )
}

pub fn is_ignored_shell_class(class_name: &str) -> bool {
    matches!(
        class_name,
        "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "NotifyIconOverflowWindow"
            | "TopLevelWindowForOverflowXamlIsland"
            | "TaskListThumbnailWnd"
            | "MultitaskingViewFrame"
            | "ForegroundStaging"
            | "XamlExplorerHostIslandWindow"
            | "Progman"
            | "WorkerW"
            | "#32768"
    )
}

// đọc class name trên stack để tránh cấp phát string khi chuyển cửa sổ liên tục
fn check_window_class(hwnd: HWND, pred: fn(&str) -> bool) -> bool {
    if hwnd.is_null() {
        return false;
    }

    let mut wide = [0u16; CLASS_NAME_BUF_LEN];
    let len = unsafe { GetClassNameW(hwnd, wide.as_mut_ptr(), CLASS_NAME_BUF_LEN as i32) };
    if len <= 0 {
        return false;
    }

    let mut ascii = [0u8; CLASS_NAME_BUF_LEN];
    let count = (len as usize).min(CLASS_NAME_BUF_LEN);
    for idx in 0..count {
        let unit = wide[idx];
        if unit > 0x7F {
            return false;
        }
        ascii[idx] = unit as u8;
    }

    core::str::from_utf8(&ascii[..count])
        .map(pred)
        .unwrap_or(false)
}

pub(crate) fn is_browser_autocomplete_window(hwnd: HWND) -> bool {
    check_window_class(hwnd, is_browser_autocomplete_class)
}

pub fn is_ignored_shell_window(hwnd: HWND) -> bool {
    check_window_class(hwnd, is_ignored_shell_class)
}

pub(crate) unsafe extern "system" fn win_event_proc(
    _hook: HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    _id_object: i32,
    _id_child: i32,
    _id_event_thread: u32,
    _dwms_event_time: u32,
) {
    let browser_safe = is_browser_autocomplete_window(hwnd);
    let fg_cb = with_hook_context(|ctx| {
        ctx.engine.reset();
        ctx.hotkey_tracker.reset();
        ctx.hold_bypass_active = false;
        ctx.last_hwnd = hwnd;
        ctx.is_browser_window = browser_safe;
        ctx.events.emit(HookEvent::ForegroundChanged {
            hwnd: hwnd as usize,
        });
        ctx.foreground_cb
    })
    .flatten();
    if let Some(cb) = fg_cb {
        cb(hwnd as usize);
    }
    crate::uia::notify_foreground_changed();
}

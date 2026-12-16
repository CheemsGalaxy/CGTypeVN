use core::ptr;

use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_RBUTTONDOWN,
};

use crate::state::mark_mouse_buffer_dirty;

pub(crate) const fn is_mouse_reset_message(msg: u32) -> bool {
    matches!(msg, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN)
}

pub(crate) unsafe extern "system" fn low_level_mouse_proc(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // chỉ lật 1 biến atomic để callback chuột không bao giờ mượn refcell hay tốn thời gian
    if code >= 0 && is_mouse_reset_message(wparam as u32) {
        mark_mouse_buffer_dirty();
    }
    unsafe { CallNextHookEx(ptr::null_mut(), code, wparam, lparam) }
}

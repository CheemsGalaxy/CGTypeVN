use std::mem::{size_of, zeroed};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::thread;
use std::time::Duration;

use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
    KEYEVENTF_UNICODE, SendInput, VK_BACK, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_RCONTROL, VK_RMENU,
    VK_RSHIFT,
};

use crate::state::MAGIC_EXTRA_INFO;

// chèn trước một ký tự khoảng trắng hẹp rồi xóa kèm để hủy vùng bôi đen autocomplete trên omnibox
pub const CHROME_AUTOCOMPLETE_NEUTRALIZER: u16 = 0x202F;

pub const MAX_INPUT_EVENTS: usize = 540;
const PACED_STEP_DELAY_MS: u64 = 2;
const INTERFERING_MODIFIERS: [u16; 6] = [
    VK_LSHIFT,
    VK_RSHIFT,
    VK_LCONTROL,
    VK_RCONTROL,
    VK_LMENU,
    VK_RMENU,
];

// dùng bộ đếm atomic thay cho thread_local để bảo vệ cả luồng gửi 2 nhịp bất đồng bộ
static INJECTING_DEPTH: AtomicUsize = AtomicUsize::new(0);

pub fn is_injecting() -> bool {
    INJECTING_DEPTH.load(Ordering::Acquire) > 0
}

pub(crate) struct InjectGuard;

impl InjectGuard {
    pub(crate) fn enter() -> Self {
        INJECTING_DEPTH.fetch_add(1, Ordering::AcqRel);
        Self
    }
}

impl Drop for InjectGuard {
    fn drop(&mut self) {
        INJECTING_DEPTH.fetch_sub(1, Ordering::AcqRel);
    }
}

#[derive(Clone, Copy)]
struct PacedJob {
    backspaces: u8,
    text: [char; 256],
    text_len: u16,
    browser_safe: bool,
    release_mods: bool,
}

static PACED_SENDER: OnceLock<SyncSender<PacedJob>> = OnceLock::new();

fn paced_sender() -> &'static SyncSender<PacedJob> {
    PACED_SENDER.get_or_init(|| {
        let (tx, rx) = sync_channel::<PacedJob>(64);
        let _ = thread::Builder::new()
            .name("cgtype-paced-sender".to_string())
            .spawn(move || {
                while let Ok(job) = rx.recv() {
                    // tách nhịp xóa và nhịp gõ unicode 2ms để notepad win11 / vs code / webview2 kịp đồng bộ tsf
                    let _ = send_replacement_with_mods(
                        job.backspaces,
                        &[],
                        job.browser_safe,
                        job.release_mods,
                    );
                    thread::sleep(Duration::from_millis(PACED_STEP_DELAY_MS));
                    let len = (job.text_len as usize).min(job.text.len());
                    let _ =
                        send_replacement_with_mods(0, &job.text[..len], false, job.release_mods);
                }
            });
        tx
    })
}

pub(crate) fn snapshot_held_modifiers(out: &mut [u16; 6]) -> usize {
    let mut count = 0usize;
    for &vk in &INTERFERING_MODIFIERS {
        let down = unsafe { (GetAsyncKeyState(vk as i32) as u16 & 0x8000) != 0 };
        if down {
            out[count] = vk;
            count += 1;
        }
    }
    count
}

// tạm nhả các phím modifier vật lý đang giữ để tránh biến vk_back thành ctrl+backspace hoặc dính shift
pub(crate) fn build_replacement_inputs_with_mods(
    backspaces: u8,
    text: &[char],
    browser_safe_mode: bool,
    held_mods: &[u16],
    out: &mut [INPUT; MAX_INPUT_EVENTS],
) -> usize {
    let mut count = 0usize;
    let needs_neutralizer = browser_safe_mode && backspaces > 0;
    let total_backspaces = if needs_neutralizer {
        (backspaces as usize) + 1
    } else {
        backspaces as usize
    };

    if total_backspaces == 0 && text.is_empty() {
        return 0;
    }

    let reserve_restore = held_mods.len();
    let max_body = MAX_INPUT_EVENTS.saturating_sub(reserve_restore);

    for &vk in held_mods {
        if count >= max_body {
            break;
        }
        out[count] = make_vk_input(vk, true);
        count += 1;
    }

    if needs_neutralizer && count + 2 <= max_body {
        out[count] = make_unicode_input(CHROME_AUTOCOMPLETE_NEUTRALIZER, false);
        out[count + 1] = make_unicode_input(CHROME_AUTOCOMPLETE_NEUTRALIZER, true);
        count += 2;
    }

    for _ in 0..total_backspaces {
        if count + 2 > max_body {
            break;
        }
        out[count] = make_vk_input(VK_BACK, false);
        out[count + 1] = make_vk_input(VK_BACK, true);
        count += 2;
    }

    let mut utf16_buf = [0u16; 2];
    for &ch in text {
        for &unit in ch.encode_utf16(&mut utf16_buf).iter() {
            if count + 2 > max_body {
                break;
            }
            out[count] = make_unicode_input(unit, false);
            out[count + 1] = make_unicode_input(unit, true);
            count += 2;
        }
    }

    for &vk in held_mods {
        if count >= MAX_INPUT_EVENTS {
            break;
        }
        out[count] = make_vk_input(vk, false);
        count += 1;
    }

    count
}

#[cfg(test)]
pub(crate) fn build_replacement_inputs(
    backspaces: u8,
    text: &[char],
    browser_safe_mode: bool,
    out: &mut [INPUT; MAX_INPUT_EVENTS],
) -> usize {
    build_replacement_inputs_with_mods(backspaces, text, browser_safe_mode, &[], out)
}

pub fn send_replacement_with_mode(
    backspaces: u8,
    text: &[char],
    browser_safe_mode: bool,
    paced: bool,
) -> u32 {
    send_replacement_with_options(backspaces, text, browser_safe_mode, paced, false, 25, true)
}

pub fn send_replacement_with_options(
    backspaces: u8,
    text: &[char],
    browser_safe_mode: bool,
    paced: bool,
    clipboard_fallback: bool,
    clipboard_restore_delay_ms: u32,
    release_held_mods: bool,
) -> u32 {
    if clipboard_fallback {
        return crate::clipboard_inject::send_clipboard_replacement(
            backspaces,
            text,
            browser_safe_mode,
            clipboard_restore_delay_ms,
        );
    }
    if paced && backspaces > 0 && !text.is_empty() {
        let mut buf = ['\0'; 256];
        let len = text.len().min(buf.len());
        buf[..len].copy_from_slice(&text[..len]);
        let job = PacedJob {
            backspaces,
            text: buf,
            text_len: len as u16,
            browser_safe: browser_safe_mode,
            release_mods: release_held_mods,
        };
        if paced_sender().try_send(job).is_ok() {
            return (backspaces as u32 + len as u32) * 2;
        }
    }
    send_replacement_with_mods(backspaces, text, browser_safe_mode, release_held_mods)
}

pub fn send_replacement(backspaces: u8, text: &[char], browser_safe_mode: bool) -> u32 {
    send_replacement_with_mods(backspaces, text, browser_safe_mode, true)
}

// gom toàn bộ backspace và chuỗi utf16 vào một lần gọi sendinput để tránh đứt gãy sự kiện
pub fn send_replacement_with_mods(
    backspaces: u8,
    text: &[char],
    browser_safe_mode: bool,
    release_held_mods: bool,
) -> u32 {
    let mut held = [0u16; 6];
    let held_len = if release_held_mods {
        snapshot_held_modifiers(&mut held)
    } else {
        0
    };

    let mut inputs: [INPUT; MAX_INPUT_EVENTS] = unsafe { zeroed() };
    let count = build_replacement_inputs_with_mods(
        backspaces,
        text,
        browser_safe_mode,
        &held[..held_len],
        &mut inputs,
    );
    if count == 0 {
        return 0;
    }

    let _guard = InjectGuard::enter();
    unsafe { SendInput(count as u32, inputs.as_ptr(), size_of::<INPUT>() as i32) }
}

pub(crate) fn make_vk_input(vk: u16, key_up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: if key_up { KEYEVENTF_KEYUP } else { 0 },
                time: 0,
                dwExtraInfo: MAGIC_EXTRA_INFO,
            },
        },
    }
}

fn make_unicode_input(scan: u16, key_up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: 0,
                wScan: scan,
                dwFlags: if key_up {
                    KEYEVENTF_UNICODE | KEYEVENTF_KEYUP
                } else {
                    KEYEVENTF_UNICODE
                },
                time: 0,
                dwExtraInfo: MAGIC_EXTRA_INFO,
            },
        },
    }
}

use core::mem::{size_of, zeroed};
use core::ptr;
use std::cell::RefCell;
use std::sync::OnceLock;
use std::sync::mpsc::{RecvTimeoutError, SyncSender, TrySendError, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{GlobalFree, HWND};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData, OpenClipboard,
    SetClipboardData,
};
use windows_sys::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{INPUT, SendInput, VK_LCONTROL};
use windows_sys::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, HWND_MESSAGE};

use crate::injector::{
    InjectGuard, make_vk_input, send_replacement_with_mods, snapshot_held_modifiers,
};

const CF_UNICODETEXT: u32 = 13;
const VK_V: u16 = 0x56;
const MAX_SNAPSHOT_FORMAT_BYTES: usize = 32 * 1024 * 1024;
const OPEN_CLIPBOARD_RETRIES: usize = 25;

#[derive(Clone, Copy)]
struct ClipboardJob {
    backspaces: u8,
    text: [char; 256],
    text_len: u16,
    browser_safe: bool,
    restore_delay_ms: u32,
}

pub(crate) struct ClipboardSnapshot {
    formats: Vec<(u32, Box<[u8]>)>,
    pub(crate) captured: bool,
}

static CLIPBOARD_SENDER: OnceLock<SyncSender<ClipboardJob>> = OnceLock::new();

fn clipboard_sender() -> &'static SyncSender<ClipboardJob> {
    CLIPBOARD_SENDER.get_or_init(|| {
        let (tx, rx) = sync_channel::<ClipboardJob>(64);
        let _ = thread::Builder::new()
            .name("cgtype-clipboard-fallback".to_string())
            .spawn(move || {
                let mut backup: Option<ClipboardSnapshot> = None;
                let mut restore_at: Option<Instant> = None;

                loop {
                    let next = match restore_at {
                        Some(deadline) => {
                            let now = Instant::now();
                            if now >= deadline {
                                Err(RecvTimeoutError::Timeout)
                            } else {
                                rx.recv_timeout(deadline - now)
                            }
                        }
                        None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
                    };

                    match next {
                        Ok(job) => {
                            // giữ nguyên bản sao clipboard gốc nếu liên tiếp sửa nhiều dấu trong cùng từ
                            if backup.is_none() {
                                backup = Some(snapshot_clipboard());
                            }
                            let len = (job.text_len as usize).min(job.text.len());
                            perform_clipboard_paste(
                                job.backspaces,
                                &job.text[..len],
                                job.browser_safe,
                            );
                            let delay = job.restore_delay_ms.max(5) as u64;
                            restore_at = Some(Instant::now() + Duration::from_millis(delay));
                        }
                        Err(RecvTimeoutError::Timeout) => {
                            if let Some(snap) = backup.take() {
                                restore_clipboard(snap);
                            }
                            restore_at = None;
                        }
                        Err(RecvTimeoutError::Disconnected) => {
                            if let Some(snap) = backup.take() {
                                restore_clipboard(snap);
                            }
                            break;
                        }
                    }
                }
            });
        tx
    })
}

pub(crate) fn send_clipboard_replacement(
    backspaces: u8,
    text: &[char],
    browser_safe_mode: bool,
    restore_delay_ms: u32,
) -> u32 {
    if text.is_empty() {
        return send_replacement_with_mods(backspaces, &[], browser_safe_mode, false);
    }
    let mut buf = ['\0'; 256];
    let len = text.len().min(buf.len());
    buf[..len].copy_from_slice(&text[..len]);
    let job = ClipboardJob {
        backspaces,
        text: buf,
        text_len: len as u16,
        browser_safe: browser_safe_mode,
        restore_delay_ms,
    };
    match clipboard_sender().try_send(job) {
        Ok(()) => (backspaces as u32) * 2 + 4,
        // rơi về sendinput trực tiếp nếu hàng đợi clipboard đầy để không bao giờ nuốt mất phím
        Err(TrySendError::Full(dropped)) | Err(TrySendError::Disconnected(dropped)) => {
            let n = (dropped.text_len as usize).min(dropped.text.len());
            send_replacement_with_mods(
                dropped.backspaces,
                &dropped.text[..n],
                dropped.browser_safe,
                true,
            )
        }
    }
}

fn perform_clipboard_paste(backspaces: u8, text: &[char], browser_safe_mode: bool) {
    if backspaces > 0 {
        let _ = send_replacement_with_mods(backspaces, &[], browser_safe_mode, true);
    }
    if !write_unicode_to_clipboard(text) {
        return;
    }

    let mut held = [0u16; 6];
    let held_len = snapshot_held_modifiers(&mut held);
    let mut inputs: [INPUT; 16] = unsafe { zeroed() };
    let count = build_ctrl_v_inputs_with_mods(&held[..held_len], &mut inputs);
    if count == 0 {
        return;
    }

    let _guard = InjectGuard::enter();
    unsafe {
        SendInput(count as u32, inputs.as_ptr(), size_of::<INPUT>() as i32);
    }
}

pub(crate) fn build_ctrl_v_inputs_with_mods(held_mods: &[u16], out: &mut [INPUT; 16]) -> usize {
    let mut count = 0usize;
    let reserve_restore = held_mods.len();
    let max_body = out.len().saturating_sub(reserve_restore);

    for &vk in held_mods {
        if count >= max_body {
            break;
        }
        out[count] = make_vk_input(vk, true);
        count += 1;
    }

    if count + 4 <= max_body {
        out[count] = make_vk_input(VK_LCONTROL, false);
        out[count + 1] = make_vk_input(VK_V, false);
        out[count + 2] = make_vk_input(VK_V, true);
        out[count + 3] = make_vk_input(VK_LCONTROL, true);
        count += 4;
    }

    for &vk in held_mods {
        if count >= out.len() {
            break;
        }
        out[count] = make_vk_input(vk, false);
        count += 1;
    }

    count
}

fn is_non_hglobal_gdi_format(fmt: u32) -> bool {
    matches!(fmt, 2 | 3 | 9 | 14 | 0x0080 | 0x0082 | 0x0083 | 0x008E)
}

struct ClipboardOwnerWindow(HWND);

impl Drop for ClipboardOwnerWindow {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { DestroyWindow(self.0) };
        }
    }
}

thread_local! {
    static CLIPBOARD_OWNER: RefCell<Option<ClipboardOwnerWindow>> = const { RefCell::new(None) };
}

fn clipboard_owner_hwnd() -> HWND {
    CLIPBOARD_OWNER.with(|cell| {
        if let Ok(mut guard) = cell.try_borrow_mut() {
            if let Some(owner) = guard.as_ref() {
                return owner.0;
            }
            // truyền hwnd message-only thật để SetClipboardData không bị lỗi sau EmptyClipboard
            const STATIC_CLASS: [u16; 7] = [
                'S' as u16, 'T' as u16, 'A' as u16, 'T' as u16, 'I' as u16, 'C' as u16, 0,
            ];
            let hwnd = unsafe {
                CreateWindowExW(
                    0,
                    STATIC_CLASS.as_ptr(),
                    ptr::null(),
                    0,
                    0,
                    0,
                    0,
                    0,
                    HWND_MESSAGE,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    ptr::null(),
                )
            };
            if !hwnd.is_null() {
                *guard = Some(ClipboardOwnerWindow(hwnd));
                return hwnd;
            }
        }
        ptr::null_mut()
    })
}

pub(crate) fn open_clipboard_with_retry() -> bool {
    let owner = clipboard_owner_hwnd();
    for attempt in 0..OPEN_CLIPBOARD_RETRIES {
        if unsafe { OpenClipboard(owner) } != 0 {
            return true;
        }
        if attempt + 1 < OPEN_CLIPBOARD_RETRIES {
            thread::sleep(Duration::from_millis(2));
        }
    }
    false
}

pub(crate) fn snapshot_clipboard() -> ClipboardSnapshot {
    let mut formats = Vec::new();
    if !open_clipboard_with_retry() {
        return ClipboardSnapshot {
            formats,
            captured: false,
        };
    }

    let mut fmt = 0u32;
    loop {
        fmt = unsafe { EnumClipboardFormats(fmt) };
        if fmt == 0 {
            break;
        }
        if is_non_hglobal_gdi_format(fmt) {
            continue;
        }
        let handle = unsafe { GetClipboardData(fmt) };
        if handle.is_null() {
            continue;
        }
        let size = unsafe { GlobalSize(handle) };
        if size == 0 || size > MAX_SNAPSHOT_FORMAT_BYTES {
            continue;
        }
        let locked = unsafe { GlobalLock(handle) } as *const u8;
        if locked.is_null() {
            continue;
        }
        let bytes = unsafe { core::slice::from_raw_parts(locked, size) }
            .to_vec()
            .into_boxed_slice();
        unsafe { GlobalUnlock(handle) };
        formats.push((fmt, bytes));
    }

    unsafe { CloseClipboard() };
    ClipboardSnapshot {
        formats,
        captured: true,
    }
}

pub(crate) fn write_unicode_to_clipboard(text: &[char]) -> bool {
    let mut stack_buf = [0u16; 512];
    let mut stack_len = 0usize;
    let mut overflow: Option<Vec<u16>> = None;
    let mut utf16_pair = [0u16; 2];

    for &ch in text {
        let units = ch.encode_utf16(&mut utf16_pair);
        if let Some(vec) = overflow.as_mut() {
            vec.extend_from_slice(units);
        } else if stack_len + units.len() < stack_buf.len() {
            stack_buf[stack_len..stack_len + units.len()].copy_from_slice(units);
            stack_len += units.len();
        } else {
            let mut vec = Vec::with_capacity(text.len() + 2);
            vec.extend_from_slice(&stack_buf[..stack_len]);
            vec.extend_from_slice(units);
            overflow = Some(vec);
        }
    }

    let wide_slice: &[u16] = if let Some(vec) = overflow.as_mut() {
        vec.push(0);
        vec.as_slice()
    } else {
        stack_buf[stack_len] = 0;
        &stack_buf[..=stack_len]
    };

    let byte_len = core::mem::size_of_val(wide_slice);
    let hmem = unsafe { GlobalAlloc(GMEM_MOVEABLE, byte_len) };
    if hmem.is_null() {
        return false;
    }

    let dst = unsafe { GlobalLock(hmem) } as *mut u16;
    if dst.is_null() {
        unsafe { GlobalFree(hmem) };
        return false;
    }
    unsafe {
        ptr::copy_nonoverlapping(wide_slice.as_ptr(), dst, wide_slice.len());
        GlobalUnlock(hmem);
    }

    if !open_clipboard_with_retry() {
        unsafe { GlobalFree(hmem) };
        return false;
    }

    unsafe { EmptyClipboard() };
    let set = unsafe { SetClipboardData(CF_UNICODETEXT, hmem) };
    if set.is_null() {
        unsafe { GlobalFree(hmem) };
    }
    unsafe { CloseClipboard() };
    !set.is_null()
}

pub(crate) fn restore_clipboard(snapshot: ClipboardSnapshot) {
    if !snapshot.captured || !open_clipboard_with_retry() {
        return;
    }

    unsafe { EmptyClipboard() };
    for (fmt, bytes) in snapshot.formats {
        if bytes.is_empty() {
            continue;
        }
        let hmem = unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes.len()) };
        if hmem.is_null() {
            continue;
        }
        let dst = unsafe { GlobalLock(hmem) } as *mut u8;
        if dst.is_null() {
            unsafe { GlobalFree(hmem) };
            continue;
        }
        unsafe {
            ptr::copy_nonoverlapping(bytes.as_ptr(), dst, bytes.len());
            GlobalUnlock(hmem);
            if SetClipboardData(fmt, hmem).is_null() {
                GlobalFree(hmem);
            }
        }
    }
    unsafe { CloseClipboard() };
}

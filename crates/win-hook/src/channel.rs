use std::sync::Arc;
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use crate::state::SharedState;

pub const WM_CGTYPE_CONTROL: u32 = WM_APP + 1;
pub const EVENT_CHANNEL_CAPACITY: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub enum HookControl {
    ResetBuffer = 1,
    Shutdown = 2,
}

impl HookControl {
    pub const fn from_wparam(raw: usize) -> Option<Self> {
        match raw {
            1 => Some(Self::ResetBuffer),
            2 => Some(Self::Shutdown),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookEvent {
    LanguageToggled { enabled: bool },
    GameModeSwitched { enabled: bool },
    ClipboardConvertRequested,
    ForegroundChanged { hwnd: usize },
    HookStopped,
}

#[derive(Clone)]
pub struct EventSender {
    tx: Option<SyncSender<HookEvent>>,
    shared: Arc<SharedState>,
    notify_hwnd: usize,
    notify_toggle_msg: u32,
    notify_clipboard_msg: u32,
}

impl EventSender {
    pub fn for_window(
        shared: Arc<SharedState>,
        hwnd: HWND,
        toggle_msg: u32,
        clipboard_msg: u32,
    ) -> Self {
        Self {
            tx: None,
            shared,
            notify_hwnd: hwnd as usize,
            notify_toggle_msg: toggle_msg,
            notify_clipboard_msg: clipboard_msg,
        }
    }

    // chỉ dùng try_send hoặc postmessagew để tuyệt đối không làm trễ callback bàn phím
    pub fn emit(&self, event: HookEvent) {
        if self.notify_hwnd != 0 {
            match event {
                HookEvent::LanguageToggled { enabled } if self.notify_toggle_msg != 0 => unsafe {
                    PostMessageW(
                        self.notify_hwnd as HWND,
                        self.notify_toggle_msg,
                        enabled as usize,
                        0,
                    );
                },
                HookEvent::GameModeSwitched { enabled } if self.notify_toggle_msg != 0 => unsafe {
                    // lparam = 1 báo daemon chỉ cập nhật icon tray, giữ nguyên enabled gốc trong config
                    PostMessageW(
                        self.notify_hwnd as HWND,
                        self.notify_toggle_msg,
                        enabled as usize,
                        1,
                    );
                },
                HookEvent::ClipboardConvertRequested if self.notify_clipboard_msg != 0 => unsafe {
                    PostMessageW(self.notify_hwnd as HWND, self.notify_clipboard_msg, 0, 0);
                },
                _ => {}
            }
        }

        if let Some(tx) = &self.tx
            && let Err(TrySendError::Full(_)) = tx.try_send(event)
        {
            self.shared.mark_ui_dirty();
        }
    }
}

pub type EventReceiver = Receiver<HookEvent>;

pub fn create_event_channel(shared: Arc<SharedState>) -> (EventSender, EventReceiver) {
    let (tx, rx) = sync_channel(EVENT_CHANNEL_CAPACITY);
    (
        EventSender {
            tx: Some(tx),
            shared,
            notify_hwnd: 0,
            notify_toggle_msg: 0,
            notify_clipboard_msg: 0,
        },
        rx,
    )
}

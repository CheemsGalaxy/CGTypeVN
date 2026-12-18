use core::mem::zeroed;
use core::ptr;
use std::cell::RefCell;
use std::sync::Arc;
use std::sync::mpsc::sync_channel;
use std::thread::{self, JoinHandle};

use vi_engine::{ViEngine, WhitelistMatcher};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemInformation::GetTickCount;
use windows_sys::Win32::System::Threading::{
    GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL,
};
use windows_sys::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, EVENT_SYSTEM_FOREGROUND, GetMessageW, HHOOK, MSG, PM_NOREMOVE, PeekMessageW,
    PostThreadMessageW, SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx, WH_KEYBOARD_LL,
    WH_MOUSE_LL, WINEVENT_OUTOFCONTEXT, WM_USER,
};

use crate::channel::{
    EventReceiver, EventSender, HookControl, HookEvent, WM_CGTYPE_CONTROL, create_event_channel,
};
use crate::game_mode::GameChatState;
use crate::keyboard::{HotkeyTracker, low_level_keyboard_proc};
use crate::mouse::low_level_mouse_proc;
use crate::state::SharedState;
use crate::window::{current_foreground_window, is_browser_autocomplete_window, win_event_proc};

pub type MacroExpander = fn(&[char], &mut [char; 256]) -> Option<usize>;
pub type ForegroundCallback = fn(usize);

pub(crate) struct HookContext {
    pub engine: ViEngine,
    pub shared: Arc<SharedState>,
    pub events: EventSender,
    pub hotkey_tracker: HotkeyTracker,
    pub hold_bypass_active: bool,
    pub macro_expander: Option<MacroExpander>,
    pub foreground_cb: Option<ForegroundCallback>,
    pub last_hwnd: HWND,
    pub is_browser_window: bool,
    pub game_chat: GameChatState,
}

impl HookContext {
    // chỉ gọi getclassnamew lại khi cửa sổ focus thực sự đổi để tránh overhead trên hot path
    pub fn refresh_foreground_if_needed(&mut self) {
        let fg = current_foreground_window();
        if fg != self.last_hwnd {
            self.last_hwnd = fg;
            self.is_browser_window = is_browser_autocomplete_window(fg);
        }
    }

    pub fn sync_game_mode_if_needed(&mut self) -> Option<bool> {
        let generation = self.shared.game_focus_generation();
        if generation == self.game_chat.seen_generation() {
            return None;
        }
        let next = self.shared.load_active_game()?;
        let next_enabled = self.game_chat.sync_focus(next, self.shared.is_enabled())?;
        self.shared.set_enabled(next_enabled);
        self.engine.reset();
        self.hotkey_tracker.reset();
        Some(next_enabled)
    }
}

// giữ viengine độc quyền trên thread-local của luồng hook để triệt tiêu hoàn toàn lock contention
thread_local! {
    static HOOK_CTX: RefCell<Option<HookContext>> = const { RefCell::new(None) };
}

pub(crate) fn with_hook_context<F, R>(f: F) -> Option<R>
where
    F: FnOnce(&mut HookContext) -> R,
{
    // dùng try_borrow_mut để không bao giờ panic nếu win32 callback lồng nhau
    HOOK_CTX.with(|cell| {
        let mut borrow = cell.try_borrow_mut().ok()?;
        borrow.as_mut().map(f)
    })
}

pub fn reset_current_thread_engine() {
    with_hook_context(|ctx| {
        ctx.engine.reset();
        ctx.hotkey_tracker.reset();
    });
}

pub fn sync_game_mode_on_current_thread() -> Option<bool> {
    with_hook_context(|ctx| ctx.sync_game_mode_if_needed()).flatten()
}

pub fn notify_manual_toggle_on_current_thread(enabled: bool) {
    with_hook_context(|ctx| {
        ctx.game_chat.on_manual_toggle(enabled);
    });
}

struct OsHookGuard {
    keyboard: HHOOK,
    mouse: HHOOK,
    win_event: HWINEVENTHOOK,
}

impl OsHookGuard {
    fn install() -> Self {
        let module = unsafe { GetModuleHandleW(ptr::null()) };
        let keyboard =
            unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(low_level_keyboard_proc), module, 0) };
        let mouse =
            unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(low_level_mouse_proc), module, 0) };
        let win_event = unsafe {
            SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                ptr::null_mut(),
                Some(win_event_proc),
                0,
                0,
                WINEVENT_OUTOFCONTEXT,
            )
        };

        Self {
            keyboard,
            mouse,
            win_event,
        }
    }
}

impl Drop for OsHookGuard {
    fn drop(&mut self) {
        if !self.keyboard.is_null() {
            unsafe { UnhookWindowsHookEx(self.keyboard) };
            self.keyboard = ptr::null_mut();
        }
        if !self.mouse.is_null() {
            unsafe { UnhookWindowsHookEx(self.mouse) };
            self.mouse = ptr::null_mut();
        }
        if !self.win_event.is_null() {
            unsafe { UnhookWinEvent(self.win_event) };
            self.win_event = ptr::null_mut();
        }
    }
}

// cho phép gắn trực tiếp hook lên luồng win32 chính để không tốn thêm luồng hệ điều hành
pub struct LocalHookGuard {
    _os_hooks: Option<OsHookGuard>,
    shared: Arc<SharedState>,
}

impl LocalHookGuard {
    #[allow(clippy::too_many_arguments)]
    pub fn install_on_current_thread(
        shared: Arc<SharedState>,
        notify_hwnd: HWND,
        notify_toggle_msg: u32,
        notify_clipboard_msg: u32,
        macro_expander: Option<MacroExpander>,
        foreground_cb: Option<ForegroundCallback>,
        whitelist: Option<WhitelistMatcher>,
        install_os_hooks: bool,
    ) -> Self {
        unsafe {
            SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL);
            shared.set_hook_thread_id(GetCurrentThreadId());
        }

        let (initial_cfg, _) = shared.load_config();
        let initial_hwnd = current_foreground_window();
        let initial_browser = is_browser_autocomplete_window(initial_hwnd);
        let events = EventSender::for_window(
            Arc::clone(&shared),
            notify_hwnd,
            notify_toggle_msg,
            notify_clipboard_msg,
        );
        let mut engine = ViEngine::new(initial_cfg);
        engine.set_whitelist(whitelist);

        HOOK_CTX.with(|cell| {
            *cell.borrow_mut() = Some(HookContext {
                engine,
                shared: Arc::clone(&shared),
                events,
                hotkey_tracker: HotkeyTracker::default(),
                hold_bypass_active: false,
                macro_expander,
                foreground_cb,
                last_hwnd: initial_hwnd,
                is_browser_window: initial_browser,
                game_chat: GameChatState::default(),
            });
        });

        let os_hooks = if install_os_hooks {
            Some(OsHookGuard::install())
        } else {
            None
        };

        Self {
            _os_hooks: os_hooks,
            shared,
        }
    }

    pub fn reinstall_os_hooks(&mut self) {
        if self._os_hooks.is_none() {
            return;
        }
        self._os_hooks = None;
        with_hook_context(|ctx| {
            ctx.engine.reset();
            ctx.hotkey_tracker.reset();
            ctx.hold_bypass_active = false;
        });
        self._os_hooks = Some(OsHookGuard::install());
    }

    // chỉ cài lại hook khi bộ đệm trống và người dùng ngừng nhập đủ lâu để không cắt ngang lúc gõ nhanh
    pub fn reinstall_if_idle(&mut self) {
        let buffer_idle = with_hook_context(|ctx| {
            ctx.engine.displayed_buffer().is_empty() && !ctx.hold_bypass_active
        })
        .unwrap_or(false);
        if buffer_idle && user_idle_for_at_least_ms(5_000) {
            self.reinstall_os_hooks();
        }
    }
}

fn user_idle_for_at_least_ms(min_idle_ms: u32) -> bool {
    let mut lii = LASTINPUTINFO {
        cbSize: core::mem::size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    unsafe {
        if GetLastInputInfo(&mut lii) == 0 {
            return false;
        }
        let now = GetTickCount();
        now.wrapping_sub(lii.dwTime) >= min_idle_ms
    }
}

impl Drop for LocalHookGuard {
    fn drop(&mut self) {
        self._os_hooks = None;
        HOOK_CTX.with(|cell| {
            if let Ok(mut borrow) = cell.try_borrow_mut() {
                *borrow = None;
            }
        });
        self.shared.set_hook_thread_id(0);
    }
}

pub struct HookHandle {
    shared: Arc<SharedState>,
    join_handle: Option<JoinHandle<()>>,
}

impl HookHandle {
    pub fn post_control(&self, control: HookControl) -> bool {
        let tid = self.shared.hook_thread_id();
        if tid == 0 {
            return false;
        }
        unsafe { PostThreadMessageW(tid, WM_CGTYPE_CONTROL, control as usize, 0) != 0 }
    }

    pub fn shutdown(&mut self) {
        let _ = self.post_control(HookControl::Shutdown);
        if let Some(handle) = self.join_handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for HookHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

pub fn spawn_hook_thread(
    shared: Arc<SharedState>,
    install_os_hooks: bool,
) -> (HookHandle, EventReceiver) {
    let (event_tx, event_rx) = create_event_channel(Arc::clone(&shared));
    let (ready_tx, ready_rx) = sync_channel::<()>(1);
    let worker_shared = Arc::clone(&shared);

    let join_handle = thread::Builder::new()
        .name("cgtype-win-hook".to_string())
        .spawn(move || run_hook_loop(worker_shared, event_tx, ready_tx, install_os_hooks))
        .expect("failed to spawn dedicated win-hook thread");

    let _ = ready_rx.recv();

    (
        HookHandle {
            shared,
            join_handle: Some(join_handle),
        },
        event_rx,
    )
}

fn run_hook_loop(
    shared: Arc<SharedState>,
    events: EventSender,
    ready_tx: std::sync::mpsc::SyncSender<()>,
    install_os_hooks: bool,
) {
    let mut msg: MSG = unsafe { zeroed() };
    unsafe {
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL);
        PeekMessageW(&mut msg, ptr::null_mut(), WM_USER, WM_USER, PM_NOREMOVE);
        shared.set_hook_thread_id(GetCurrentThreadId());
    }

    let (initial_cfg, _) = shared.load_config();
    let initial_hwnd = current_foreground_window();
    let initial_browser = is_browser_autocomplete_window(initial_hwnd);

    HOOK_CTX.with(|cell| {
        *cell.borrow_mut() = Some(HookContext {
            engine: ViEngine::new(initial_cfg),
            shared: Arc::clone(&shared),
            events: events.clone(),
            hotkey_tracker: HotkeyTracker::default(),
            hold_bypass_active: false,
            macro_expander: None,
            foreground_cb: None,
            last_hwnd: initial_hwnd,
            is_browser_window: initial_browser,
            game_chat: GameChatState::default(),
        });
    });

    let os_hooks = if install_os_hooks {
        Some(OsHookGuard::install())
    } else {
        None
    };

    let _ = ready_tx.send(());

    while unsafe { GetMessageW(&mut msg, ptr::null_mut(), 0, 0) } > 0 {
        if msg.message == WM_CGTYPE_CONTROL {
            match HookControl::from_wparam(msg.wParam) {
                Some(HookControl::ResetBuffer) => reset_current_thread_engine(),
                Some(HookControl::Shutdown) => break,
                None => {}
            }
            continue;
        }

        unsafe {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    drop(os_hooks);
    HOOK_CTX.with(|cell| {
        if let Ok(mut borrow) = cell.try_borrow_mut() {
            *borrow = None;
        }
    });
    shared.set_hook_thread_id(0);
    events.emit(HookEvent::HookStopped);
}

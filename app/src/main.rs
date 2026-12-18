#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app_switch;
mod tray;

use core::mem::zeroed;
use core::ptr;
use std::cell::RefCell;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicUsize, Ordering};
use std::sync::mpsc::{RecvTimeoutError, SyncSender, sync_channel};
use std::thread;
use std::time::Duration;

use app_config::{
    AppConfig, Charset, ClipboardAction, DAEMON_WINDOW_CLASS, SingleInstanceGuard,
    WM_APP_HOTKEY_RECORDING, WM_APP_OPEN_SETTINGS, WM_APP_RELOAD_CONFIG, WM_APP_SETTINGS_CLOSED,
    WM_APP_TOGGLE_ADMIN, Whitelist, config_mtime, convert_clipboard_preserving_rich_text,
    ensure_autostart_silent, is_auto_start_enabled, is_elevated, mark_reopen_settings,
    mark_silent_restart, notify_daemon_open_settings, relaunch_de_elevated, relaunch_elevated,
    set_auto_start, take_reopen_settings_marker, take_silent_restart_marker, trim_working_set,
    whitelist_mtime,
};
use vi_engine::InputMethod;
use win_hook::{
    ActiveGameKeys, ContextPolicy, FOCUS_FLAG_CLIPBOARD_FALLBACK, FOCUS_FLAG_OMNIBOX,
    FOCUS_FLAG_PACED_INJECTION, FOCUS_FLAG_UIA_READY, FocusRule, LocalHookGuard, SharedState,
    UiaMonitorHandle, is_ignored_shell_window, notify_manual_toggle_on_current_thread,
    reset_current_thread_engine, sync_game_mode_on_current_thread, wildcard_match_ci,
};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::NIN_SELECT;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    ChangeWindowMessageFilterEx, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    GetForegroundWindow, GetMessageW, GetWindowThreadProcessId, KillTimer, MSG, MSGFLT_ALLOW,
    PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SetTimer,
    TranslateMessage, WM_APP, WM_COMMAND, WM_DESTROY, WM_LBUTTONUP, WM_POWERBROADCAST,
    WM_RBUTTONUP, WM_TIMER, WNDCLASSW,
};

use crate::app_switch::{ProcessExeCache, SmartSwitchTracker, is_ignored_self_exe};
use crate::tray::{
    CMD_CHARSET_TCVN3, CMD_CHARSET_UNICODE, CMD_CHARSET_VNI_WIN, CMD_CLIPBOARD_CASE,
    CMD_CLIPBOARD_CONVERT, CMD_METHOD_TELEX, CMD_METHOD_VNI, CMD_OPEN_SETTINGS, CMD_QUIT,
    CMD_TOGGLE_ADMIN, CMD_TOGGLE_CLIPBOARD_FALLBACK, CMD_TOGGLE_SMART_SWITCH, CMD_TOGGLE_VI,
    TraySyncTarget, Win32Tray,
};

const SINGLE_INSTANCE_MUTEX: &str = "Local\\CGTypeVN_SingleInstance";
const SETTINGS_EXE_NAME: &str = "cgtypevn-settings.exe";

const WM_APP_TRAYICON: u32 = WM_APP + 20;
const WM_APP_LANGUAGE_TOGGLED: u32 = WM_APP + 21;
const WM_APP_CONFIG_READY: u32 = WM_APP + 22;
const WM_APP_POST_STARTUP_TRIM: u32 = WM_APP + 24;
const WM_APP_CLIPBOARD_CONVERT: u32 = WM_APP + 25;
const WM_APP_FOREGROUND_CHANGED: u32 = WM_APP + 26;
const TIMER_HOOK_WATCHDOG: usize = 1;
const HOOK_WATCHDOG_INTERVAL_MS: u32 = 300_000;
const PBT_APMRESUMESUSPEND: usize = 0x0007;
const PBT_APMRESUMEAUTOMATIC: usize = 0x0012;

const TRAY_PACK_ENABLED: u8 = 1 << 0;
const TRAY_PACK_VNI: u8 = 1 << 1;
const TRAY_PACK_VALID: u8 = 1 << 7;

static TASKBAR_CREATED_MSG: AtomicU32 = AtomicU32::new(0);
static DAEMON_HWND: AtomicUsize = AtomicUsize::new(0);

const fn pack_tray_visual(enabled: bool, method: InputMethod) -> u8 {
    let mut bits = TRAY_PACK_VALID;
    if enabled {
        bits |= TRAY_PACK_ENABLED;
    }
    if matches!(method, InputMethod::Vni) {
        bits |= TRAY_PACK_VNI;
    }
    bits
}

const fn unpack_tray_visual(bits: u8) -> Option<(bool, InputMethod)> {
    if (bits & TRAY_PACK_VALID) == 0 {
        return None;
    }
    let enabled = (bits & TRAY_PACK_ENABLED) != 0;
    let method = if (bits & TRAY_PACK_VNI) != 0 {
        InputMethod::Vni
    } else {
        InputMethod::Telex
    };
    Some((enabled, method))
}

enum WorkerTask {
    SaveConfig(AppConfig),
    ReloadConfig,
    SyncTray,
    ConvertClipboard(ClipboardAction),
    LaunchSettings { restart: bool },
    SyncAutostart { elevated: bool },
    Shutdown,
}

struct DaemonState {
    cfg: AppConfig,
    whitelist: Whitelist,
    shared: Arc<SharedState>,
    tray: Win32Tray,
    hooks: LocalHookGuard,
    uia: UiaMonitorHandle,
    worker_tx: SyncSender<WorkerTask>,
    reloaded_slot: Arc<std::sync::Mutex<Option<(AppConfig, Whitelist)>>>,
    instance_guard: Option<SingleInstanceGuard>,
    proc_cache: ProcessExeCache,
    switch_tracker: SmartSwitchTracker,
    last_fg_hwnd: Option<usize>,
    last_game_focus: Option<(usize, ActiveGameKeys)>,
    active_input_method_override: Option<InputMethod>,
    active_charset_override: Option<Charset>,
    app_modes_dirty: bool,
    last_tray_visual: Option<(bool, InputMethod)>,
    desired_tray: Arc<AtomicU8>,
    tray_alive: Arc<AtomicBool>,
}

fn build_context_policy(cfg: &AppConfig) -> ContextPolicy {
    let rules = cfg
        .exclusions
        .iter()
        .map(|r| FocusRule {
            exe: r.exe.clone(),
            title: r.title.clone(),
            control_type: r.control_type.clone(),
            allow: r.allow,
        })
        .collect::<Vec<_>>()
        .into_boxed_slice();
    ContextPolicy {
        paced_apps: cfg.paced_apps.clone(),
        clipboard_fallback_enabled: cfg.clipboard_fallback_enabled,
        clipboard_fallback_apps: cfg.clipboard_fallback_apps.clone(),
        game_profiles: cfg.game_profiles.clone(),
        rules,
    }
}

impl DaemonState {
    fn effective_input_method(&self) -> InputMethod {
        self.active_input_method_override
            .unwrap_or(self.cfg.engine.input_method)
    }

    fn sync_shared(&self) {
        let mut engine = self.cfg.engine;
        engine.input_method = self.effective_input_method();
        self.shared.store_full_config(
            engine,
            self.cfg.hotkey,
            self.cfg.macro_enabled,
            self.cfg.trigger_on_tab_only,
            self.cfg.hold_bypass_vk,
        );
        self.shared
            .set_clipboard_restore_delay_ms(self.cfg.clipboard_restore_delay_ms);
    }

    fn commit_from_daemon(&mut self) {
        self.sync_shared();
        reset_current_thread_engine();
        self.app_modes_dirty = false;
        let _ = self
            .worker_tx
            .try_send(WorkerTask::SaveConfig(self.cfg.clone()));
        self.sync_tray_async();
    }

    fn sync_tray_async(&mut self) {
        let visual = (self.cfg.engine.enabled, self.effective_input_method());
        if self.last_tray_visual == Some(visual) {
            return;
        }
        self.last_tray_visual = Some(visual);
        self.desired_tray
            .store(pack_tray_visual(visual.0, visual.1), Ordering::Release);
        let _ = self.worker_tx.try_send(WorkerTask::SyncTray);
    }

    fn refresh_foreground_now(&mut self) {
        let hwnd = unsafe { GetForegroundWindow() };
        if hwnd.is_null() {
            return;
        }
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        if pid == 0 || pid == std::process::id() || is_ignored_shell_window(hwnd) {
            return;
        }
        self.handle_foreground_hwnd(hwnd, pid);
    }

    fn handle_foreground_hwnd(&mut self, hwnd: HWND, pid: u32) {
        let hwnd_changed = self.last_fg_hwnd != Some(hwnd as usize);
        let Some((exe_path_lower, exe_name_lower)) = self.proc_cache.resolve(hwnd, pid) else {
            return;
        };
        if is_ignored_self_exe(exe_name_lower) {
            return;
        }
        if hwnd_changed {
            self.last_fg_hwnd = Some(hwnd as usize);
            self.shared.set_force_bypass(false);
        }

        // giữ cờ uia ready để hook biết bộ đệm omnibox do uia quản lý, đồng thời cập nhật tức thì cờ paced/clipboard
        let prev_flags = self.shared.focus_flags();
        let mut flags = prev_flags & FOCUS_FLAG_UIA_READY;
        if !hwnd_changed {
            flags |= prev_flags & FOCUS_FLAG_OMNIBOX;
        }
        if self
            .cfg
            .paced_apps
            .iter()
            .any(|app| wildcard_match_ci(app, exe_name_lower))
        {
            flags |= FOCUS_FLAG_PACED_INJECTION;
        }
        if self.cfg.clipboard_fallback_enabled
            && self
                .cfg
                .clipboard_fallback_apps
                .iter()
                .any(|app| wildcard_match_ci(app, exe_name_lower))
        {
            flags |= FOCUS_FLAG_CLIPBOARD_FALLBACK;
        }
        self.shared.set_focus_flags(flags);

        let next_keys = match self
            .cfg
            .game_profiles
            .iter()
            .find(|p| p.matches_process(exe_path_lower, exe_name_lower))
        {
            Some(profile) => ActiveGameKeys::from_profile(profile, 0),
            None => ActiveGameKeys::default(),
        };

        let departing_enabled = self.cfg.engine.enabled;
        let next_focus = (hwnd as usize, next_keys);
        let game_transition = if self.last_game_focus.as_ref() != Some(&next_focus) {
            self.last_game_focus = Some(next_focus);
            self.shared.update_active_game(next_keys);
            sync_game_mode_on_current_thread()
        } else {
            None
        };

        let outcome = self.switch_tracker.on_process_focus(
            &mut self.cfg,
            departing_enabled,
            exe_name_lower,
            exe_path_lower,
            next_keys.active,
            game_transition,
        );
        if outcome.modes_dirty {
            self.app_modes_dirty = true;
        }
        let override_changed = outcome.input_method_override != self.active_input_method_override
            || outcome.charset_override != self.active_charset_override;
        if override_changed {
            self.active_input_method_override = outcome.input_method_override;
            self.active_charset_override = outcome.charset_override;
            self.sync_shared();
            reset_current_thread_engine();
        }
        if let Some(next_enabled) = outcome.new_enabled {
            self.cfg.engine.enabled = next_enabled;
            self.shared.set_enabled(next_enabled);
            reset_current_thread_engine();
        }
        self.sync_tray_async();
    }
}

fn on_foreground_window_changed(hwnd_raw: usize) {
    let hwnd = hwnd_raw as HWND;
    if hwnd.is_null() {
        return;
    }
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    if pid == 0 || pid == std::process::id() || is_ignored_shell_window(hwnd) {
        return;
    }
    if with_daemon(|state| {
        state.handle_foreground_hwnd(hwnd, pid);
    })
    .is_none()
    {
        let daemon_hwnd = DAEMON_HWND.load(Ordering::Acquire);
        if daemon_hwnd != 0 {
            unsafe {
                PostMessageW(daemon_hwnd as HWND, WM_APP_FOREGROUND_CHANGED, hwnd_raw, 0);
            }
        }
    }
}

thread_local! {
    static DAEMON: RefCell<Option<DaemonState>> = const { RefCell::new(None) };
}

fn with_daemon<F, R>(f: F) -> Option<R>
where
    F: FnOnce(&mut DaemonState) -> R,
{
    // dùng try_borrow_mut để tuyệt đối không panic nếu win32 gọi lồng daemon_wnd_proc
    DAEMON.with(|cell| {
        let mut borrow = cell.try_borrow_mut().ok()?;
        borrow.as_mut().map(f)
    })
}

fn check_whitelist_on_hook(word_lower: &str) -> bool {
    with_daemon(|state| state.whitelist.contains(word_lower)).unwrap_or(false)
}

fn expand_macro_on_hook(word: &[char], out: &mut [char; 256]) -> Option<usize> {
    // tránh cấp phát heap hoàn toàn nếu không khớp từ khóa macro trong bảng gọn nhẹ
    let mut utf8_buf = [0u8; 256];
    let mut byte_len = 0usize;
    for &ch in word {
        let encoded_len = ch.len_utf8();
        if byte_len + encoded_len > utf8_buf.len() {
            return None;
        }
        ch.encode_utf8(&mut utf8_buf[byte_len..]);
        byte_len += encoded_len;
    }
    let trigger = core::str::from_utf8(&utf8_buf[..byte_len]).ok()?;

    let expanded = with_daemon(|state| state.cfg.macros.expand(trigger))??;
    let mut count = 0usize;
    for ch in expanded.chars() {
        if count >= out.len() {
            break;
        }
        out[count] = ch;
        count += 1;
    }
    Some(count)
}

fn main() {
    app_config::install_crash_hook("cgtypevn");

    let smoke_test = std::env::args().any(|arg| arg == "--smoke-test");
    let is_restart = std::env::args().any(|arg| arg == "--restart");
    let no_elevate = std::env::args().any(|arg| arg == "--no-elevate");
    let open_settings_arg = std::env::args().any(|arg| arg == "--open-settings");
    let silent = std::env::args().any(|arg| arg == "--silent");

    if smoke_test {
        let mut v = [0u8; tray::ICON_BUF_LEN];
        let mut e = [0u8; tray::ICON_BUF_LEN];
        tray::render_badge_bgra(true, &mut v);
        tray::render_badge_bgra(false, &mut e);
        assert_ne!(v, e);
        let _ = is_elevated();
        trim_working_set();
        println!("CGTypeVN daemon smoke test passed");
        return;
    }

    let marker_reopen = take_reopen_settings_marker();
    let marker_silent = take_silent_restart_marker();
    let should_retry_mutex = is_restart || marker_reopen || marker_silent;
    let should_open_settings =
        open_settings_arg || marker_reopen || (!silent && !is_restart && !marker_silent);

    let mut instance_guard = if should_retry_mutex {
        SingleInstanceGuard::acquire_with_retry(SINGLE_INSTANCE_MUTEX, 30, 50)
    } else {
        SingleInstanceGuard::acquire(SINGLE_INSTANCE_MUTEX)
    };
    if instance_guard.is_none() {
        // mở thẳng cửa sổ cài đặt của daemon đang chạy khi người dùng mở lại cgtypevn.exe
        if should_open_settings {
            let _ = notify_daemon_open_settings();
        }
        return;
    }

    let mut cfg = app_config::load_or_default();
    let elevated = is_elevated();

    // tự động nâng quyền khi khởi động nếu config bật run_as_admin và không truyền --no-elevate
    if cfg.run_as_admin && !elevated && !no_elevate {
        drop(instance_guard.take());
        let args = if should_open_settings {
            "--restart --open-settings"
        } else {
            "--restart --silent"
        };
        let relaunched = std::env::current_exe()
            .ok()
            .and_then(|exe| relaunch_elevated(&exe, args).ok())
            .is_some();
        if relaunched {
            return;
        }
        // người dùng hủy uac nên hạ cờ, chiếm lại mutex và chạy bình thường ở quyền thường
        instance_guard = SingleInstanceGuard::acquire(SINGLE_INSTANCE_MUTEX);
        if instance_guard.is_none() {
            return;
        }
        cfg.run_as_admin = false;
        app_config::save(&cfg);
    }

    cfg.run_as_admin = elevated;
    cfg.auto_start = is_auto_start_enabled();
    let sync_autostart = cfg.auto_start;
    let whitelist = Whitelist::load_or_default();

    let Some(hwnd) = create_daemon_window() else {
        return;
    };
    DAEMON_HWND.store(hwnd as usize, Ordering::Release);
    TASKBAR_CREATED_MSG.store(register_taskbar_created_msg(), Ordering::Release);

    let Some(tray) = Win32Tray::create(hwnd, WM_APP_TRAYICON, &cfg) else {
        DAEMON_HWND.store(0, Ordering::Release);
        unsafe { DestroyWindow(hwnd) };
        return;
    };

    let tray_target: TraySyncTarget = tray.handles().sync_target();
    let initial_visual = (cfg.engine.enabled, cfg.engine.input_method);
    let desired_tray = Arc::new(AtomicU8::new(pack_tray_visual(
        initial_visual.0,
        initial_visual.1,
    )));
    let tray_alive = Arc::new(AtomicBool::new(true));

    let shared = Arc::new(SharedState::new(cfg.engine, cfg.hotkey));
    shared.store_full_config(
        cfg.engine,
        cfg.hotkey,
        cfg.macro_enabled,
        cfg.trigger_on_tab_only,
        cfg.hold_bypass_vk,
    );
    shared.set_clipboard_restore_delay_ms(cfg.clipboard_restore_delay_ms);

    let hooks = LocalHookGuard::install_on_current_thread(
        Arc::clone(&shared),
        hwnd,
        WM_APP_LANGUAGE_TOGGLED,
        WM_APP_CLIPBOARD_CONVERT,
        Some(expand_macro_on_hook),
        Some(on_foreground_window_changed),
        Some(check_whitelist_on_hook),
        true,
    );
    let uia = UiaMonitorHandle::start(Arc::clone(&shared), build_context_policy(&cfg));

    let reloaded_slot = Arc::new(std::sync::Mutex::new(None));
    let (worker_tx, worker_rx) = sync_channel::<WorkerTask>(16);
    let worker_hwnd = hwnd as usize;
    let worker_reloaded = Arc::clone(&reloaded_slot);
    let worker_desired_tray = Arc::clone(&desired_tray);
    let worker_tray_alive = Arc::clone(&tray_alive);

    let worker_handle = thread::Builder::new()
        .name("cgtype-worker".to_string())
        .spawn(move || {
            let mut last_cfg_mtime = config_mtime();
            let mut last_wl_mtime = whitelist_mtime();
            loop {
                match worker_rx.recv_timeout(Duration::from_secs(1)) {
                    Ok(WorkerTask::SaveConfig(cfg)) => {
                        app_config::save(&cfg);
                        last_cfg_mtime = config_mtime();
                    }
                    Ok(WorkerTask::ReloadConfig) => {
                        reload_config_and_notify(worker_hwnd, &worker_reloaded);
                        last_cfg_mtime = config_mtime();
                        last_wl_mtime = whitelist_mtime();
                    }
                    Ok(WorkerTask::SyncTray) => {
                        if worker_tray_alive.load(Ordering::Acquire)
                            && let Some((enabled, method)) =
                                unpack_tray_visual(worker_desired_tray.load(Ordering::Acquire))
                        {
                            tray_target.sync_state(enabled, method);
                        }
                    }
                    Ok(WorkerTask::ConvertClipboard(action)) => {
                        let _ = convert_clipboard_preserving_rich_text(action);
                    }
                    Ok(WorkerTask::LaunchSettings { restart }) => {
                        if let Err(_err) = spawn_settings_ui(restart) {}
                    }
                    Ok(WorkerTask::SyncAutostart { elevated }) => {
                        ensure_autostart_silent(elevated, None);
                    }
                    Ok(WorkerTask::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
                    Err(RecvTimeoutError::Timeout) => {
                        // kiểm tra mtime mỗi ~1 giây để hot-reload config.toml và whitelist.txt
                        let cur_cfg = config_mtime();
                        let cur_wl = whitelist_mtime();
                        if (cur_cfg.is_some() && cur_cfg != last_cfg_mtime)
                            || (cur_wl.is_some() && cur_wl != last_wl_mtime)
                        {
                            last_cfg_mtime = cur_cfg;
                            last_wl_mtime = cur_wl;
                            reload_config_and_notify(worker_hwnd, &worker_reloaded);
                        }
                    }
                }
            }
        });

    let Ok(worker_handle) = worker_handle else {
        tray_alive.store(false, Ordering::Release);
        DAEMON_HWND.store(0, Ordering::Release);
        unsafe { DestroyWindow(hwnd) };
        return;
    };

    DAEMON.with(|cell| {
        *cell.borrow_mut() = Some(DaemonState {
            cfg,
            whitelist,
            shared: Arc::clone(&shared),
            tray,
            hooks,
            uia,
            worker_tx: worker_tx.clone(),
            reloaded_slot,
            instance_guard,
            proc_cache: ProcessExeCache::default(),
            switch_tracker: SmartSwitchTracker::default(),
            last_fg_hwnd: None,
            last_game_focus: None,
            active_input_method_override: None,
            active_charset_override: None,
            app_modes_dirty: false,
            last_tray_visual: Some(initial_visual),
            desired_tray,
            tray_alive,
        });
    });

    let _ = with_daemon(|state| {
        state.refresh_foreground_now();
    });

    if sync_autostart {
        // đẩy kiểm tra/nâng cấp autostart sang luồng nền để không làm trễ luồng hook lúc khởi động
        let _ = worker_tx.try_send(WorkerTask::SyncAutostart { elevated });
    }
    if should_open_settings {
        let _ = worker_tx.try_send(WorkerTask::LaunchSettings {
            restart: is_restart || marker_reopen,
        });
    }

    unsafe {
        SetTimer(hwnd, TIMER_HOOK_WATCHDOG, HOOK_WATCHDOG_INTERVAL_MS, None);
        PostMessageW(hwnd, WM_APP_POST_STARTUP_TRIM, 0, 0);
    }

    let mut msg: MSG = unsafe { zeroed() };
    let mut consecutive_errors = 0u32;
    loop {
        let ret = unsafe { GetMessageW(&mut msg, ptr::null_mut(), 0, 0) };
        if ret == 0 {
            break;
        }
        // tránh thoát âm thầm khi getmessagew trả -1 nhất thời
        if ret < 0 {
            consecutive_errors += 1;
            if consecutive_errors >= 16 {
                break;
            }
            continue;
        }
        consecutive_errors = 0;
        unsafe {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    unsafe {
        KillTimer(hwnd, TIMER_HOOK_WATCHDOG);
    }
    // lưu các app_modes đã nhớ trên ram xuống đĩa và dừng worker trước khi hủy icon tray
    let pending_save = with_daemon(|state| {
        state.tray_alive.store(false, Ordering::Release);
        if state.app_modes_dirty {
            state.app_modes_dirty = false;
            Some(state.cfg.clone())
        } else {
            None
        }
    })
    .flatten();
    if let Some(cfg_to_flush) = pending_save {
        let _ = worker_tx.send(WorkerTask::SaveConfig(cfg_to_flush));
    }
    let _ = worker_tx.send(WorkerTask::Shutdown);
    let _ = worker_handle.join();
    DAEMON_HWND.store(0, Ordering::Release);
    DAEMON.with(|cell| {
        if let Ok(mut borrow) = cell.try_borrow_mut() {
            *borrow = None;
        }
    });
    unsafe {
        DestroyWindow(hwnd);
    }
}

fn reload_config_and_notify(
    worker_hwnd: usize,
    reloaded_slot: &Arc<std::sync::Mutex<Option<(AppConfig, Whitelist)>>>,
) {
    let mut loaded = app_config::load_or_default();
    loaded.run_as_admin = is_elevated();
    loaded.auto_start = is_auto_start_enabled();
    let loaded_wl = Whitelist::load_or_default();
    if let Ok(mut guard) = reloaded_slot.lock() {
        *guard = Some((loaded, loaded_wl));
    }
    unsafe {
        PostMessageW(worker_hwnd as HWND, WM_APP_CONFIG_READY, 0, 0);
    }
}

fn handle_admin_toggle(enable_admin: bool, reopen_settings: bool) {
    let currently_elevated = is_elevated();
    if enable_admin == currently_elevated {
        if reopen_settings {
            let _ = with_daemon(|state| {
                let _ = state
                    .worker_tx
                    .try_send(WorkerTask::LaunchSettings { restart: true });
            });
        }
        return;
    }
    let Ok(exe) = std::env::current_exe() else {
        return;
    };

    // nhả single-instance mutex trước khi gọi shellexecutew để tiến trình mới tiếp quản ngay
    let Some((cfg_snapshot, auto_start)) = with_daemon(|state| {
        state.cfg.run_as_admin = enable_admin;
        state.instance_guard = None;
        (state.cfg.clone(), state.cfg.auto_start)
    }) else {
        return;
    };

    app_config::save(&cfg_snapshot);

    // xóa scheduled task khi còn quyền admin để khôi phục autostart registry cho người dùng thường
    if !enable_admin && auto_start {
        let _ = set_auto_start(true, false, Some(&exe));
    }

    let relaunched = if enable_admin {
        let args = if reopen_settings {
            "--restart --open-settings"
        } else {
            "--restart --silent"
        };
        relaunch_elevated(&exe, args)
    } else {
        if reopen_settings {
            mark_reopen_settings();
        } else {
            mark_silent_restart();
        }
        relaunch_de_elevated(&exe)
    };

    match relaunched {
        Ok(()) => {
            // ngăn worker dùng hicon sau khi tray đã bị hủy, rồi gỡ icon tray trước khi thoát
            let _ = with_daemon(|state| {
                state.tray_alive.store(false, Ordering::Release);
            });
            DAEMON_HWND.store(0, Ordering::Release);
            DAEMON.with(|cell| {
                if let Ok(mut borrow) = cell.try_borrow_mut() {
                    *borrow = None;
                }
            });
            std::process::exit(0);
        }
        Err(_) => {
            let _ = take_reopen_settings_marker();
            let _ = take_silent_restart_marker();
            // người dùng bấm cancel uac hoặc hạ quyền lỗi: chiếm lại mutex và hoàn tác config
            if !enable_admin && auto_start {
                let _ = set_auto_start(true, true, Some(&exe));
            }
            let reverted = with_daemon(|state| {
                state.instance_guard = SingleInstanceGuard::acquire(SINGLE_INSTANCE_MUTEX);
                state.cfg.run_as_admin = currently_elevated;
                if reopen_settings {
                    let _ = state
                        .worker_tx
                        .try_send(WorkerTask::LaunchSettings { restart: true });
                }
                state.cfg.clone()
            });
            if let Some(cfg) = reverted {
                app_config::save(&cfg);
            }
        }
    }
}

fn spawn_settings_ui(restart: bool) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = exe
        .parent()
        .ok_or_else(|| "không xác định được thư mục chứa file thực thi".to_string())?;
    let settings_path = dir.join(SETTINGS_EXE_NAME);
    let mut cmd = Command::new(settings_path);
    if restart {
        cmd.arg("--restart");
    }
    cmd.spawn().map(|_| ()).map_err(|e| e.to_string())
}

fn create_daemon_window() -> Option<HWND> {
    let mut class_wide = [0u16; 64];
    encode_wide_null(DAEMON_WINDOW_CLASS, &mut class_wide);

    unsafe {
        let hinstance = GetModuleHandleW(ptr::null());
        let wc = WNDCLASSW {
            lpfnWndProc: Some(daemon_wnd_proc),
            hInstance: hinstance,
            lpszClassName: class_wide.as_ptr(),
            ..zeroed()
        };
        RegisterClassW(&wc);

        let hwnd = CreateWindowExW(
            0,
            class_wide.as_ptr(),
            ptr::null(),
            0,
            0,
            0,
            0,
            0,
            ptr::null_mut(),
            ptr::null_mut(),
            hinstance,
            ptr::null(),
        );
        if hwnd.is_null() {
            return None;
        }
        // mở lọc uipi để tiến trình settings-ui dù lệch mức quyền vẫn gửi được ipc sang daemon
        for msg in [
            WM_APP_RELOAD_CONFIG,
            WM_APP_SETTINGS_CLOSED,
            WM_APP_TOGGLE_ADMIN,
            WM_APP_HOTKEY_RECORDING,
            WM_APP_OPEN_SETTINGS,
        ] {
            ChangeWindowMessageFilterEx(hwnd, msg, MSGFLT_ALLOW, ptr::null_mut());
        }
        Some(hwnd)
    }
}

fn register_taskbar_created_msg() -> u32 {
    let mut wide = [0u16; 32];
    encode_wide_null("TaskbarCreated", &mut wide);
    unsafe { RegisterWindowMessageW(wide.as_ptr()) }
}

fn encode_wide_null<const N: usize>(text: &str, out: &mut [u16; N]) {
    let mut i = 0;
    for unit in text.encode_utf16() {
        if i + 1 >= N {
            break;
        }
        out[i] = unit;
        i += 1;
    }
    out[i] = 0;
}

unsafe extern "system" fn daemon_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_APP_TRAYICON => {
            let mouse_msg = (lparam as u32) & 0xFFFF;
            match mouse_msg {
                WM_LBUTTONUP | NIN_SELECT => {
                    if let Some(enabled) = with_daemon(|state| {
                        state.cfg.engine.enabled = !state.cfg.engine.enabled;
                        let enabled = state.cfg.engine.enabled;
                        state
                            .switch_tracker
                            .record_manual_toggle(&mut state.cfg, enabled);
                        state.commit_from_daemon();
                        enabled
                    }) {
                        notify_manual_toggle_on_current_thread(enabled);
                    }
                }
                WM_RBUTTONUP => {
                    if let Some((handles, cfg)) =
                        with_daemon(|state| (state.tray.handles(), state.cfg.clone()))
                    {
                        handles.show_context_menu(&cfg);
                    }
                }
                _ => {}
            }
            return 0;
        }
        WM_COMMAND => {
            let cmd = wparam & 0xFFFF;
            match cmd {
                CMD_TOGGLE_VI => {
                    if let Some(enabled) = with_daemon(|state| {
                        state.cfg.engine.enabled = !state.cfg.engine.enabled;
                        let enabled = state.cfg.engine.enabled;
                        state
                            .switch_tracker
                            .record_manual_toggle(&mut state.cfg, enabled);
                        state.commit_from_daemon();
                        enabled
                    }) {
                        notify_manual_toggle_on_current_thread(enabled);
                    }
                }
                CMD_TOGGLE_SMART_SWITCH => {
                    let _ = with_daemon(|state| {
                        state.cfg.smart_switch = !state.cfg.smart_switch;
                        if state.cfg.smart_switch {
                            let enabled = state.cfg.engine.enabled;
                            state
                                .switch_tracker
                                .record_manual_toggle(&mut state.cfg, enabled);
                        }
                        state.commit_from_daemon();
                    });
                }
                CMD_METHOD_TELEX => {
                    let _ = with_daemon(|state| {
                        state.cfg.engine.input_method = InputMethod::Telex;
                        state.commit_from_daemon();
                    });
                }
                CMD_METHOD_VNI => {
                    let _ = with_daemon(|state| {
                        state.cfg.engine.input_method = InputMethod::Vni;
                        state.commit_from_daemon();
                    });
                }
                CMD_CHARSET_UNICODE => {
                    let _ = with_daemon(|state| {
                        state.cfg.charset = Charset::Unicode;
                        state.commit_from_daemon();
                    });
                }
                CMD_CHARSET_TCVN3 => {
                    let _ = with_daemon(|state| {
                        state.cfg.charset = Charset::Tcvn3;
                        state.commit_from_daemon();
                    });
                }
                CMD_CHARSET_VNI_WIN => {
                    let _ = with_daemon(|state| {
                        state.cfg.charset = Charset::VniWindows;
                        state.commit_from_daemon();
                    });
                }
                CMD_CLIPBOARD_CONVERT => {
                    let _ = with_daemon(|state| {
                        let _ = state.worker_tx.try_send(WorkerTask::ConvertClipboard(
                            ClipboardAction::LegacyToUnicode,
                        ));
                    });
                }
                CMD_CLIPBOARD_CASE => {
                    let _ = with_daemon(|state| {
                        let _ = state
                            .worker_tx
                            .try_send(WorkerTask::ConvertClipboard(ClipboardAction::ToggleCase));
                    });
                }
                CMD_TOGGLE_CLIPBOARD_FALLBACK => {
                    let _ = with_daemon(|state| {
                        state.cfg.clipboard_fallback_enabled =
                            !state.cfg.clipboard_fallback_enabled;
                        state.uia.update_policy(build_context_policy(&state.cfg));
                        state.refresh_foreground_now();
                        state.commit_from_daemon();
                    });
                }
                CMD_TOGGLE_ADMIN => {
                    handle_admin_toggle(!is_elevated(), false);
                }
                CMD_OPEN_SETTINGS => {
                    let _ = with_daemon(|state| {
                        let _ = state
                            .worker_tx
                            .try_send(WorkerTask::LaunchSettings { restart: false });
                    });
                }
                CMD_QUIT => unsafe {
                    PostQuitMessage(0);
                },
                _ => {}
            }
            return 0;
        }
        WM_APP_LANGUAGE_TOGGLED => {
            let enabled = wparam != 0;
            let transient = lparam != 0;
            let _ = with_daemon(|state| {
                state.cfg.engine.enabled = enabled;
                if !transient {
                    state
                        .switch_tracker
                        .record_manual_toggle(&mut state.cfg, enabled);
                    state.app_modes_dirty = false;
                    let _ = state
                        .worker_tx
                        .try_send(WorkerTask::SaveConfig(state.cfg.clone()));
                }
                state.sync_tray_async();
            });
            return 0;
        }
        WM_APP_FOREGROUND_CHANGED => {
            let fg_hwnd = if wparam != 0 {
                wparam as HWND
            } else {
                unsafe { GetForegroundWindow() }
            };
            if !fg_hwnd.is_null() {
                let mut pid = 0u32;
                unsafe { GetWindowThreadProcessId(fg_hwnd, &mut pid) };
                if pid != 0 && pid != std::process::id() && !is_ignored_shell_window(fg_hwnd) {
                    let _ = with_daemon(|state| {
                        state.handle_foreground_hwnd(fg_hwnd, pid);
                    });
                }
            }
            return 0;
        }
        WM_APP_RELOAD_CONFIG => {
            let _ = with_daemon(|state| {
                let _ = state.worker_tx.try_send(WorkerTask::ReloadConfig);
            });
            return 0;
        }
        WM_APP_CLIPBOARD_CONVERT => {
            let _ = with_daemon(|state| {
                let _ = state.worker_tx.try_send(WorkerTask::ConvertClipboard(
                    ClipboardAction::LegacyToUnicode,
                ));
            });
            return 0;
        }
        WM_APP_CONFIG_READY => {
            let _ = with_daemon(|state| {
                let reloaded = state
                    .reloaded_slot
                    .lock()
                    .ok()
                    .and_then(|mut guard| guard.take());
                if let Some((new_cfg, new_wl)) = reloaded {
                    let prev_enabled = state.cfg.engine.enabled;
                    let in_game = state.switch_tracker.in_game_mode();

                    state.cfg = new_cfg;
                    let new_enabled = state.cfg.engine.enabled;
                    if in_game {
                        state.cfg.engine.enabled = prev_enabled;
                    } else if new_enabled != prev_enabled
                        && state
                            .switch_tracker
                            .record_manual_toggle(&mut state.cfg, new_enabled)
                    {
                        state.app_modes_dirty = true;
                    }

                    if !state.cfg.smart_switch {
                        state.active_input_method_override = None;
                        state.active_charset_override = None;
                    }

                    state.whitelist = new_wl;
                    state.sync_shared();
                    state.uia.update_policy(build_context_policy(&state.cfg));
                    state.refresh_foreground_now();
                    reset_current_thread_engine();
                    state.sync_tray_async();
                }
            });
            return 0;
        }
        WM_APP_TOGGLE_ADMIN => {
            handle_admin_toggle(wparam != 0, lparam != 0);
            return 0;
        }
        WM_APP_HOTKEY_RECORDING => {
            let _ = with_daemon(|state| {
                state.shared.set_hotkey_paused(wparam != 0);
            });
            return 0;
        }
        WM_APP_OPEN_SETTINGS => {
            let _ = with_daemon(|state| {
                let _ = state
                    .worker_tx
                    .try_send(WorkerTask::LaunchSettings { restart: false });
            });
            return 0;
        }
        WM_APP_SETTINGS_CLOSED => {
            let _ = with_daemon(|state| {
                state.shared.set_hotkey_paused(false);
            });
            trim_working_set();
            return 0;
        }
        WM_APP_POST_STARTUP_TRIM => {
            trim_working_set();
            return 0;
        }
        WM_TIMER => {
            if wparam == TIMER_HOOK_WATCHDOG {
                let _ = with_daemon(|state| {
                    state.hooks.reinstall_if_idle();
                });
            }
            return 0;
        }
        WM_POWERBROADCAST => {
            if matches!(wparam, PBT_APMRESUMESUSPEND | PBT_APMRESUMEAUTOMATIC) {
                let _ = with_daemon(|state| {
                    state.shared.set_force_bypass(false);
                    state.hooks.reinstall_os_hooks();
                    state.refresh_foreground_now();
                    state.uia.refresh_focus();
                });
            }
            return 0;
        }
        WM_DESTROY => unsafe {
            PostQuitMessage(0);
            return 0;
        },
        _ => {
            let taskbar_msg = TASKBAR_CREATED_MSG.load(Ordering::Acquire);
            if taskbar_msg != 0 && msg == taskbar_msg {
                if let Some((handles, cfg)) = with_daemon(|state| {
                    state.last_tray_visual = None;
                    (state.tray.handles(), state.cfg.clone())
                }) {
                    handles.add_to_shell(&cfg);
                }
                return 0;
            }
        }
    }

    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_badge_icons_render_non_empty_32x32_bgra() {
        let mut vi = [0u8; tray::ICON_BUF_LEN];
        let mut en = [0u8; tray::ICON_BUF_LEN];
        tray::render_badge_bgra(true, &mut vi);
        tray::render_badge_bgra(false, &mut en);
        assert_ne!(vi, en);
    }
}

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use core::ptr;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use app_config::{
    AppConfig, Charset, SingleInstanceGuard, format_hotkey_display, is_auto_start_enabled,
    is_elevated, load_or_default, notify_daemon_hotkey_recording, notify_daemon_reload,
    notify_daemon_settings_closed, notify_daemon_toggle_admin, relaunch_de_elevated,
    relaunch_elevated, save, set_auto_start,
};
use slint::{ComponentHandle, Timer, TimerMode};
use vi_engine::{InputMethod, ToneRule};
use win_hook::ToggleHotkey;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_CONTROL, VK_ESCAPE, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetForegroundWindow, GetWindowThreadProcessId, SW_RESTORE, SetForegroundWindow,
    ShowWindow,
};

slint::include_modules!();

const SETTINGS_MUTEX: &str = "Local\\CGTypeVN_Settings_SingleInstance";
const WINDOW_TITLE: &str = "CGTypeVN — Cài đặt";
const DAEMON_EXE_NAME: &str = "cgtypevn.exe";

fn apply_config(cfg: &AppConfig, win: &SettingsWindow) {
    win.set_vi_enabled(cfg.engine.enabled);
    win.set_input_method_index(match cfg.engine.input_method {
        InputMethod::Telex => 0,
        InputMethod::Vni => 1,
    });
    win.set_charset_index(cfg.charset.to_index());
    if !win.get_hotkey_recording() {
        win.set_hotkey_label(format_hotkey_display(cfg.hotkey).into());
    }
    win.set_modern_tone_rule(matches!(cfg.engine.tone_rule, ToneRule::Modern));
    win.set_free_tone(cfg.engine.free_tone_marking);
    win.set_spell_check(cfg.engine.spell_check);
    win.set_restore_on_esc(cfg.engine.restore_on_esc);
    win.set_macro_enabled(cfg.macro_enabled);
    win.set_auto_start(cfg.auto_start);
    win.set_run_as_admin(is_elevated());
}

fn pull_config(cfg: &mut AppConfig, win: &SettingsWindow) {
    cfg.engine.enabled = win.get_vi_enabled();
    cfg.engine.input_method = if win.get_input_method_index() == 1 {
        InputMethod::Vni
    } else {
        InputMethod::Telex
    };
    cfg.charset = Charset::from_index(win.get_charset_index());
    cfg.engine.tone_rule = if win.get_modern_tone_rule() {
        ToneRule::Modern
    } else {
        ToneRule::Traditional
    };
    cfg.engine.free_tone_marking = win.get_free_tone();
    cfg.engine.spell_check = win.get_spell_check();
    cfg.engine.restore_on_esc = win.get_restore_on_esc();
    cfg.macro_enabled = win.get_macro_enabled();
}

fn daemon_exe_path() -> Option<PathBuf> {
    let cur = std::env::current_exe().ok()?;
    Some(cur.parent()?.join(DAEMON_EXE_NAME))
}

fn focus_existing_settings_window() {
    let title: Vec<u16> = WINDOW_TITLE
        .encode_utf16()
        .chain(core::iter::once(0))
        .collect();
    unsafe {
        let hwnd = FindWindowW(ptr::null(), title.as_ptr());
        if !hwnd.is_null() {
            ShowWindow(hwnd, SW_RESTORE);
            SetForegroundWindow(hwnd);
        }
    }
}

fn main() {
    if std::env::args().any(|arg| arg == "--smoke-test") {
        let _type_name = core::any::type_name::<SettingsWindow>();
        println!("CGTypeVN settings-ui smoke test passed");
        return;
    }

    let is_restart = std::env::args().any(|arg| arg == "--restart");
    let guard = if is_restart {
        SingleInstanceGuard::acquire_with_retry(SETTINGS_MUTEX, 30, 50)
    } else {
        SingleInstanceGuard::acquire(SETTINGS_MUTEX)
    };
    let Some(guard) = guard else {
        focus_existing_settings_window();
        return;
    };
    let settings_guard = Rc::new(RefCell::new(Some(guard)));

    let mut initial_cfg = load_or_default();
    initial_cfg.auto_start = is_auto_start_enabled();
    initial_cfg.run_as_admin = is_elevated();
    let cfg = Rc::new(RefCell::new(initial_cfg));

    let win = SettingsWindow::new().expect("không khởi tạo được cửa sổ cài đặt slint");
    apply_config(&cfg.borrow(), &win);

    {
        let win_weak = win.as_weak();
        let cfg_ref = Rc::clone(&cfg);
        win.on_config_changed(move || {
            if let Some(w) = win_weak.upgrade() {
                let mut state = cfg_ref.borrow_mut();
                pull_config(&mut state, &w);
                save(&state);
                let _ = notify_daemon_reload();
            }
        });
    }

    {
        let win_weak = win.as_weak();
        let cfg_ref = Rc::clone(&cfg);
        win.on_auto_start_toggled(move |enabled| {
            if let Some(w) = win_weak.upgrade() {
                let mut state = cfg_ref.borrow_mut();
                let target = daemon_exe_path();
                if set_auto_start(enabled, is_elevated(), target.as_deref()).is_ok() {
                    state.auto_start = enabled;
                    save(&state);
                    let _ = notify_daemon_reload();
                } else {
                    state.auto_start = is_auto_start_enabled();
                }
                apply_config(&state, &w);
            }
        });
    }

    {
        let win_weak = win.as_weak();
        let cfg_ref = Rc::clone(&cfg);
        let guard_ref = Rc::clone(&settings_guard);
        win.on_run_as_admin_toggled(move |enabled| {
            if let Some(w) = win_weak.upgrade() {
                let current_elevated = is_elevated();
                let mut state = cfg_ref.borrow_mut();
                state.run_as_admin = enabled;
                save(&state);

                // nhả mutex trước khi yêu cầu khởi động lại để cửa sổ cài đặt mới mở ngay không bị đụng
                *guard_ref.borrow_mut() = None;

                if notify_daemon_toggle_admin(enabled, true) {
                    std::process::exit(0);
                }

                // daemon không chạy: tự đóng và khởi chạy lại chính cửa sổ cài đặt dưới token mới
                let relaunched = if enabled != current_elevated {
                    std::env::current_exe().ok().and_then(|exe| {
                        let res = if enabled {
                            relaunch_elevated(&exe, "--restart")
                        } else {
                            relaunch_de_elevated(&exe)
                        };
                        res.ok()
                    })
                } else {
                    None
                };

                if relaunched.is_some() {
                    std::process::exit(0);
                }

                *guard_ref.borrow_mut() = SingleInstanceGuard::acquire(SETTINGS_MUTEX);
                state.run_as_admin = current_elevated;
                save(&state);
                apply_config(&state, &w);
            }
        });
    }

    struct HotkeyCaptureState {
        active: bool,
        peak_mods: u8,
        prev_down: [bool; 256],
    }

    let capture_state = Rc::new(RefCell::new(HotkeyCaptureState {
        active: false,
        peak_mods: 0,
        prev_down: [false; 256],
    }));
    let capture_timer = Rc::new(Timer::default());

    let stop_recording = {
        let win_weak = win.as_weak();
        let cfg_ref = Rc::clone(&cfg);
        let cap_ref = Rc::clone(&capture_state);
        let timer_ref = Rc::clone(&capture_timer);
        move || {
            timer_ref.stop();
            {
                let mut cap = cap_ref.borrow_mut();
                cap.active = false;
                cap.peak_mods = 0;
            }
            let _ = notify_daemon_hotkey_recording(false);
            if let Some(w) = win_weak.upgrade() {
                w.set_hotkey_recording(false);
                w.set_hotkey_label(format_hotkey_display(cfg_ref.borrow().hotkey).into());
            }
        }
    };

    {
        let win_weak = win.as_weak();
        let cfg_ref = Rc::clone(&cfg);
        let cap_ref = Rc::clone(&capture_state);
        let timer_ref = Rc::clone(&capture_timer);
        let stop_fn = stop_recording.clone();
        win.on_toggle_hotkey_recording(move || {
            let currently_active = cap_ref.borrow().active;
            if currently_active {
                stop_fn();
                return;
            }

            let _ = notify_daemon_hotkey_recording(true);
            {
                let mut cap = cap_ref.borrow_mut();
                cap.active = true;
                cap.peak_mods = 0;
                for vk in 0x08..=0xFEusize {
                    cap.prev_down[vk] = is_vk_down(vk as u16);
                }
            }
            if let Some(w) = win_weak.upgrade() {
                w.set_hotkey_recording(true);
                w.set_hotkey_label("Nhấn tổ hợp phím... (Esc để hủy)".into());
            }

            let win_tick = win_weak.clone();
            let cfg_tick = Rc::clone(&cfg_ref);
            let cap_tick = Rc::clone(&cap_ref);
            let stop_tick = stop_fn.clone();
            timer_ref.start(TimerMode::Repeated, Duration::from_millis(20), move || {
                if !cap_tick.borrow().active || !is_foreground_our_process() {
                    stop_tick();
                    return;
                }

                let mods = read_async_modifiers();
                let mut newly_pressed_vk = 0u16;
                {
                    let mut cap = cap_tick.borrow_mut();
                    for vk in 0x08..=0xFEu16 {
                        let down = is_vk_down(vk);
                        let was_down = cap.prev_down[vk as usize];
                        cap.prev_down[vk as usize] = down;
                        if down && !was_down && !is_modifier_vk(vk) && newly_pressed_vk == 0 {
                            newly_pressed_vk = vk;
                        }
                    }
                }

                if newly_pressed_vk != 0 {
                    if newly_pressed_vk == VK_ESCAPE && mods == 0 {
                        stop_tick();
                        return;
                    }
                    let new_hotkey = ToggleHotkey {
                        modifiers: mods,
                        virtual_key: newly_pressed_vk,
                    };
                    {
                        let mut state = cfg_tick.borrow_mut();
                        state.hotkey = new_hotkey;
                        save(&state);
                    }
                    let _ = notify_daemon_reload();
                    stop_tick();
                    return;
                }

                let mut should_commit_mods = None;
                {
                    let mut cap = cap_tick.borrow_mut();
                    if mods != 0 {
                        cap.peak_mods |= mods;
                        let preview = format_hotkey_display(ToggleHotkey {
                            modifiers: cap.peak_mods,
                            virtual_key: 0,
                        });
                        if let Some(w) = win_tick.upgrade() {
                            w.set_hotkey_label(format!("Đang giữ: {preview}...").into());
                        }
                    } else if cap.peak_mods != 0 {
                        should_commit_mods = Some(cap.peak_mods);
                    }
                }

                if let Some(peak) = should_commit_mods {
                    if peak.count_ones() >= 2 {
                        let mut state = cfg_tick.borrow_mut();
                        state.hotkey = ToggleHotkey {
                            modifiers: peak,
                            virtual_key: 0,
                        };
                        save(&state);
                        let _ = notify_daemon_reload();
                    }
                    stop_tick();
                }
            });
        });
    }

    {
        let win_weak = win.as_weak();
        let cfg_ref = Rc::clone(&cfg);
        let stop_fn = stop_recording.clone();
        win.on_reset_hotkey(move || {
            stop_fn();
            if let Some(w) = win_weak.upgrade() {
                let mut state = cfg_ref.borrow_mut();
                state.hotkey = ToggleHotkey::ctrl_shift();
                save(&state);
                let _ = notify_daemon_reload();
                apply_config(&state, &w);
            }
        });
    }

    {
        let win_weak = win.as_weak();
        let cfg_ref = Rc::clone(&cfg);
        let stop_fn = stop_recording;
        win.on_clear_hotkey(move || {
            stop_fn();
            if let Some(w) = win_weak.upgrade() {
                let mut state = cfg_ref.borrow_mut();
                state.hotkey = ToggleHotkey {
                    modifiers: 0,
                    virtual_key: 0,
                };
                save(&state);
                let _ = notify_daemon_reload();
                apply_config(&state, &w);
            }
        });
    }

    win.on_close_requested(|| {
        let _ = slint::quit_event_loop();
    });

    // thoát hẳn tiến trình ui khi đóng để trả 100% bộ nhớ slint về hệ điều hành
    let _ = win.run();
    let _ = notify_daemon_hotkey_recording(false);
    let _ = notify_daemon_settings_closed();
}

fn is_foreground_our_process() -> bool {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        pid == std::process::id()
    }
}

fn is_vk_down(vk: u16) -> bool {
    unsafe { (GetAsyncKeyState(vk as i32) as u16 & 0x8000) != 0 }
}

fn is_modifier_vk(vk: u16) -> bool {
    matches!(vk, 0x10..=0x12 | 0x5B..=0x5C | 0xA0..=0xA5 | 0xE7)
}

fn read_async_modifiers() -> u8 {
    let mut mods = 0u8;
    if is_vk_down(VK_CONTROL) {
        mods |= ToggleHotkey::MOD_CTRL;
    }
    if is_vk_down(VK_MENU) {
        mods |= ToggleHotkey::MOD_ALT;
    }
    if is_vk_down(VK_SHIFT) {
        mods |= ToggleHotkey::MOD_SHIFT;
    }
    if is_vk_down(VK_LWIN) || is_vk_down(VK_RWIN) {
        mods |= ToggleHotkey::MOD_WIN;
    }
    mods
}

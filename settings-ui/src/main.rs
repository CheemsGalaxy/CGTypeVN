#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use core::mem::{size_of, zeroed};
use core::ptr;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use app_config::{
    AppConfig, Charset, GameProfile, SingleInstanceGuard, format_hotkey_display,
    is_auto_start_enabled, is_elevated, load_or_default, notify_daemon_hotkey_recording,
    notify_daemon_reload, notify_daemon_settings_closed, notify_daemon_toggle_admin,
    relaunch_de_elevated, relaunch_elevated, save, set_auto_start,
};
use slint::{ComponentHandle, ModelRc, SharedString, Timer, TimerMode, VecModel};
use vi_engine::{InputMethod, ToneRule};
use win_hook::{MAX_GAME_KEYS, ToggleHotkey};
use windows_sys::Win32::Foundation::{CloseHandle, HWND};
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows_sys::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_CONTROL, VK_ESCAPE, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId, SW_RESTORE,
    SetForegroundWindow, ShowWindow,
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
    win.set_clipboard_fallback_enabled(cfg.clipboard_fallback_enabled);
    let fallback_text = cfg
        .clipboard_fallback_apps
        .iter()
        .map(|s| s.as_ref())
        .collect::<Vec<_>>()
        .join(", ");
    win.set_clipboard_fallback_apps_text(fallback_text.into());
}

fn sync_game_profiles_ui(cfg: &AppConfig, win: &SettingsWindow, preferred_idx: Option<usize>) {
    let items: Vec<GameProfileItem> = cfg
        .game_profiles
        .iter()
        .map(|p| GameProfileItem {
            name: SharedString::from(p.name.as_ref()),
            executable: SharedString::from(p.executable.as_ref()),
            enabled: p.enabled,
        })
        .collect();
    let count = items.len();
    win.set_game_profiles(ModelRc::from(Rc::new(VecModel::from(items))));

    let sel = if count == 0 {
        None
    } else {
        Some(preferred_idx.unwrap_or(0).min(count - 1))
    };

    if let Some(idx) = sel {
        let p = &cfg.game_profiles[idx];
        win.set_selected_game_index(idx as i32);
        win.set_selected_game_enabled(p.enabled);
        win.set_selected_game_name(SharedString::from(p.name.as_ref()));
        win.set_selected_game_exe(SharedString::from(p.executable.as_ref()));
        let act: Vec<SharedString> = p
            .activate_keys
            .iter()
            .map(|&hk| SharedString::from(format_hotkey_display(hk)))
            .collect();
        let deact: Vec<SharedString> = p
            .deactivate_keys
            .iter()
            .map(|&hk| SharedString::from(format_hotkey_display(hk)))
            .collect();
        win.set_selected_activate_keys(ModelRc::from(Rc::new(VecModel::from(act))));
        win.set_selected_deactivate_keys(ModelRc::from(Rc::new(VecModel::from(deact))));
    } else {
        win.set_selected_game_index(-1);
        win.set_selected_game_enabled(false);
        win.set_selected_game_name(SharedString::new());
        win.set_selected_game_exe(SharedString::new());
        win.set_selected_activate_keys(ModelRc::from(Rc::new(VecModel::from(
            Vec::<SharedString>::new(),
        ))));
        win.set_selected_deactivate_keys(ModelRc::from(Rc::new(VecModel::from(
            Vec::<SharedString>::new(),
        ))));
    }
}

fn find_our_settings_hwnd() -> HWND {
    let title: Vec<u16> = WINDOW_TITLE
        .encode_utf16()
        .chain(core::iter::once(0))
        .collect();
    unsafe { FindWindowW(ptr::null(), title.as_ptr()) }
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
    app_config::install_crash_hook("cgtypevn-settings");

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
    sync_game_profiles_ui(&cfg.borrow(), &win, Some(0));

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

    {
        let cfg_ref = Rc::clone(&cfg);
        win.on_clipboard_fallback_changed(move |enabled, apps_text| {
            let mut state = cfg_ref.borrow_mut();
            state.clipboard_fallback_enabled = enabled;
            state.clipboard_fallback_apps = apps_text
                .split([',', ';', '\n'])
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(Box::<str>::from)
                .collect::<Vec<_>>()
                .into_boxed_slice();
            save(&state);
            let _ = notify_daemon_reload();
        });
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum HotkeyCaptureTarget {
        None,
        GlobalHotkey,
        GameActivateKey(usize),
        GameDeactivateKey(usize),
    }

    struct HotkeyCaptureState {
        target: HotkeyCaptureTarget,
        peak_mods: u8,
        prev_down: [bool; 256],
    }

    let capture_state = Rc::new(RefCell::new(HotkeyCaptureState {
        target: HotkeyCaptureTarget::None,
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
                cap.target = HotkeyCaptureTarget::None;
                cap.peak_mods = 0;
            }
            let _ = notify_daemon_hotkey_recording(false);
            if let Some(w) = win_weak.upgrade() {
                w.set_hotkey_recording(false);
                w.set_hotkey_label(format_hotkey_display(cfg_ref.borrow().hotkey).into());
                w.set_game_key_recording_mode(0);
                w.set_game_key_recording_hint("+ Gán phím".into());
            }
        }
    };

    let begin_recording = {
        let win_weak = win.as_weak();
        let cfg_ref = Rc::clone(&cfg);
        let cap_ref = Rc::clone(&capture_state);
        let timer_ref = Rc::clone(&capture_timer);
        let stop_fn = stop_recording.clone();
        move |target: HotkeyCaptureTarget| {
            let current_target = cap_ref.borrow().target;
            if current_target == target {
                stop_fn();
                return;
            }
            stop_fn();

            let _ = notify_daemon_hotkey_recording(true);
            {
                let mut cap = cap_ref.borrow_mut();
                cap.target = target;
                cap.peak_mods = 0;
                for vk in 0x08..=0xFEusize {
                    cap.prev_down[vk] = is_vk_down(vk as u16);
                }
            }
            if let Some(w) = win_weak.upgrade() {
                match target {
                    HotkeyCaptureTarget::GlobalHotkey => {
                        w.set_hotkey_recording(true);
                        w.set_hotkey_label("Nhấn tổ hợp phím... (Esc để hủy)".into());
                    }
                    HotkeyCaptureTarget::GameActivateKey(_) => {
                        w.set_game_key_recording_mode(1);
                        w.set_game_key_recording_hint("Nhấn phím...".into());
                    }
                    HotkeyCaptureTarget::GameDeactivateKey(_) => {
                        w.set_game_key_recording_mode(2);
                        w.set_game_key_recording_hint("Nhấn phím...".into());
                    }
                    HotkeyCaptureTarget::None => {}
                }
            }

            let win_tick = win_weak.clone();
            let cfg_tick = Rc::clone(&cfg_ref);
            let cap_tick = Rc::clone(&cap_ref);
            let stop_tick = stop_fn.clone();
            timer_ref.start(TimerMode::Repeated, Duration::from_millis(20), move || {
                let target_now = cap_tick.borrow().target;
                if target_now == HotkeyCaptureTarget::None || !is_foreground_our_process() {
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
                    let allow_esc = matches!(target_now, HotkeyCaptureTarget::GameDeactivateKey(_));
                    if newly_pressed_vk == VK_ESCAPE && mods == 0 && !allow_esc {
                        stop_tick();
                        return;
                    }
                    let new_hotkey = ToggleHotkey {
                        modifiers: mods,
                        virtual_key: newly_pressed_vk,
                    };
                    match target_now {
                        HotkeyCaptureTarget::GlobalHotkey => {
                            let mut state = cfg_tick.borrow_mut();
                            state.hotkey = new_hotkey;
                            save(&state);
                            let _ = notify_daemon_reload();
                        }
                        HotkeyCaptureTarget::GameActivateKey(idx) => {
                            let mut state = cfg_tick.borrow_mut();
                            let mut profiles = state.game_profiles.to_vec();
                            if let Some(p) = profiles.get_mut(idx) {
                                add_unique_game_key(&mut p.activate_keys, new_hotkey);
                                state.game_profiles = profiles.into_boxed_slice();
                                save(&state);
                                let _ = notify_daemon_reload();
                            }
                            if let Some(w) = win_tick.upgrade() {
                                sync_game_profiles_ui(&state, &w, Some(idx));
                            }
                        }
                        HotkeyCaptureTarget::GameDeactivateKey(idx) => {
                            let mut state = cfg_tick.borrow_mut();
                            let mut profiles = state.game_profiles.to_vec();
                            if let Some(p) = profiles.get_mut(idx) {
                                add_unique_game_key(&mut p.deactivate_keys, new_hotkey);
                                state.game_profiles = profiles.into_boxed_slice();
                                save(&state);
                                let _ = notify_daemon_reload();
                            }
                            if let Some(w) = win_tick.upgrade() {
                                sync_game_profiles_ui(&state, &w, Some(idx));
                            }
                        }
                        HotkeyCaptureTarget::None => {}
                    }
                    stop_tick();
                    return;
                }

                if target_now == HotkeyCaptureTarget::GlobalHotkey {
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
                }
            });
        }
    };

    {
        let begin_fn = begin_recording.clone();
        win.on_toggle_hotkey_recording(move || {
            begin_fn(HotkeyCaptureTarget::GlobalHotkey);
        });
    }

    {
        let win_weak = win.as_weak();
        let begin_fn = begin_recording;
        win.on_toggle_game_key_recording(move |is_activate| {
            let Some(w) = win_weak.upgrade() else {
                return;
            };
            let idx = w.get_selected_game_index();
            if idx < 0 {
                return;
            }
            let target = if is_activate {
                HotkeyCaptureTarget::GameActivateKey(idx as usize)
            } else {
                HotkeyCaptureTarget::GameDeactivateKey(idx as usize)
            };
            begin_fn(target);
        });
    }

    {
        let win_weak = win.as_weak();
        let cfg_ref = Rc::clone(&cfg);
        win.on_remove_game_key(move |is_activate, key_idx| {
            if key_idx < 0 {
                return;
            }
            let Some(w) = win_weak.upgrade() else {
                return;
            };
            let idx = w.get_selected_game_index();
            if idx < 0 {
                return;
            }
            let pidx = idx as usize;
            let kidx = key_idx as usize;
            let mut state = cfg_ref.borrow_mut();
            let mut profiles = state.game_profiles.to_vec();
            if let Some(p) = profiles.get_mut(pidx) {
                let target = if is_activate {
                    &mut p.activate_keys
                } else {
                    &mut p.deactivate_keys
                };
                if kidx < target.len() {
                    let mut list = target.to_vec();
                    list.remove(kidx);
                    *target = list.into_boxed_slice();
                    state.game_profiles = profiles.into_boxed_slice();
                    save(&state);
                    let _ = notify_daemon_reload();
                    sync_game_profiles_ui(&state, &w, Some(pidx));
                }
            }
        });
    }

    {
        let win_weak = win.as_weak();
        let cfg_ref = Rc::clone(&cfg);
        let stop_fn = stop_recording.clone();
        win.on_select_game_profile(move |idx| {
            stop_fn();
            if idx < 0 {
                return;
            }
            if let Some(w) = win_weak.upgrade() {
                sync_game_profiles_ui(&cfg_ref.borrow(), &w, Some(idx as usize));
            }
        });
    }

    {
        let win_weak = win.as_weak();
        let cfg_ref = Rc::clone(&cfg);
        let stop_fn = stop_recording.clone();
        win.on_add_game_profile(move || {
            stop_fn();
            if let Some(w) = win_weak.upgrade() {
                let mut state = cfg_ref.borrow_mut();
                let mut profiles = state.game_profiles.to_vec();
                let num = profiles.len() + 1;
                profiles.push(GameProfile::default_for_exe(&format!("Game #{num}"), ""));
                let new_idx = profiles.len() - 1;
                state.game_profiles = profiles.into_boxed_slice();
                save(&state);
                let _ = notify_daemon_reload();
                sync_game_profiles_ui(&state, &w, Some(new_idx));
            }
        });
    }

    {
        let win_weak = win.as_weak();
        let cfg_ref = Rc::clone(&cfg);
        let stop_fn = stop_recording.clone();
        win.on_remove_game_profile(move |idx| {
            stop_fn();
            if idx < 0 {
                return;
            }
            if let Some(w) = win_weak.upgrade() {
                let ridx = idx as usize;
                let mut state = cfg_ref.borrow_mut();
                let mut profiles = state.game_profiles.to_vec();
                if ridx < profiles.len() {
                    profiles.remove(ridx);
                    state.game_profiles = profiles.into_boxed_slice();
                    save(&state);
                    let _ = notify_daemon_reload();
                    let next_idx = if state.game_profiles.is_empty() {
                        None
                    } else {
                        Some(ridx.min(state.game_profiles.len() - 1))
                    };
                    sync_game_profiles_ui(&state, &w, next_idx);
                }
            }
        });
    }

    {
        let win_weak = win.as_weak();
        let cfg_ref = Rc::clone(&cfg);
        win.on_game_profile_edited(move |name, exe, enabled| {
            let Some(w) = win_weak.upgrade() else {
                return;
            };
            let idx = w.get_selected_game_index();
            if idx < 0 {
                return;
            }
            let pidx = idx as usize;
            let mut state = cfg_ref.borrow_mut();
            let mut profiles = state.game_profiles.to_vec();
            if let Some(p) = profiles.get_mut(pidx) {
                p.name = Box::from(name.as_str());
                p.executable = Box::from(exe.as_str());
                p.enabled = enabled;
                state.game_profiles = profiles.into_boxed_slice();
                save(&state);
                let _ = notify_daemon_reload();
                let items: Vec<GameProfileItem> = state
                    .game_profiles
                    .iter()
                    .map(|g| GameProfileItem {
                        name: SharedString::from(g.name.as_ref()),
                        executable: SharedString::from(g.executable.as_ref()),
                        enabled: g.enabled,
                    })
                    .collect();
                w.set_game_profiles(ModelRc::from(Rc::new(VecModel::from(items))));
            }
        });
    }

    {
        let win_weak = win.as_weak();
        let cfg_ref = Rc::clone(&cfg);
        let stop_fn = stop_recording.clone();
        win.on_browse_game_exe(move || {
            stop_fn();
            let Some(w) = win_weak.upgrade() else {
                return;
            };
            let idx = w.get_selected_game_index();
            if idx < 0 {
                return;
            }
            let Some(chosen) = browse_executable_dialog() else {
                return;
            };
            let pidx = idx as usize;
            let mut state = cfg_ref.borrow_mut();
            let mut profiles = state.game_profiles.to_vec();
            if let Some(p) = profiles.get_mut(pidx) {
                let exe_str = chosen.to_string_lossy().to_string();
                let stem = chosen
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Game")
                    .to_string();
                p.executable = Box::from(exe_str.as_str());
                if p.name.trim().is_empty() || p.name.starts_with("Game #") {
                    p.name = Box::from(stem.as_str());
                }
                state.game_profiles = profiles.into_boxed_slice();
                save(&state);
                let _ = notify_daemon_reload();
                sync_game_profiles_ui(&state, &w, Some(pidx));
            }
        });
    }

    let pick_timer = Rc::new(Timer::default());
    {
        let win_weak = win.as_weak();
        let cfg_ref = Rc::clone(&cfg);
        let stop_fn = stop_recording.clone();
        let pick_timer_ref = Rc::clone(&pick_timer);
        win.on_pick_active_window(move || {
            stop_fn();
            let Some(w) = win_weak.upgrade() else {
                return;
            };
            if w.get_picking_window() {
                pick_timer_ref.stop();
                w.set_picking_window(false);
                return;
            }
            let idx = w.get_selected_game_index();
            if idx < 0 {
                return;
            }
            w.set_picking_window(true);

            let ticks = Rc::new(RefCell::new(0u32));
            let win_tick = win_weak.clone();
            let cfg_tick = Rc::clone(&cfg_ref);
            let timer_stop = Rc::clone(&pick_timer_ref);
            let pidx = idx as usize;
            pick_timer_ref.start(TimerMode::Repeated, Duration::from_millis(100), move || {
                let mut count = ticks.borrow_mut();
                *count += 1;
                if *count > 100 {
                    timer_stop.stop();
                    if let Some(w) = win_tick.upgrade() {
                        w.set_picking_window(false);
                    }
                    return;
                }

                if let Some((exe_name, title)) = capture_other_foreground_window() {
                    timer_stop.stop();
                    let mut state = cfg_tick.borrow_mut();
                    let mut profiles = state.game_profiles.to_vec();
                    if let Some(p) = profiles.get_mut(pidx) {
                        p.executable = Box::from(exe_name.as_str());
                        if p.name.trim().is_empty() || p.name.starts_with("Game #") {
                            let auto_name = if !title.trim().is_empty() {
                                title
                            } else {
                                Path::new(&exe_name)
                                    .file_stem()
                                    .and_then(|s| s.to_str())
                                    .unwrap_or(&exe_name)
                                    .to_string()
                            };
                            p.name = Box::from(auto_name.as_str());
                        }
                        state.game_profiles = profiles.into_boxed_slice();
                        save(&state);
                        let _ = notify_daemon_reload();
                    }
                    if let Some(w) = win_tick.upgrade() {
                        w.set_picking_window(false);
                        sync_game_profiles_ui(&state, &w, Some(pidx));
                    }
                    focus_existing_settings_window();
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

fn add_unique_game_key(target: &mut Box<[ToggleHotkey]>, hk: ToggleHotkey) {
    if hk.virtual_key == 0 || target.len() >= MAX_GAME_KEYS || target.contains(&hk) {
        return;
    }
    let mut list = target.to_vec();
    list.push(hk);
    *target = list.into_boxed_slice();
}

fn browse_executable_dialog() -> Option<PathBuf> {
    let mut file_buf = [0u16; 520];
    let filter: Vec<u16> = "Executable (*.exe)\0*.exe\0All Files (*.*)\0*.*\0\0"
        .encode_utf16()
        .collect();
    let mut ofn: OPENFILENAMEW = unsafe { zeroed() };
    ofn.lStructSize = size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner = find_our_settings_hwnd();
    ofn.lpstrFilter = filter.as_ptr();
    ofn.lpstrFile = file_buf.as_mut_ptr();
    ofn.nMaxFile = file_buf.len() as u32;
    ofn.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;

    let ok = unsafe { GetOpenFileNameW(&mut ofn) };
    if ok == 0 {
        return None;
    }
    let end = file_buf
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(file_buf.len());
    Some(PathBuf::from(String::from_utf16_lossy(&file_buf[..end])))
}

fn capture_other_foreground_window() -> Option<(String, String)> {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == 0 || pid == std::process::id() {
            return None;
        }

        let proc_handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if proc_handle.is_null() {
            return None;
        }
        let mut path_buf = [0u16; 260];
        let mut len = path_buf.len() as u32;
        let ok = QueryFullProcessImageNameW(proc_handle, 0, path_buf.as_mut_ptr(), &mut len);
        CloseHandle(proc_handle);
        if ok == 0 || len == 0 {
            return None;
        }
        let full = String::from_utf16_lossy(&path_buf[..len as usize]);
        let exe_name = full.rsplit('\\').next()?.to_string();

        let mut title_buf = [0u16; 256];
        let tlen = GetWindowTextW(hwnd, title_buf.as_mut_ptr(), title_buf.len() as i32);
        let title = if tlen > 0 {
            String::from_utf16_lossy(&title_buf[..tlen as usize])
        } else {
            String::new()
        };
        Some((exe_name, title))
    }
}

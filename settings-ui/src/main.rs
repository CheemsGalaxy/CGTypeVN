#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod icons;
mod win_picker;

use core::ptr;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use app_config::{
    AppConfig, AppRule, AppRuleMode, Charset, GameProfile, SingleInstanceGuard, derive_app_name,
    format_hotkey_display, is_auto_start_enabled, is_elevated, load_or_default,
    notify_daemon_hotkey_recording, notify_daemon_reload, notify_daemon_settings_closed,
    notify_daemon_toggle_admin, relaunch_de_elevated, relaunch_elevated, save, set_auto_start,
};
use slint::{ComponentHandle, Image, ModelRc, SharedString, Timer, TimerMode, VecModel};
use vi_engine::{InputMethod, ToneRule};
use win_hook::{MAX_GAME_KEYS, ToggleHotkey};
use windows_sys::Win32::Foundation::HWND;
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
    win.set_smart_switch(cfg.smart_switch);
    win.set_smart_switch_fixed_only(cfg.smart_switch_fixed_only);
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

#[derive(Default)]
struct AppUiCache {
    running_apps: HashMap<String, String>,
    icons: HashMap<String, Option<Image>>,
}

impl AppUiCache {
    fn resolve_icon(&mut self, exe_lower: &str, rule_exe_path: &str) -> Option<Image> {
        if let Some(cached) = self.icons.get(exe_lower) {
            return cached.clone();
        }
        let candidate = if !rule_exe_path.trim().is_empty() {
            Some(rule_exe_path.to_string())
        } else if let Some(running_path) = self.running_apps.get(exe_lower) {
            Some(running_path.clone())
        } else {
            win_picker::resolve_fallback_exe_path(exe_lower)
        };
        let extracted = candidate.as_deref().and_then(icons::extract_exe_icon_image);
        self.icons.insert(exe_lower.to_string(), extracted.clone());
        extracted
    }
}

fn is_exe_in_game_mode(cfg: &AppConfig, exe_lower: &str, rule_exe_path: &str) -> bool {
    let path_lower = rule_exe_path.trim().to_ascii_lowercase();
    cfg.game_profiles.iter().any(|p| {
        if !p.enabled {
            return false;
        }
        let pat_norm = p.executable.trim().replace('/', "\\").to_ascii_lowercase();
        if pat_norm.is_empty() {
            return false;
        }
        let pat_name = pat_norm.rsplit('\\').next().unwrap_or(&pat_norm);
        pat_name == exe_lower
            || (!path_lower.is_empty() && p.matches_process(&path_lower, exe_lower))
    })
}

fn sync_app_rules_ui(cfg: &AppConfig, win: &SettingsWindow, cache: &mut AppUiCache) {
    let search = win.get_app_search_text().trim().to_ascii_lowercase();
    let filter_mode = win.get_app_filter_mode();

    let mut rows: Vec<(bool, AppRuleItem)> = Vec::new();
    for rule in cfg.app_rules.iter().rev() {
        let matches_filter = match filter_mode {
            1 => rule.mode == AppRuleMode::RememberLast,
            2 => matches!(rule.mode, AppRuleMode::AlwaysVi | AppRuleMode::AlwaysEn),
            3 => rule.mode == AppRuleMode::Ignore,
            _ => true,
        };
        if !matches_filter {
            continue;
        }

        let exe_lower = rule.executable.trim().to_ascii_lowercase();
        if !search.is_empty()
            && !rule.name.to_ascii_lowercase().contains(&search)
            && !exe_lower.contains(&search)
        {
            continue;
        }

        let is_running = cache.running_apps.contains_key(&exe_lower);
        let in_game_mode = is_exe_in_game_mode(cfg, &exe_lower, &rule.exe_path);
        let icon_opt = cache.resolve_icon(&exe_lower, &rule.exe_path);
        let (badge_letter, badge_color) = icons::monogram_for_app(&rule.name, &exe_lower);
        let has_icon = icon_opt.is_some();

        rows.push((
            is_running,
            AppRuleItem {
                name: SharedString::from(rule.name.as_ref()),
                executable: SharedString::from(exe_lower.as_str()),
                mode_index: rule.mode.to_index(),
                in_game_mode,
                is_running,
                has_overrides: rule.input_method.is_some() || rule.charset.is_some(),
                has_icon,
                icon: icon_opt.unwrap_or_default(),
                badge_letter: SharedString::from(badge_letter.as_str()),
                badge_color,
            },
        ));
    }

    // ưu tiên hiển thị app đang chạy ở đầu danh sách, giữ nguyên thứ tự vừa dùng trong từng nhóm
    rows.sort_by_key(|(is_running, _)| !*is_running);
    let items: Vec<AppRuleItem> = rows.into_iter().map(|(_, item)| item).collect();
    win.set_filtered_app_rules(ModelRc::from(Rc::new(VecModel::from(items))));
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
    cfg.smart_switch = win.get_smart_switch();
    cfg.smart_switch_fixed_only = win.get_smart_switch_fixed_only();
}

// đọc lại app_rules mới nhất trên đĩa trước khi ghi để không làm mất trạng thái app daemon vừa học
fn save_preserving_app_rules(cfg: &mut AppConfig) {
    cfg.app_rules = load_or_default().app_rules;
    save(cfg);
}

fn daemon_exe_path() -> Option<std::path::PathBuf> {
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

    let app_cache = Rc::new(RefCell::new(AppUiCache {
        running_apps: win_picker::enumerate_running_window_apps(),
        icons: HashMap::new(),
    }));

    let win = SettingsWindow::new().expect("không khởi tạo được cửa sổ cài đặt slint");
    win.set_window_icon(icons::render_cgtype_logo_image(32));
    apply_config(&cfg.borrow(), &win);
    sync_app_rules_ui(&cfg.borrow(), &win, &mut app_cache.borrow_mut());
    sync_game_profiles_ui(&cfg.borrow(), &win, Some(0));

    {
        let win_weak = win.as_weak();
        let cfg_ref = Rc::clone(&cfg);
        win.on_config_changed(move || {
            if let Some(w) = win_weak.upgrade() {
                let mut state = cfg_ref.borrow_mut();
                pull_config(&mut state, &w);
                save_preserving_app_rules(&mut state);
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
                    save_preserving_app_rules(&mut state);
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
                save_preserving_app_rules(&mut state);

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
                save_preserving_app_rules(&mut state);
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
            save_preserving_app_rules(&mut state);
            let _ = notify_daemon_reload();
        });
    }

    {
        let win_weak = win.as_weak();
        let cfg_ref = Rc::clone(&cfg);
        let cache_ref = Rc::clone(&app_cache);
        win.on_app_filter_changed(move || {
            if let Some(w) = win_weak.upgrade() {
                sync_app_rules_ui(&cfg_ref.borrow(), &w, &mut cache_ref.borrow_mut());
            }
        });
    }

    {
        let win_weak = win.as_weak();
        let cfg_ref = Rc::clone(&cfg);
        let cache_ref = Rc::clone(&app_cache);
        win.on_app_rule_mode_changed(move |exe, mode_idx| {
            let mut state = cfg_ref.borrow_mut();
            if let Some(existing) = state.get_app_rule(exe.as_str()).cloned() {
                let mut updated = existing;
                updated.mode = AppRuleMode::from_index(mode_idx);
                updated.auto_learned = false;
                state.upsert_app_rule(updated);
                save(&state);
                let _ = notify_daemon_reload();
                if let Some(w) = win_weak.upgrade() {
                    sync_app_rules_ui(&state, &w, &mut cache_ref.borrow_mut());
                }
            }
        });
    }

    {
        let win_weak = win.as_weak();
        let cfg_ref = Rc::clone(&cfg);
        win.on_open_app_override(move |exe| {
            let Some(w) = win_weak.upgrade() else {
                return;
            };
            let state = cfg_ref.borrow();
            let Some(rule) = state.get_app_rule(exe.as_str()) else {
                return;
            };
            w.set_override_app_name(SharedString::from(rule.name.as_ref()));
            w.set_override_app_exe(SharedString::from(rule.executable.as_ref()));
            w.set_override_input_method_index(match rule.input_method {
                None => 0,
                Some(InputMethod::Telex) => 1,
                Some(InputMethod::Vni) => 2,
            });
            w.set_override_charset_index(match rule.charset {
                None => 0,
                Some(Charset::Unicode) => 1,
                Some(Charset::Tcvn3) => 2,
                Some(Charset::VniWindows) => 3,
            });
            w.set_override_dialog_open(true);
        });
    }

    {
        let win_weak = win.as_weak();
        let cfg_ref = Rc::clone(&cfg);
        let cache_ref = Rc::clone(&app_cache);
        win.on_app_rule_override_changed(move |exe, method_idx, charset_idx| {
            let mut state = cfg_ref.borrow_mut();
            let Some(mut updated) = state.get_app_rule(exe.as_str()).cloned() else {
                return;
            };
            updated.input_method = match method_idx {
                1 => Some(InputMethod::Telex),
                2 => Some(InputMethod::Vni),
                _ => None,
            };
            updated.charset = match charset_idx {
                1 => Some(Charset::Unicode),
                2 => Some(Charset::Tcvn3),
                3 => Some(Charset::VniWindows),
                _ => None,
            };
            state.upsert_app_rule(updated);
            save(&state);
            let _ = notify_daemon_reload();
            if let Some(w) = win_weak.upgrade() {
                sync_app_rules_ui(&state, &w, &mut cache_ref.borrow_mut());
            }
        });
    }

    {
        let win_weak = win.as_weak();
        let cfg_ref = Rc::clone(&cfg);
        let cache_ref = Rc::clone(&app_cache);
        win.on_reset_app_override(move || {
            let Some(w) = win_weak.upgrade() else {
                return;
            };
            let exe = w.get_override_app_exe();
            let mut state = cfg_ref.borrow_mut();
            if let Some(mut updated) = state.get_app_rule(exe.as_str()).cloned() {
                updated.input_method = None;
                updated.charset = None;
                state.upsert_app_rule(updated);
                save(&state);
                let _ = notify_daemon_reload();
                w.set_override_input_method_index(0);
                w.set_override_charset_index(0);
                sync_app_rules_ui(&state, &w, &mut cache_ref.borrow_mut());
            }
        });
    }

    {
        let win_weak = win.as_weak();
        win.on_close_app_override(move || {
            if let Some(w) = win_weak.upgrade() {
                w.set_override_dialog_open(false);
            }
        });
    }

    {
        let win_weak = win.as_weak();
        let cfg_ref = Rc::clone(&cfg);
        let cache_ref = Rc::clone(&app_cache);
        win.on_remove_app_rule(move |exe| {
            let mut state = cfg_ref.borrow_mut();
            if state.remove_app_rule(exe.as_str()) {
                save(&state);
                let _ = notify_daemon_reload();
                if let Some(w) = win_weak.upgrade() {
                    if w.get_override_dialog_open() && w.get_override_app_exe() == exe {
                        w.set_override_dialog_open(false);
                    }
                    sync_app_rules_ui(&state, &w, &mut cache_ref.borrow_mut());
                }
            }
        });
    }

    {
        let win_weak = win.as_weak();
        let cfg_ref = Rc::clone(&cfg);
        let cache_ref = Rc::clone(&app_cache);
        win.on_clear_auto_app_history(move || {
            let mut state = cfg_ref.borrow_mut();
            state.clear_auto_learned_app_rules();
            save(&state);
            let _ = notify_daemon_reload();
            if let Some(w) = win_weak.upgrade() {
                w.set_override_dialog_open(false);
                sync_app_rules_ui(&state, &w, &mut cache_ref.borrow_mut());
            }
        });
    }

    {
        let win_weak = win.as_weak();
        let cfg_ref = Rc::clone(&cfg);
        let cache_ref = Rc::clone(&app_cache);
        win.on_reset_app_rules_default(move || {
            let mut state = cfg_ref.borrow_mut();
            state.reset_app_rules_to_default();
            save(&state);
            let _ = notify_daemon_reload();
            if let Some(w) = win_weak.upgrade() {
                w.set_override_dialog_open(false);
                apply_config(&state, &w);
                sync_app_rules_ui(&state, &w, &mut cache_ref.borrow_mut());
            }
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
                            save_preserving_app_rules(&mut state);
                            let _ = notify_daemon_reload();
                        }
                        HotkeyCaptureTarget::GameActivateKey(idx) => {
                            let mut state = cfg_tick.borrow_mut();
                            let mut profiles = state.game_profiles.to_vec();
                            if let Some(p) = profiles.get_mut(idx) {
                                add_unique_game_key(&mut p.activate_keys, new_hotkey);
                                state.game_profiles = profiles.into_boxed_slice();
                                save_preserving_app_rules(&mut state);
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
                                save_preserving_app_rules(&mut state);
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
                            save_preserving_app_rules(&mut state);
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
                    save_preserving_app_rules(&mut state);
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
        let cache_ref = Rc::clone(&app_cache);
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
                save_preserving_app_rules(&mut state);
                let _ = notify_daemon_reload();
                sync_game_profiles_ui(&state, &w, Some(new_idx));
                sync_app_rules_ui(&state, &w, &mut cache_ref.borrow_mut());
            }
        });
    }

    {
        let win_weak = win.as_weak();
        let cfg_ref = Rc::clone(&cfg);
        let cache_ref = Rc::clone(&app_cache);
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
                    save_preserving_app_rules(&mut state);
                    let _ = notify_daemon_reload();
                    let next_idx = if state.game_profiles.is_empty() {
                        None
                    } else {
                        Some(ridx.min(state.game_profiles.len() - 1))
                    };
                    sync_game_profiles_ui(&state, &w, next_idx);
                    sync_app_rules_ui(&state, &w, &mut cache_ref.borrow_mut());
                }
            }
        });
    }

    {
        let win_weak = win.as_weak();
        let cfg_ref = Rc::clone(&cfg);
        let cache_ref = Rc::clone(&app_cache);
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
                save_preserving_app_rules(&mut state);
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
                sync_app_rules_ui(&state, &w, &mut cache_ref.borrow_mut());
            }
        });
    }

    {
        let win_weak = win.as_weak();
        let cfg_ref = Rc::clone(&cfg);
        let cache_ref = Rc::clone(&app_cache);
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
            let Some(chosen) = win_picker::browse_executable_dialog(find_our_settings_hwnd())
            else {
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
                save_preserving_app_rules(&mut state);
                let _ = notify_daemon_reload();
                sync_game_profiles_ui(&state, &w, Some(pidx));
                sync_app_rules_ui(&state, &w, &mut cache_ref.borrow_mut());
            }
        });
    }

    {
        let win_weak = win.as_weak();
        let cfg_ref = Rc::clone(&cfg);
        let cache_ref = Rc::clone(&app_cache);
        let stop_fn = stop_recording.clone();
        win.on_add_app_browse(move || {
            stop_fn();
            let Some(w) = win_weak.upgrade() else {
                return;
            };
            let Some(chosen) = win_picker::browse_executable_dialog(find_our_settings_hwnd())
            else {
                return;
            };
            let Some(file_name) = chosen.file_name().and_then(|s| s.to_str()) else {
                return;
            };
            let exe_lower = file_name.trim().to_ascii_lowercase();
            let exe_path = chosen.to_string_lossy().to_string();
            let stem = chosen
                .file_stem()
                .and_then(|s| s.to_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| derive_app_name(&exe_lower));

            let mut state = cfg_ref.borrow_mut();
            let updated = if let Some(mut existing) = state.get_app_rule(&exe_lower).cloned() {
                existing.exe_path = Box::from(exe_path.as_str());
                existing.auto_learned = false;
                existing
            } else {
                AppRule {
                    name: Box::from(stem.as_str()),
                    executable: Box::from(exe_lower.as_str()),
                    exe_path: Box::from(exe_path.as_str()),
                    mode: AppRuleMode::RememberLast,
                    last_enabled: None,
                    input_method: None,
                    charset: None,
                    auto_learned: false,
                }
            };
            state.upsert_app_rule(updated);
            save(&state);
            let _ = notify_daemon_reload();
            {
                let mut cache = cache_ref.borrow_mut();
                cache.icons.remove(&exe_lower);
                sync_app_rules_ui(&state, &w, &mut cache);
            }
        });
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum PickTarget {
        GameProfile(usize),
        AppRule,
    }

    let pick_timer = Rc::new(Timer::default());
    let pick_target = Rc::new(RefCell::new(None::<PickTarget>));

    let start_window_picker = {
        let win_weak = win.as_weak();
        let cfg_ref = Rc::clone(&cfg);
        let cache_ref = Rc::clone(&app_cache);
        let stop_fn = stop_recording.clone();
        let pick_timer_ref = Rc::clone(&pick_timer);
        let pick_target_ref = Rc::clone(&pick_target);
        move |target: PickTarget| {
            stop_fn();
            let Some(w) = win_weak.upgrade() else {
                return;
            };
            let current = *pick_target_ref.borrow();
            pick_timer_ref.stop();
            *pick_target_ref.borrow_mut() = None;
            w.set_picking_window(false);
            w.set_picking_app_window(false);
            if current == Some(target) {
                return;
            }

            *pick_target_ref.borrow_mut() = Some(target);
            match target {
                PickTarget::GameProfile(_) => w.set_picking_window(true),
                PickTarget::AppRule => w.set_picking_app_window(true),
            }

            let ticks = Rc::new(RefCell::new(0u32));
            let win_tick = win_weak.clone();
            let cfg_tick = Rc::clone(&cfg_ref);
            let cache_tick = Rc::clone(&cache_ref);
            let timer_stop = Rc::clone(&pick_timer_ref);
            let target_stop = Rc::clone(&pick_target_ref);
            pick_timer_ref.start(TimerMode::Repeated, Duration::from_millis(100), move || {
                let mut count = ticks.borrow_mut();
                *count += 1;
                if *count > 100 {
                    timer_stop.stop();
                    *target_stop.borrow_mut() = None;
                    if let Some(w) = win_tick.upgrade() {
                        w.set_picking_window(false);
                        w.set_picking_app_window(false);
                    }
                    return;
                }

                if let Some(picked) = win_picker::capture_other_foreground_window() {
                    let active_target = target_stop.borrow_mut().take();
                    timer_stop.stop();

                    let mut state = cfg_tick.borrow_mut();
                    match active_target {
                        Some(PickTarget::GameProfile(pidx)) => {
                            let mut profiles = state.game_profiles.to_vec();
                            if let Some(p) = profiles.get_mut(pidx) {
                                p.executable = Box::from(picked.exe_name.as_str());
                                if p.name.trim().is_empty() || p.name.starts_with("Game #") {
                                    let auto_name = if !picked.title.trim().is_empty() {
                                        picked.title.clone()
                                    } else {
                                        Path::new(&picked.exe_name)
                                            .file_stem()
                                            .and_then(|s| s.to_str())
                                            .unwrap_or(&picked.exe_name)
                                            .to_string()
                                    };
                                    p.name = Box::from(auto_name.as_str());
                                }
                                state.game_profiles = profiles.into_boxed_slice();
                                save_preserving_app_rules(&mut state);
                                let _ = notify_daemon_reload();
                            }
                            if let Some(w) = win_tick.upgrade() {
                                w.set_picking_window(false);
                                w.set_picking_app_window(false);
                                sync_game_profiles_ui(&state, &w, Some(pidx));
                                sync_app_rules_ui(&state, &w, &mut cache_tick.borrow_mut());
                            }
                        }
                        Some(PickTarget::AppRule) => {
                            let exe_lower = picked.exe_name.trim().to_ascii_lowercase();
                            let auto_name = if !picked.title.trim().is_empty() {
                                picked.title.clone()
                            } else {
                                derive_app_name(&exe_lower)
                            };
                            let updated = if let Some(mut existing) =
                                state.get_app_rule(&exe_lower).cloned()
                            {
                                existing.exe_path = Box::from(picked.exe_path.as_str());
                                existing.auto_learned = false;
                                existing
                            } else {
                                AppRule {
                                    name: Box::from(auto_name.as_str()),
                                    executable: Box::from(exe_lower.as_str()),
                                    exe_path: Box::from(picked.exe_path.as_str()),
                                    mode: AppRuleMode::RememberLast,
                                    last_enabled: None,
                                    input_method: None,
                                    charset: None,
                                    auto_learned: false,
                                }
                            };
                            state.upsert_app_rule(updated);
                            save(&state);
                            let _ = notify_daemon_reload();
                            if let Some(w) = win_tick.upgrade() {
                                w.set_picking_window(false);
                                w.set_picking_app_window(false);
                                let mut cache = cache_tick.borrow_mut();
                                cache
                                    .running_apps
                                    .insert(exe_lower.clone(), picked.exe_path);
                                cache.icons.remove(&exe_lower);
                                sync_app_rules_ui(&state, &w, &mut cache);
                            }
                        }
                        None => {}
                    }
                    focus_existing_settings_window();
                }
            });
        }
    };

    {
        let win_weak = win.as_weak();
        let start_fn = start_window_picker.clone();
        win.on_pick_active_window(move || {
            let Some(w) = win_weak.upgrade() else {
                return;
            };
            let idx = w.get_selected_game_index();
            if idx < 0 {
                return;
            }
            start_fn(PickTarget::GameProfile(idx as usize));
        });
    }

    {
        let start_fn = start_window_picker;
        win.on_add_app_pick_window(move || {
            start_fn(PickTarget::AppRule);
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
                save_preserving_app_rules(&mut state);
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
                save_preserving_app_rules(&mut state);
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

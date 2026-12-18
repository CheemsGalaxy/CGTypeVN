pub mod channel;
pub mod clipboard_inject;
pub mod game_mode;
pub mod injector;
pub mod keyboard;
pub mod mouse;
pub mod state;
pub mod uia;
pub mod window;
pub mod worker;

pub use channel::{EventReceiver, EventSender, HookControl, HookEvent};
pub use game_mode::{ActiveGameKeys, GameChatState, GameKeyDecision, GameProfile, MAX_GAME_KEYS};
pub use state::{
    CGTYPE_SYNTHETIC_TAG, DEFAULT_CLIPBOARD_RESTORE_DELAY_MS, FOCUS_FLAG_CLIPBOARD_FALLBACK,
    FOCUS_FLAG_OMNIBOX, FOCUS_FLAG_PACED_INJECTION, FOCUS_FLAG_UIA_READY, MAGIC_EXTRA_INFO,
    SharedState, ToggleHotkey, mark_mouse_buffer_dirty, take_mouse_buffer_dirty,
};
pub use uia::{ContextPolicy, FocusRule, UiaMonitorHandle, is_omnibox_element, wildcard_match_ci};
pub use window::{is_ignored_shell_class, is_ignored_shell_window};
pub use worker::{
    ForegroundCallback, HookHandle, LocalHookGuard, MacroExpander,
    notify_manual_toggle_on_current_thread, reset_current_thread_engine, spawn_hook_thread,
    sync_game_mode_on_current_thread,
};

#[cfg(test)]
mod tests {
    use core::mem::zeroed;
    use std::sync::Arc;

    use vi_engine::{EngineConfig, InputMethod, KeyEvent, ToneRule};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, VK_BACK, VK_CONTROL, VK_ESCAPE, VK_HOME,
        VK_LCONTROL, VK_LEFT, VK_LSHIFT, VK_RETURN, VK_SHIFT, VK_SPACE, VK_TAB,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        LLKHF_INJECTED, WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_RBUTTONDOWN,
    };

    use super::*;
    use crate::injector::{
        CHROME_AUTOCOMPLETE_NEUTRALIZER, MAX_INPUT_EVENTS, build_replacement_inputs,
        build_replacement_inputs_with_mods,
    };
    use crate::keyboard::{
        HotkeyTracker, MappedKey, map_vk_to_key, should_bypass_hook, update_hotkey_state,
    };
    use crate::mouse::is_mouse_reset_message;
    use crate::window::{is_browser_autocomplete_class, is_ignored_shell_class};

    #[test]
    fn shared_state_roundtrip_is_exact() {
        let cfg = EngineConfig {
            enabled: true,
            input_method: InputMethod::Vni,
            tone_rule: ToneRule::Traditional,
            free_tone_marking: true,
            spell_check: false,
            restore_on_esc: true,
            smart_w: false,
        };
        let hotkey = ToggleHotkey::alt_z();
        let shared = SharedState::new(cfg, hotkey);

        let (loaded_cfg, loaded_hotkey) = shared.load_config();
        assert_eq!(loaded_cfg, cfg);
        assert_eq!(loaded_hotkey, hotkey);

        assert!(!shared.toggle_enabled());
        assert!(!shared.is_enabled());
    }

    #[test]
    fn bypasses_magic_tag_and_self_injected_keys() {
        assert!(should_bypass_hook(MAGIC_EXTRA_INFO, 0, false));
        assert!(should_bypass_hook(0, LLKHF_INJECTED, true));
        assert!(!should_bypass_hook(0, LLKHF_INJECTED, false));
        assert!(!should_bypass_hook(0, 0, false));
    }

    #[test]
    fn chrome_safe_replacement_prepends_neutralizer_and_extra_backspace() {
        let mut inputs: [INPUT; MAX_INPUT_EVENTS] = unsafe { zeroed() };
        let count = build_replacement_inputs(2, &['ế', 'n', 'g'], true, &mut inputs);
        assert_eq!(count, 14);

        unsafe {
            assert_eq!(
                inputs[0].Anonymous.ki.wScan,
                CHROME_AUTOCOMPLETE_NEUTRALIZER
            );
            assert_eq!(inputs[0].Anonymous.ki.dwFlags, KEYEVENTF_UNICODE);
            assert_eq!(inputs[0].Anonymous.ki.dwExtraInfo, MAGIC_EXTRA_INFO);

            assert_eq!(inputs[2].Anonymous.ki.wVk, VK_BACK);
            assert_eq!(inputs[3].Anonymous.ki.dwFlags, KEYEVENTF_KEYUP);
            assert_eq!(inputs[6].Anonymous.ki.wVk, VK_BACK);
            assert_eq!(inputs[8].Anonymous.ki.wScan, 'ế' as u16);
        }

        let plain_count = build_replacement_inputs(2, &['ế', 'n', 'g'], false, &mut inputs);
        assert_eq!(plain_count, 10);
    }

    #[test]
    fn sticky_modifier_guard_releases_before_and_restores_after_injection() {
        let mut inputs: [INPUT; MAX_INPUT_EVENTS] = unsafe { zeroed() };
        let held = [VK_LSHIFT, VK_LCONTROL];
        let count = build_replacement_inputs_with_mods(1, &['á'], false, &held, &mut inputs);
        // 2 release + 2 vk_back + 2 unicode + 2 restore = 8
        assert_eq!(count, 8);

        unsafe {
            assert_eq!(inputs[0].Anonymous.ki.wVk, VK_LSHIFT);
            assert_eq!(inputs[0].Anonymous.ki.dwFlags, KEYEVENTF_KEYUP);
            assert_eq!(inputs[1].Anonymous.ki.wVk, VK_LCONTROL);
            assert_eq!(inputs[1].Anonymous.ki.dwFlags, KEYEVENTF_KEYUP);
            assert_eq!(inputs[2].Anonymous.ki.wVk, VK_BACK);
            assert_eq!(inputs[4].Anonymous.ki.wScan, 'á' as u16);
            assert_eq!(inputs[6].Anonymous.ki.wVk, VK_LSHIFT);
            assert_eq!(inputs[6].Anonymous.ki.dwFlags, 0);
            assert_eq!(inputs[7].Anonymous.ki.wVk, VK_LCONTROL);
            assert_eq!(inputs[7].Anonymous.ki.dwFlags, 0);
        }
    }

    #[test]
    fn detects_browser_classes_and_mouse_reset_events() {
        assert!(is_browser_autocomplete_class("Chrome_WidgetWin_1"));
        assert!(is_browser_autocomplete_class("MozillaWindowClass"));
        assert!(!is_browser_autocomplete_class("Notepad"));

        assert!(is_ignored_shell_class("Shell_TrayWnd"));
        assert!(is_ignored_shell_class("NotifyIconOverflowWindow"));
        assert!(is_ignored_shell_class("MultitaskingViewFrame"));
        assert!(is_ignored_shell_class("Progman"));
        assert!(is_ignored_shell_class("#32768"));
        assert!(!is_ignored_shell_class("CabinetWClass"));
        assert!(!is_ignored_shell_class("Chrome_WidgetWin_1"));
        assert!(!is_ignored_shell_class("Notepad"));

        assert!(is_mouse_reset_message(WM_LBUTTONDOWN));
        assert!(is_mouse_reset_message(WM_RBUTTONDOWN));
        assert!(!is_mouse_reset_message(WM_MOUSEMOVE));
    }

    #[test]
    fn maps_navigation_modifiers_and_characters_correctly() {
        assert_eq!(map_vk_to_key(VK_LEFT, 0, false), MappedKey::ResetAndPass);
        assert_eq!(map_vk_to_key(VK_HOME, 0, false), MappedKey::ResetAndPass);
        assert_eq!(map_vk_to_key(VK_TAB, 0, false), MappedKey::ResetAndPass);
        assert_eq!(map_vk_to_key(VK_RETURN, 0, false), MappedKey::ResetAndPass);
        assert_eq!(
            map_vk_to_key(VK_SPACE, 0, false),
            MappedKey::Engine(KeyEvent::WordBreak)
        );
        assert_eq!(
            map_vk_to_key(0x43, ToggleHotkey::MOD_CTRL, false),
            MappedKey::ResetAndPass
        );
        assert_eq!(
            map_vk_to_key(0x5A, ToggleHotkey::MOD_CTRL, false),
            MappedKey::ResetAndPass
        );
        assert_eq!(
            map_vk_to_key(0x41, ToggleHotkey::MOD_ALT, false),
            MappedKey::ResetAndPass
        );
        assert_eq!(
            map_vk_to_key(VK_ESCAPE, 0, false),
            MappedKey::Engine(KeyEvent::Escape)
        );
        assert_eq!(
            map_vk_to_key(0x41, 0, false),
            MappedKey::Engine(KeyEvent::Char('a'))
        );
        assert_eq!(
            map_vk_to_key(0x41, ToggleHotkey::MOD_SHIFT, false),
            MappedKey::Engine(KeyEvent::Char('A'))
        );
        assert_eq!(
            map_vk_to_key(0x41, ToggleHotkey::MOD_SHIFT, true),
            MappedKey::Engine(KeyEvent::Char('a'))
        );
        assert_eq!(
            map_vk_to_key(0x31, 0, false),
            MappedKey::Engine(KeyEvent::Char('1'))
        );
        assert_eq!(
            map_vk_to_key(0x31, ToggleHotkey::MOD_SHIFT, false),
            MappedKey::ResetAndPass
        );
    }

    #[test]
    fn ctrl_shift_hotkey_blocks_false_triggers_even_with_key_repeat() {
        let hotkey = ToggleHotkey::ctrl_shift();
        let mut tracker = HotkeyTracker::default();

        let _ = update_hotkey_state(hotkey, VK_CONTROL, true, 0, &mut tracker);
        let _ = update_hotkey_state(hotkey, VK_SHIFT, true, ToggleHotkey::MOD_CTRL, &mut tracker);
        assert!(tracker.armed);

        // bấm ctrl+shift+t hoặc ctrl+shift+esc phải hủy toggle
        let (toggled, _) = update_hotkey_state(
            hotkey,
            0x54,
            true,
            ToggleHotkey::MOD_CTRL | ToggleHotkey::MOD_SHIFT,
            &mut tracker,
        );
        assert!(!toggled);
        assert!(!tracker.armed);
        assert!(tracker.tainted);

        // ngay cả khi os phát lặp phím shift lúc giữ ctrl+shift cũng không được arm lại
        let _ = update_hotkey_state(
            hotkey,
            VK_SHIFT,
            true,
            ToggleHotkey::MOD_CTRL | ToggleHotkey::MOD_SHIFT,
            &mut tracker,
        );
        assert!(!tracker.armed);

        let (toggled, _) = update_hotkey_state(
            hotkey,
            VK_SHIFT,
            false,
            ToggleHotkey::MOD_CTRL | ToggleHotkey::MOD_SHIFT,
            &mut tracker,
        );
        assert!(!toggled);

        let (toggled, _) = update_hotkey_state(
            hotkey,
            VK_CONTROL,
            false,
            ToggleHotkey::MOD_CTRL,
            &mut tracker,
        );
        assert!(!toggled);
        assert!(!tracker.tainted);

        // bấm sạch ctrl+shift rồi nhả shift sẽ kích hoạt toggle
        let _ = update_hotkey_state(hotkey, VK_CONTROL, true, 0, &mut tracker);
        let _ = update_hotkey_state(hotkey, VK_SHIFT, true, ToggleHotkey::MOD_CTRL, &mut tracker);
        assert!(tracker.armed);
        let (toggled, eat) = update_hotkey_state(
            hotkey,
            VK_SHIFT,
            false,
            ToggleHotkey::MOD_CTRL | ToggleHotkey::MOD_SHIFT,
            &mut tracker,
        );
        assert!(toggled);
        assert!(!eat);
    }

    #[test]
    fn custom_key_hotkey_toggles_once_and_suppresses_repeat() {
        let mut tracker = HotkeyTracker::default();
        let hotkey = ToggleHotkey {
            modifiers: ToggleHotkey::MOD_CTRL | ToggleHotkey::MOD_ALT,
            virtual_key: 0x20, // VK_SPACE
        };

        let (toggled, eat) = update_hotkey_state(
            hotkey,
            0x20,
            true,
            ToggleHotkey::MOD_CTRL | ToggleHotkey::MOD_ALT,
            &mut tracker,
        );
        assert!(toggled);
        assert!(eat);

        // lặp phím khi vẫn đang giữ không được phép đảo thêm lần nữa
        let (toggled_repeat, eat_repeat) = update_hotkey_state(
            hotkey,
            0x20,
            true,
            ToggleHotkey::MOD_CTRL | ToggleHotkey::MOD_ALT,
            &mut tracker,
        );
        assert!(!toggled_repeat);
        assert!(eat_repeat);

        // nhả phím rồi bấm lại sẽ đảo tiếp bình thường
        let (toggled_up, _) = update_hotkey_state(
            hotkey,
            0x20,
            false,
            ToggleHotkey::MOD_CTRL | ToggleHotkey::MOD_ALT,
            &mut tracker,
        );
        assert!(!toggled_up);

        let (toggled_again, _) = update_hotkey_state(
            hotkey,
            0x20,
            true,
            ToggleHotkey::MOD_CTRL | ToggleHotkey::MOD_ALT,
            &mut tracker,
        );
        assert!(toggled_again);
    }

    #[test]
    fn uia_context_policy_handles_password_omnibox_title_and_paced_apps() {
        let policy = ContextPolicy {
            paced_apps: vec![Box::from("notepad.exe"), Box::from("code.exe")].into_boxed_slice(),
            clipboard_fallback_enabled: true,
            clipboard_fallback_apps: vec![Box::from("GenshinImpact.exe")].into_boxed_slice(),
            game_profiles: Box::default(),
            rules: vec![
                FocusRule {
                    exe: Box::from("chrome.exe"),
                    title: Box::from("*Google Docs*"),
                    control_type: Box::from("*"),
                    allow: true,
                },
                FocusRule {
                    exe: Box::from("chrome.exe"),
                    title: Box::from("*Google Colab*"),
                    control_type: Box::from("*"),
                    allow: false,
                },
            ]
            .into_boxed_slice(),
        };

        // mật khẩu luôn ép bypass bất kể quy tắc allow
        let (bypass, _) = policy.evaluate(true, "chrome.exe", "Google Docs", "Edit", false);
        assert!(bypass);

        // google docs trên chrome cho phép gõ tiếng việt và không bật cờ omnibox
        let (bypass, flags) = policy.evaluate(
            false,
            "chrome.exe",
            "Báo cáo - Google Docs",
            "Document",
            false,
        );
        assert!(!bypass);
        assert_eq!(flags & FOCUS_FLAG_OMNIBOX, 0);

        // google colab trên chrome tự tắt tiếng việt
        let (bypass, _) = policy.evaluate(
            false,
            "chrome.exe",
            "Notebook.ipynb - Google Colab",
            "Edit",
            false,
        );
        assert!(bypass);

        // thanh địa chỉ chrome bật cờ omnibox
        assert!(is_omnibox_element(
            50004,
            "Address and search bar",
            "view_1012"
        ));
        assert!(!is_omnibox_element(50030, "Document", ""));
        let (_, flags) = policy.evaluate(false, "chrome.exe", "New Tab - Chrome", "Edit", true);
        assert_ne!(flags & FOCUS_FLAG_OMNIBOX, 0);

        // vs code bật cờ paced injection 2 nhịp
        let (_, flags) = policy.evaluate(false, "code.exe", "main.rs - VS Code", "Edit", false);
        assert_ne!(flags & FOCUS_FLAG_PACED_INJECTION, 0);
        assert_eq!(flags & FOCUS_FLAG_CLIPBOARD_FALLBACK, 0);

        // genshinimpact.exe khớp không phân biệt hoa thường và chỉ định dùng clipboard fallback
        let (bypass, flags) =
            policy.evaluate(false, "genshinimpact.exe", "Genshin Impact", "Pane", false);
        assert!(!bypass);
        assert_ne!(flags & FOCUS_FLAG_CLIPBOARD_FALLBACK, 0);
    }

    #[test]
    fn ctrl_v_inputs_release_held_shift_and_include_magic_tag() {
        let mut out: [INPUT; 16] = unsafe { zeroed() };
        let count = crate::clipboard_inject::build_ctrl_v_inputs_with_mods(&[VK_LSHIFT], &mut out);
        assert_eq!(count, 6);
        unsafe {
            assert_eq!(out[0].Anonymous.ki.wVk, VK_LSHIFT);
            assert_ne!(out[0].Anonymous.ki.dwFlags & KEYEVENTF_KEYUP, 0);
            assert_eq!(out[1].Anonymous.ki.wVk, VK_LCONTROL);
            assert_eq!(out[1].Anonymous.ki.dwFlags & KEYEVENTF_KEYUP, 0);
            assert_eq!(out[2].Anonymous.ki.wVk, 0x56);
            assert_eq!(out[3].Anonymous.ki.wVk, 0x56);
            assert_ne!(out[3].Anonymous.ki.dwFlags & KEYEVENTF_KEYUP, 0);
            assert_eq!(out[4].Anonymous.ki.wVk, VK_LCONTROL);
            assert_ne!(out[4].Anonymous.ki.dwFlags & KEYEVENTF_KEYUP, 0);
            assert_eq!(out[5].Anonymous.ki.wVk, VK_LSHIFT);
            assert_eq!(out[5].Anonymous.ki.dwFlags & KEYEVENTF_KEYUP, 0);
            for input in &out[..count] {
                assert_eq!(input.Anonymous.ki.dwExtraInfo, MAGIC_EXTRA_INFO);
            }
        }
    }

    #[test]
    fn multi_format_clipboard_backup_and_restore_preserves_formats() {
        use core::ptr;
        use windows_sys::Win32::Foundation::GlobalFree;
        use windows_sys::Win32::System::DataExchange::{
            CloseClipboard, EmptyClipboard, GetClipboardData, RegisterClipboardFormatW,
            SetClipboardData,
        };
        use windows_sys::Win32::System::Memory::{
            GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
        };

        let user_original = crate::clipboard_inject::snapshot_clipboard();

        let fmt_name: Vec<u16> = "CGTypeVN_TestCustomFmt\0".encode_utf16().collect();
        let custom_fmt = unsafe { RegisterClipboardFormatW(fmt_name.as_ptr()) };
        assert_ne!(custom_fmt, 0);
        let orig_utf16: [u16; 5] = ['o' as u16, 'r' as u16, 'i' as u16, 'g' as u16, 0];
        let custom_payload = b"custom-meta-123";

        // nạp đồng thời utf-16 và custom format trong một lần EmptyClipboard để không mất quyền sở hữu clipboard
        assert!(crate::clipboard_inject::open_clipboard_with_retry());
        unsafe {
            assert_ne!(EmptyClipboard(), 0);

            let h_uni = GlobalAlloc(GMEM_MOVEABLE, core::mem::size_of_val(&orig_utf16));
            assert!(!h_uni.is_null());
            let dst_uni = GlobalLock(h_uni) as *mut u16;
            assert!(!dst_uni.is_null());
            ptr::copy_nonoverlapping(orig_utf16.as_ptr(), dst_uni, orig_utf16.len());
            GlobalUnlock(h_uni);
            if SetClipboardData(13, h_uni).is_null() {
                GlobalFree(h_uni);
                CloseClipboard();
                crate::clipboard_inject::restore_clipboard(user_original);
                panic!("failed to set unicode clipboard format");
            }

            let hmem = GlobalAlloc(GMEM_MOVEABLE, custom_payload.len());
            assert!(!hmem.is_null());
            let dst = GlobalLock(hmem) as *mut u8;
            assert!(!dst.is_null());
            ptr::copy_nonoverlapping(custom_payload.as_ptr(), dst, custom_payload.len());
            GlobalUnlock(hmem);
            if SetClipboardData(custom_fmt, hmem).is_null() {
                GlobalFree(hmem);
                CloseClipboard();
                crate::clipboard_inject::restore_clipboard(user_original);
                panic!("failed to set custom clipboard format");
            }
            CloseClipboard();
        }

        let snap = crate::clipboard_inject::snapshot_clipboard();
        assert!(snap.captured);
        assert!(crate::clipboard_inject::write_unicode_to_clipboard(&['ử']));

        assert!(crate::clipboard_inject::open_clipboard_with_retry());
        unsafe {
            assert!(GetClipboardData(custom_fmt).is_null());
            CloseClipboard();
        }

        crate::clipboard_inject::restore_clipboard(snap);

        assert!(crate::clipboard_inject::open_clipboard_with_retry());
        unsafe {
            let h_uni = GetClipboardData(13);
            assert!(!h_uni.is_null());
            let ptr_uni = GlobalLock(h_uni) as *const u16;
            let units = core::slice::from_raw_parts(ptr_uni, 5);
            assert_eq!(units, &['o' as u16, 'r' as u16, 'i' as u16, 'g' as u16, 0]);
            GlobalUnlock(h_uni);

            let h_custom = GetClipboardData(custom_fmt);
            assert!(!h_custom.is_null());
            assert_eq!(GlobalSize(h_custom), custom_payload.len());
            let ptr_custom = GlobalLock(h_custom) as *const u8;
            let restored = core::slice::from_raw_parts(ptr_custom, custom_payload.len());
            assert_eq!(restored, custom_payload);
            GlobalUnlock(h_custom);
            EmptyClipboard();
            CloseClipboard();
        }

        crate::clipboard_inject::restore_clipboard(user_original);
    }

    #[test]
    fn hook_thread_starts_and_shuts_down_cleanly() {
        let shared = Arc::new(SharedState::default());
        let (mut handle, rx) = spawn_hook_thread(Arc::clone(&shared), false);
        assert_ne!(shared.hook_thread_id(), 0);
        assert!(handle.post_control(HookControl::ResetBuffer));

        handle.shutdown();
        assert_eq!(shared.hook_thread_id(), 0);
        assert_eq!(rx.try_recv().ok(), Some(HookEvent::HookStopped));
    }

    #[test]
    fn game_chat_state_machine_handles_shared_enter_and_ignores_repeat_and_keyup() {
        let mut profile =
            GameProfile::default_for_exe("League of Legends", "League of Legends.exe");
        profile.activate_keys = vec![
            ToggleHotkey {
                modifiers: 0,
                virtual_key: VK_RETURN,
            },
            ToggleHotkey {
                modifiers: ToggleHotkey::MOD_SHIFT,
                virtual_key: VK_RETURN,
            },
        ]
        .into_boxed_slice();
        profile.deactivate_keys = vec![
            ToggleHotkey {
                modifiers: 0,
                virtual_key: VK_RETURN,
            },
            ToggleHotkey {
                modifiers: 0,
                virtual_key: VK_ESCAPE,
            },
        ]
        .into_boxed_slice();

        let mut chat = GameChatState::default();
        let keys = ActiveGameKeys::from_profile(&profile, 1);

        // vào game khi đang bật tiếng việt: ép tắt về tiếng anh và nhớ trạng thái cũ
        assert_eq!(chat.sync_focus(keys, true), Some(false));
        assert!(!chat.is_chatting);

        // bấm enter lần 1 (keydown) -> mở chat bật tiếng việt
        assert_eq!(
            chat.handle_key(VK_RETURN, 0, true),
            GameKeyDecision::StartChat
        );
        assert!(chat.is_chatting);

        // giữ phím enter (repeat keydown) và nhả phím enter (keyup) không được đảo ngược lại
        assert_eq!(
            chat.handle_key(VK_RETURN, 0, true),
            GameKeyDecision::NoChange
        );
        assert_eq!(
            chat.handle_key(VK_RETURN, 0, false),
            GameKeyDecision::NoChange
        );
        assert!(chat.is_chatting);

        // bấm enter lần 2 -> gửi tin nhắn và tắt về tiếng anh
        assert_eq!(
            chat.handle_key(VK_RETURN, 0, true),
            GameKeyDecision::StopChat
        );
        assert!(!chat.is_chatting);
        assert_eq!(
            chat.handle_key(VK_RETURN, 0, false),
            GameKeyDecision::NoChange
        );

        // bấm shift+enter -> mở chat tổng và bấm esc -> hủy chat
        assert_eq!(
            chat.handle_key(VK_RETURN, ToggleHotkey::MOD_SHIFT, true),
            GameKeyDecision::StartChat
        );
        assert_eq!(
            chat.handle_key(VK_RETURN, ToggleHotkey::MOD_SHIFT, false),
            GameKeyDecision::NoChange
        );
        assert_eq!(
            chat.handle_key(VK_ESCAPE, 0, true),
            GameKeyDecision::StopChat
        );
        assert!(!chat.is_chatting);

        // alt-tab ra ứng dụng khác -> khôi phục lại trạng thái tiếng việt ban đầu
        let leave = ActiveGameKeys {
            generation: 2,
            ..ActiveGameKeys::default()
        };
        assert_eq!(chat.sync_focus(leave, false), Some(true));
        assert!(!chat.is_chatting);
    }

    #[test]
    fn game_profile_matching_supports_filename_and_full_path_case_insensitively() {
        let by_name = GameProfile::default_for_exe("Genshin", "GenshinImpact.exe");
        assert!(by_name.matches_process(
            "d:\\games\\genshin impact\\genshinimpact.exe",
            "genshinimpact.exe"
        ));
        assert!(!by_name.matches_process("c:\\windows\\notepad.exe", "notepad.exe"));

        let by_path = GameProfile::default_for_exe("LoL", "C:\\Riot Games\\League\\Game.exe");
        assert!(by_path.matches_process("c:\\riot games\\league\\game.exe", "game.exe"));
        assert!(!by_path.matches_process("d:\\other\\game.exe", "game.exe"));

        let mut disabled = GameProfile::default_for_exe("Disabled", "game.exe");
        disabled.enabled = false;
        assert!(!disabled.matches_process("c:\\game.exe", "game.exe"));

        // khớp game profile đang bật thì không bị rule allow=false ép bypass
        let policy = ContextPolicy {
            paced_apps: Box::default(),
            clipboard_fallback_enabled: true,
            clipboard_fallback_apps: vec![Box::from("GenshinImpact.exe")].into_boxed_slice(),
            game_profiles: vec![by_name].into_boxed_slice(),
            rules: vec![FocusRule {
                exe: Box::from("genshinimpact.exe"),
                title: Box::from("*"),
                control_type: Box::from("*"),
                allow: false,
            }]
            .into_boxed_slice(),
        };
        let (bypass, flags) = policy.evaluate_with_path(
            false,
            "d:\\games\\genshinimpact.exe",
            "genshinimpact.exe",
            "Genshin Impact",
            "Pane",
            false,
        );
        assert!(!bypass);
        assert_ne!(flags & FOCUS_FLAG_CLIPBOARD_FALLBACK, 0);

        let mut disabled_cb_policy = policy.clone();
        disabled_cb_policy.clipboard_fallback_enabled = false;
        let (_, disabled_flags) = disabled_cb_policy.evaluate_with_path(
            false,
            "d:\\games\\genshinimpact.exe",
            "genshinimpact.exe",
            "Genshin Impact",
            "Pane",
            false,
        );
        assert_eq!(disabled_flags & FOCUS_FLAG_CLIPBOARD_FALLBACK, 0);

        let (pw_bypass, _) = policy.evaluate_with_path(
            true,
            "d:\\games\\genshinimpact.exe",
            "genshinimpact.exe",
            "Genshin Impact",
            "Edit",
            false,
        );
        assert!(pw_bypass);
    }

    #[test]
    fn shared_state_toggle_and_active_game_stress_ten_thousand_times() {
        let shared = SharedState::new(EngineConfig::default(), ToggleHotkey::ctrl_shift());
        let initial = shared.is_enabled();
        let mut last_gen = 0u32;

        for step in 1..=10_000u32 {
            let next = shared.toggle_enabled();
            assert_eq!(next, if step % 2 == 1 { !initial } else { initial });
            let active = ActiveGameKeys {
                generation: 0,
                active: step % 2 == 0,
                activate: [ToggleHotkey::default(); MAX_GAME_KEYS],
                activate_len: 1,
                deactivate: [ToggleHotkey::default(); MAX_GAME_KEYS],
                deactivate_len: 1,
            };
            let new_gen = shared.update_active_game(active);
            assert!(new_gen > last_gen);
            last_gen = new_gen;
            let loaded = shared.load_active_game().unwrap();
            assert_eq!(loaded.generation, new_gen);
        }

        assert_eq!(shared.is_enabled(), initial);
        assert_eq!(shared.game_focus_generation(), 10_000);
    }
}

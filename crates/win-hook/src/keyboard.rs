use core::ptr;

use vi_engine::{KeyAction, KeyEvent};
use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyState, VK_BACK, VK_CAPITAL, VK_CONTROL, VK_DELETE, VK_DOWN, VK_END,
    VK_ESCAPE, VK_F6, VK_HOME, VK_INSERT, VK_LCONTROL, VK_LEFT, VK_LMENU, VK_LSHIFT, VK_LWIN,
    VK_MENU, VK_NEXT, VK_OEM_1, VK_OEM_2, VK_OEM_3, VK_OEM_4, VK_OEM_5, VK_OEM_6, VK_OEM_7,
    VK_OEM_8, VK_OEM_102, VK_OEM_COMMA, VK_OEM_MINUS, VK_OEM_PERIOD, VK_OEM_PLUS, VK_PRIOR,
    VK_RCONTROL, VK_RETURN, VK_RIGHT, VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SHIFT, VK_SPACE, VK_TAB,
    VK_UP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, KBDLLHOOKSTRUCT, LLKHF_ALTDOWN, LLKHF_INJECTED, WM_KEYDOWN, WM_KEYUP,
    WM_SYSKEYDOWN, WM_SYSKEYUP,
};

use crate::channel::HookEvent;
use crate::game_mode::GameKeyDecision;
use crate::injector;
use crate::state::{
    FOCUS_FLAG_CLIPBOARD_FALLBACK, FOCUS_FLAG_OMNIBOX, FOCUS_FLAG_PACED_INJECTION,
    FOCUS_FLAG_UIA_READY, MAGIC_EXTRA_INFO, ToggleHotkey, take_mouse_buffer_dirty,
};
use crate::worker::with_hook_context;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MappedKey {
    Engine(KeyEvent),
    ResetAndPass,
    PassOnly,
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct HotkeyTracker {
    pub armed: bool,
    // đánh dấu có phím khác chen giữa lúc đang giữ modifier để chống kẹt key-repeat bật lại armed
    pub tainted: bool,
    pub triggered_vk: u16,
}

impl HotkeyTracker {
    pub fn reset(&mut self) {
        self.armed = false;
        self.tainted = false;
        self.triggered_vk = 0;
    }
}

pub(crate) fn should_bypass_hook(extra_info: usize, flags: u32, injecting: bool) -> bool {
    extra_info == MAGIC_EXTRA_INFO || ((flags & LLKHF_INJECTED) != 0 && injecting)
}

pub(crate) const fn modifier_bit_for_vk(vk: u16) -> u8 {
    match vk {
        VK_CONTROL | VK_LCONTROL | VK_RCONTROL => ToggleHotkey::MOD_CTRL,
        VK_MENU | VK_LMENU | VK_RMENU => ToggleHotkey::MOD_ALT,
        VK_SHIFT | VK_LSHIFT | VK_RSHIFT => ToggleHotkey::MOD_SHIFT,
        VK_LWIN | VK_RWIN => ToggleHotkey::MOD_WIN,
        _ => 0,
    }
}

pub(crate) fn map_vk_to_key(vk: u16, modifiers: u8, caps_on: bool) -> MappedKey {
    if modifier_bit_for_vk(vk) != 0 {
        return MappedKey::PassOnly;
    }

    let has_shortcut_mod =
        (modifiers & (ToggleHotkey::MOD_CTRL | ToggleHotkey::MOD_ALT | ToggleHotkey::MOD_WIN)) != 0;
    if has_shortcut_mod {
        return MappedKey::ResetAndPass;
    }

    let shift_down = (modifiers & ToggleHotkey::MOD_SHIFT) != 0;

    if matches!(
        vk,
        VK_LEFT
            | VK_RIGHT
            | VK_UP
            | VK_DOWN
            | VK_HOME
            | VK_END
            | VK_PRIOR
            | VK_NEXT
            | VK_TAB
            | VK_RETURN
            | VK_DELETE
            | VK_INSERT
    ) {
        return MappedKey::ResetAndPass;
    }

    if vk == VK_SPACE {
        return MappedKey::Engine(KeyEvent::WordBreak);
    }

    if vk == VK_BACK {
        return MappedKey::Engine(KeyEvent::Backspace);
    }

    if vk == VK_ESCAPE {
        return MappedKey::Engine(KeyEvent::Escape);
    }

    if (0x41..=0x5A).contains(&vk) {
        let base = (vk as u8 - 0x41) + b'a';
        let ch = if shift_down ^ caps_on {
            (base as char).to_ascii_uppercase()
        } else {
            base as char
        };
        return MappedKey::Engine(KeyEvent::Char(ch));
    }

    if (0x30..=0x39).contains(&vk) {
        if shift_down {
            return MappedKey::ResetAndPass;
        }
        return MappedKey::Engine(KeyEvent::Char((vk as u8) as char));
    }

    if matches!(
        vk,
        VK_OEM_1
            | VK_OEM_2
            | VK_OEM_3
            | VK_OEM_4
            | VK_OEM_5
            | VK_OEM_6
            | VK_OEM_7
            | VK_OEM_8
            | VK_OEM_102
            | VK_OEM_COMMA
            | VK_OEM_MINUS
            | VK_OEM_PERIOD
            | VK_OEM_PLUS
    ) {
        return MappedKey::ResetAndPass;
    }

    MappedKey::PassOnly
}

pub(crate) fn update_hotkey_state(
    hotkey: ToggleHotkey,
    vk: u16,
    is_key_down: bool,
    modifiers: u8,
    tracker: &mut HotkeyTracker,
) -> (bool, bool) {
    if hotkey.modifiers == 0 && hotkey.virtual_key == 0 {
        tracker.reset();
        return (false, false);
    }

    if hotkey.virtual_key == 0 {
        let mod_bit = modifier_bit_for_vk(vk);
        if is_key_down {
            if mod_bit == 0 {
                tracker.armed = false;
                if (modifiers & hotkey.modifiers) != 0 {
                    tracker.tainted = true;
                }
                return (false, false);
            }

            let next_mods = modifiers | mod_bit;
            if next_mods == hotkey.modifiers && !tracker.tainted {
                tracker.armed = true;
            } else if (next_mods & !hotkey.modifiers) != 0 {
                tracker.armed = false;
                tracker.tainted = true;
            }
            return (false, false);
        }

        let remaining_mods = modifiers & !mod_bit;
        if tracker.armed && mod_bit != 0 && (hotkey.modifiers & mod_bit) != 0 {
            tracker.armed = false;
            if (remaining_mods & hotkey.modifiers) == 0 {
                tracker.tainted = false;
            }
            return (true, false);
        }

        if (remaining_mods & hotkey.modifiers) == 0 {
            tracker.tainted = false;
            tracker.armed = false;
        }
        return (false, false);
    }

    tracker.armed = false;
    tracker.tainted = false;
    if is_key_down && vk == hotkey.virtual_key && modifiers == hotkey.modifiers {
        // chặn key-repeat khi người dùng giữ phím tắt có phím chính để không đảo liên tục
        if tracker.triggered_vk == vk {
            return (false, true);
        }
        tracker.triggered_vk = vk;
        return (true, true);
    }
    if !is_key_down && vk == tracker.triggered_vk {
        tracker.triggered_vk = 0;
    }
    (false, false)
}

fn read_modifiers(flags: u32) -> u8 {
    let mut mods = 0u8;
    unsafe {
        if (GetAsyncKeyState(VK_CONTROL as i32) as u16 & 0x8000) != 0 {
            mods |= ToggleHotkey::MOD_CTRL;
        }
        if (GetAsyncKeyState(VK_MENU as i32) as u16 & 0x8000) != 0 || (flags & LLKHF_ALTDOWN) != 0 {
            mods |= ToggleHotkey::MOD_ALT;
        }
        if (GetAsyncKeyState(VK_SHIFT as i32) as u16 & 0x8000) != 0 {
            mods |= ToggleHotkey::MOD_SHIFT;
        }
        if ((GetAsyncKeyState(VK_LWIN as i32) | GetAsyncKeyState(VK_RWIN as i32)) as u16 & 0x8000)
            != 0
        {
            mods |= ToggleHotkey::MOD_WIN;
        }
    }
    mods
}

fn is_capslock_on() -> bool {
    // getkeystate giữ bit toggle thấp nhất đồng bộ toàn cục cho phím capslock
    unsafe { (GetKeyState(VK_CAPITAL as i32) as u16 & 0x0001) != 0 }
}

pub(crate) unsafe extern "system" fn low_level_keyboard_proc(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if code < 0 {
        return unsafe { CallNextHookEx(ptr::null_mut(), code, wparam, lparam) };
    }

    let kb = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
    if should_bypass_hook(kb.dwExtraInfo, kb.flags, injector::is_injecting()) {
        return unsafe { CallNextHookEx(ptr::null_mut(), code, wparam, lparam) };
    }

    let msg = wparam as u32;
    let is_key_down = matches!(msg, WM_KEYDOWN | WM_SYSKEYDOWN);
    let is_key_up = matches!(msg, WM_KEYUP | WM_SYSKEYUP);
    if !is_key_down && !is_key_up {
        return unsafe { CallNextHookEx(ptr::null_mut(), code, wparam, lparam) };
    }

    let vk = kb.vkCode as u16;
    let caps_on = if is_key_down { is_capslock_on() } else { false };
    let mouse_dirty = take_mouse_buffer_dirty();

    let swallow = with_hook_context(|ctx| {
        if mouse_dirty {
            ctx.engine.reset();
            ctx.hotkey_tracker.reset();
        }
        if let Some(enabled) = ctx.sync_game_mode_if_needed() {
            ctx.events.emit(HookEvent::GameModeSwitched { enabled });
        }

        let hold_vk = ctx.shared.hold_bypass_vk();
        if hold_vk != 0 && vk == hold_vk {
            if is_key_down {
                if !ctx.hold_bypass_active {
                    ctx.hold_bypass_active = true;
                    ctx.engine.reset();
                    ctx.hotkey_tracker.reset();
                }
            } else {
                ctx.hold_bypass_active = false;
                ctx.engine.reset();
            }
            // nuốt phím right alt khi dùng làm hold-to-bypass để không kích hoạt thanh menu alt của windows
            return hold_vk == VK_RMENU;
        }
        // tự phục hồi nếu sự kiện nhả phím hold-bypass bị mất khi chuyển cửa sổ uac hoặc khóa màn hình
        if ctx.hold_bypass_active
            && (hold_vk == 0 || unsafe { (GetAsyncKeyState(hold_vk as i32) as u16 & 0x8000) == 0 })
        {
            ctx.hold_bypass_active = false;
        }

        // bỏ qua truy vấn getasynckeystate khi nhả phím chữ thông thường và không kẹt bộ đếm tổ hợp
        if !is_key_down
            && modifier_bit_for_vk(vk) == 0
            && !ctx.hotkey_tracker.armed
            && !ctx.hotkey_tracker.tainted
            && ctx.hotkey_tracker.triggered_vk != vk
        {
            let _ = ctx.game_chat.handle_key(vk, 0, false);
            return false;
        }

        let modifiers = read_modifiers(kb.flags);

        if is_key_down
            && vk == VK_F6
            && modifiers == (ToggleHotkey::MOD_CTRL | ToggleHotkey::MOD_SHIFT)
        {
            ctx.hotkey_tracker.tainted = true;
            ctx.hotkey_tracker.armed = false;
            ctx.engine.reset();
            ctx.events.emit(HookEvent::ClipboardConvertRequested);
            return true;
        }

        let (cfg, hotkey) = ctx.shared.load_config();
        ctx.engine.set_config(cfg);

        if ctx.shared.is_hotkey_paused() {
            ctx.hotkey_tracker.reset();
        } else {
            let (toggled, eat_hotkey) =
                update_hotkey_state(hotkey, vk, is_key_down, modifiers, &mut ctx.hotkey_tracker);
            if toggled {
                let enabled = ctx.shared.toggle_enabled();
                ctx.game_chat.on_manual_toggle(enabled);
                let (updated_cfg, _) = ctx.shared.load_config();
                ctx.engine.set_config(updated_cfg);
                ctx.engine.reset();
                ctx.events.emit(HookEvent::LanguageToggled { enabled });
                return eat_hotkey;
            }
        }

        match ctx.game_chat.handle_key(vk, modifiers, is_key_down) {
            GameKeyDecision::StartChat => {
                ctx.engine.reset();
                ctx.shared.set_enabled(true);
                ctx.events
                    .emit(HookEvent::GameModeSwitched { enabled: true });
                return false;
            }
            GameKeyDecision::StopChat => {
                ctx.engine.reset();
                ctx.shared.set_enabled(false);
                ctx.events
                    .emit(HookEvent::GameModeSwitched { enabled: false });
                return false;
            }
            GameKeyDecision::NoChange => {}
        }

        if !is_key_down || !cfg.enabled || ctx.hold_bypass_active || ctx.shared.is_force_bypass() {
            if is_key_down {
                ctx.engine.reset();
            }
            return false;
        }

        let (macro_enabled, macro_tab_only) = ctx.shared.load_macro_flags();
        let is_macro_trigger =
            macro_enabled && (vk == VK_TAB || (!macro_tab_only && vk == VK_SPACE));
        if is_macro_trigger
            && (modifiers
                & (ToggleHotkey::MOD_CTRL | ToggleHotkey::MOD_ALT | ToggleHotkey::MOD_WIN))
                == 0
            && !ctx.engine.displayed_buffer().is_empty()
            && let Some(expander) = ctx.macro_expander
        {
            let mut out = ['\0'; 256];
            let word = ctx.engine.displayed_buffer().as_slice();
            if let Some(len) = expander(word, &mut out) {
                let backspaces = word.len().min(u8::MAX as usize) as u8;
                let focus_flags = ctx.shared.focus_flags();
                let browser_safe = (focus_flags & FOCUS_FLAG_OMNIBOX) != 0;
                let paced = (focus_flags & FOCUS_FLAG_PACED_INJECTION) != 0;
                let clipboard_fallback = (focus_flags & FOCUS_FLAG_CLIPBOARD_FALLBACK) != 0;
                let restore_delay_ms = ctx.shared.clipboard_restore_delay_ms();
                ctx.engine.reset();
                let _ = injector::send_replacement_with_options(
                    backspaces,
                    &out[..len],
                    browser_safe,
                    paced,
                    clipboard_fallback,
                    restore_delay_ms,
                    modifiers != 0,
                );
                return vk == VK_TAB;
            }
        }

        match map_vk_to_key(vk, modifiers, caps_on) {
            MappedKey::PassOnly => false,
            MappedKey::ResetAndPass => {
                ctx.engine.reset();
                false
            }
            MappedKey::Engine(event) => match ctx.engine.process_key(event) {
                KeyAction::PassThrough | KeyAction::Reset => false,
                KeyAction::Commit { backspaces, text } => {
                    let focus_flags = ctx.shared.focus_flags();
                    // khi uia đã sẵn sàng chỉ bật fix omnibox đúng lúc con trỏ nằm trong thanh địa chỉ
                    let browser_safe = if (focus_flags & FOCUS_FLAG_UIA_READY) != 0 {
                        (focus_flags & FOCUS_FLAG_OMNIBOX) != 0
                    } else {
                        ctx.refresh_foreground_if_needed();
                        ctx.is_browser_window
                    };
                    let paced = (focus_flags & FOCUS_FLAG_PACED_INJECTION) != 0;
                    let clipboard_fallback = (focus_flags & FOCUS_FLAG_CLIPBOARD_FALLBACK) != 0;
                    let restore_delay_ms = ctx.shared.clipboard_restore_delay_ms();
                    let _ = injector::send_replacement_with_options(
                        backspaces,
                        text.as_slice(),
                        browser_safe,
                        paced,
                        clipboard_fallback,
                        restore_delay_ms,
                        modifiers != 0,
                    );
                    true
                }
            },
        }
    })
    .unwrap_or(false);

    if swallow {
        1
    } else {
        unsafe { CallNextHookEx(ptr::null_mut(), code, wparam, lparam) }
    }
}

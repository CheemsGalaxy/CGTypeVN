use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU16, AtomicU32, AtomicU64, Ordering};
use vi_engine::{EngineConfig, InputMethod, ToneRule};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_RMENU;

use crate::game_mode::ActiveGameKeys;

// gắn nhãn nhận diện để hook bỏ qua sự kiện phím do chính sendinput phát ra
pub const MAGIC_EXTRA_INFO: usize = 0x4347_5456;
pub const CGTYPE_SYNTHETIC_TAG: usize = MAGIC_EXTRA_INFO;

pub const FOCUS_FLAG_OMNIBOX: u8 = 1 << 0;
pub const FOCUS_FLAG_PACED_INJECTION: u8 = 1 << 1;
pub const FOCUS_FLAG_CLIPBOARD_FALLBACK: u8 = 1 << 2;
pub const FOCUS_FLAG_UIA_READY: u8 = 1 << 7;
pub const DEFAULT_CLIPBOARD_RESTORE_DELAY_MS: u32 = 25;

const BIT_ENABLED: u64 = 1 << 0;
const BIT_INPUT_METHOD: u64 = 1 << 1;
const BIT_TONE_RULE: u64 = 1 << 2;
const BIT_FREE_TONE: u64 = 1 << 3;
const BIT_SPELL_CHECK: u64 = 1 << 4;
const BIT_RESTORE_ESC: u64 = 1 << 5;
const BIT_SMART_W: u64 = 1 << 6;
const BIT_MACRO_ENABLED: u64 = 1 << 7;
const BIT_MACRO_TAB_ONLY: u64 = 1 << 8;

const SHIFT_HOTKEY_MODS: u64 = 16;
const SHIFT_HOTKEY_VK: u64 = 24;

// cờ nguyên tử dùng chung với wh_mouse_ll để báo reset buffer mà không cần mượn refcell
static MOUSE_BUFFER_DIRTY: AtomicBool = AtomicBool::new(false);

pub fn mark_mouse_buffer_dirty() {
    MOUSE_BUFFER_DIRTY.store(true, Ordering::Release);
}

pub fn take_mouse_buffer_dirty() -> bool {
    MOUSE_BUFFER_DIRTY.swap(false, Ordering::AcqRel)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToggleHotkey {
    pub modifiers: u8,
    pub virtual_key: u16,
}

impl ToggleHotkey {
    pub const MOD_CTRL: u8 = 1 << 0;
    pub const MOD_ALT: u8 = 1 << 1;
    pub const MOD_SHIFT: u8 = 1 << 2;
    pub const MOD_WIN: u8 = 1 << 3;

    pub const fn ctrl_shift() -> Self {
        Self {
            modifiers: Self::MOD_CTRL | Self::MOD_SHIFT,
            virtual_key: 0,
        }
    }

    pub const fn alt_z() -> Self {
        Self {
            modifiers: Self::MOD_ALT,
            virtual_key: 0x5A,
        }
    }
}

impl Default for ToggleHotkey {
    fn default() -> Self {
        Self::ctrl_shift()
    }
}

// gộp toàn bộ cờ cấu hình và ngữ cảnh focus vào atomic để luồng hook đọc wait-free
#[derive(Debug)]
pub struct SharedState {
    enabled: AtomicBool,
    packed_config: AtomicU64,
    hold_bypass_vk: AtomicU16,
    force_bypass: AtomicBool,
    hotkey_paused: AtomicBool,
    focus_flags: AtomicU8,
    clipboard_restore_delay_ms: AtomicU32,
    game_focus_gen: AtomicU32,
    active_game: Mutex<ActiveGameKeys>,
    hook_thread_id: AtomicU32,
    ui_dirty: AtomicBool,
}

impl Default for SharedState {
    fn default() -> Self {
        Self::new(EngineConfig::default(), ToggleHotkey::default())
    }
}

impl SharedState {
    pub fn new(config: EngineConfig, hotkey: ToggleHotkey) -> Self {
        Self {
            enabled: AtomicBool::new(config.enabled),
            packed_config: AtomicU64::new(Self::pack(config, hotkey, false, true)),
            hold_bypass_vk: AtomicU16::new(VK_RMENU),
            force_bypass: AtomicBool::new(false),
            hotkey_paused: AtomicBool::new(false),
            focus_flags: AtomicU8::new(0),
            clipboard_restore_delay_ms: AtomicU32::new(DEFAULT_CLIPBOARD_RESTORE_DELAY_MS),
            game_focus_gen: AtomicU32::new(0),
            active_game: Mutex::new(ActiveGameKeys::default()),
            hook_thread_id: AtomicU32::new(0),
            ui_dirty: AtomicBool::new(false),
        }
    }

    pub fn load_config(&self) -> (EngineConfig, ToggleHotkey) {
        let (mut config, hotkey, _, _) = Self::unpack(self.packed_config.load(Ordering::Acquire));
        config.enabled = self.enabled.load(Ordering::Acquire);
        (config, hotkey)
    }

    pub fn load_macro_flags(&self) -> (bool, bool) {
        let bits = self.packed_config.load(Ordering::Acquire);
        (
            (bits & BIT_MACRO_ENABLED) != 0,
            (bits & BIT_MACRO_TAB_ONLY) != 0,
        )
    }

    pub fn store_config(&self, config: EngineConfig, hotkey: ToggleHotkey) {
        let (macro_enabled, macro_tab_only) = self.load_macro_flags();
        self.store_full_config(
            config,
            hotkey,
            macro_enabled,
            macro_tab_only,
            self.hold_bypass_vk(),
        );
    }

    pub fn store_full_config(
        &self,
        config: EngineConfig,
        hotkey: ToggleHotkey,
        macro_enabled: bool,
        macro_tab_only: bool,
        hold_bypass_vk: u16,
    ) {
        self.enabled.store(config.enabled, Ordering::Release);
        self.hold_bypass_vk.store(hold_bypass_vk, Ordering::Release);
        self.packed_config.store(
            Self::pack(config, hotkey, macro_enabled, macro_tab_only),
            Ordering::Release,
        );
    }

    pub fn toggle_enabled(&self) -> bool {
        let prev = self.enabled.fetch_xor(true, Ordering::AcqRel);
        let next = !prev;
        if next {
            self.packed_config.fetch_or(BIT_ENABLED, Ordering::Release);
        } else {
            self.packed_config
                .fetch_and(!BIT_ENABLED, Ordering::Release);
        }
        next
    }

    pub fn set_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Release);
        if enabled {
            self.packed_config.fetch_or(BIT_ENABLED, Ordering::Release);
        } else {
            self.packed_config
                .fetch_and(!BIT_ENABLED, Ordering::Release);
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Acquire)
    }

    pub fn hold_bypass_vk(&self) -> u16 {
        self.hold_bypass_vk.load(Ordering::Acquire)
    }

    pub fn set_hold_bypass_vk(&self, vk: u16) {
        self.hold_bypass_vk.store(vk, Ordering::Release);
    }

    pub fn set_force_bypass(&self, bypass: bool) {
        self.force_bypass.store(bypass, Ordering::Release);
    }

    pub fn is_force_bypass(&self) -> bool {
        self.force_bypass.load(Ordering::Acquire)
    }

    pub fn set_hotkey_paused(&self, paused: bool) {
        self.hotkey_paused.store(paused, Ordering::Release);
    }

    pub fn is_hotkey_paused(&self) -> bool {
        self.hotkey_paused.load(Ordering::Acquire)
    }

    pub fn set_focus_flags(&self, flags: u8) {
        self.focus_flags.store(flags, Ordering::Release);
    }

    pub fn focus_flags(&self) -> u8 {
        self.focus_flags.load(Ordering::Acquire)
    }

    pub fn set_clipboard_restore_delay_ms(&self, delay_ms: u32) {
        self.clipboard_restore_delay_ms
            .store(delay_ms, Ordering::Release);
    }

    pub fn clipboard_restore_delay_ms(&self) -> u32 {
        self.clipboard_restore_delay_ms.load(Ordering::Acquire)
    }

    pub fn update_active_game(&self, mut next: ActiveGameKeys) -> u32 {
        let generation = if let Ok(mut guard) = self.active_game.lock() {
            let next_gen = self.game_focus_gen.load(Ordering::Relaxed).wrapping_add(1);
            next.generation = next_gen;
            *guard = next;
            next_gen
        } else {
            self.game_focus_gen.load(Ordering::Relaxed).wrapping_add(1)
        };
        // chỉ tăng generation sau khi active_game đã ghi xong để hook không đọc dữ liệu cũ
        self.game_focus_gen.store(generation, Ordering::Release);
        generation
    }

    pub fn game_focus_generation(&self) -> u32 {
        self.game_focus_gen.load(Ordering::Acquire)
    }

    // dùng try_lock để callback bàn phím tuyệt đối không bao giờ chờ khóa
    pub fn load_active_game(&self) -> Option<ActiveGameKeys> {
        self.active_game.try_lock().ok().map(|g| *g)
    }

    pub fn set_hook_thread_id(&self, tid: u32) {
        self.hook_thread_id.store(tid, Ordering::Release);
    }

    pub fn hook_thread_id(&self) -> u32 {
        self.hook_thread_id.load(Ordering::Acquire)
    }

    pub fn mark_ui_dirty(&self) {
        self.ui_dirty.store(true, Ordering::Release);
    }

    pub fn take_ui_dirty(&self) -> bool {
        self.ui_dirty.swap(false, Ordering::AcqRel)
    }

    const fn pack(
        config: EngineConfig,
        hotkey: ToggleHotkey,
        macro_enabled: bool,
        macro_tab_only: bool,
    ) -> u64 {
        let mut bits = 0u64;
        if config.enabled {
            bits |= BIT_ENABLED;
        }
        if matches!(config.input_method, InputMethod::Vni) {
            bits |= BIT_INPUT_METHOD;
        }
        if matches!(config.tone_rule, ToneRule::Traditional) {
            bits |= BIT_TONE_RULE;
        }
        if config.free_tone_marking {
            bits |= BIT_FREE_TONE;
        }
        if config.spell_check {
            bits |= BIT_SPELL_CHECK;
        }
        if config.restore_on_esc {
            bits |= BIT_RESTORE_ESC;
        }
        if config.smart_w {
            bits |= BIT_SMART_W;
        }
        if macro_enabled {
            bits |= BIT_MACRO_ENABLED;
        }
        if macro_tab_only {
            bits |= BIT_MACRO_TAB_ONLY;
        }
        bits |= (hotkey.modifiers as u64) << SHIFT_HOTKEY_MODS;
        bits |= (hotkey.virtual_key as u64) << SHIFT_HOTKEY_VK;
        bits
    }

    const fn unpack(bits: u64) -> (EngineConfig, ToggleHotkey, bool, bool) {
        let config = EngineConfig {
            enabled: (bits & BIT_ENABLED) != 0,
            input_method: if (bits & BIT_INPUT_METHOD) != 0 {
                InputMethod::Vni
            } else {
                InputMethod::Telex
            },
            tone_rule: if (bits & BIT_TONE_RULE) != 0 {
                ToneRule::Traditional
            } else {
                ToneRule::Modern
            },
            free_tone_marking: (bits & BIT_FREE_TONE) != 0,
            spell_check: (bits & BIT_SPELL_CHECK) != 0,
            restore_on_esc: (bits & BIT_RESTORE_ESC) != 0,
            smart_w: (bits & BIT_SMART_W) != 0,
        };
        let hotkey = ToggleHotkey {
            modifiers: ((bits >> SHIFT_HOTKEY_MODS) & 0xFF) as u8,
            virtual_key: ((bits >> SHIFT_HOTKEY_VK) & 0xFFFF) as u16,
        };
        (
            config,
            hotkey,
            (bits & BIT_MACRO_ENABLED) != 0,
            (bits & BIT_MACRO_TAB_ONLY) != 0,
        )
    }
}

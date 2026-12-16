use crate::state::ToggleHotkey;
use crate::uia::wildcard_match_ci;

pub const MAX_GAME_KEYS: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameProfile {
    pub name: Box<str>,
    pub executable: Box<str>,
    pub enabled: bool,
    pub activate_keys: Box<[ToggleHotkey]>,
    pub deactivate_keys: Box<[ToggleHotkey]>,
}

impl GameProfile {
    pub fn default_for_exe(name: &str, executable: &str) -> Self {
        Self {
            name: Box::from(name),
            executable: Box::from(executable),
            enabled: true,
            activate_keys: vec![ToggleHotkey {
                modifiers: 0,
                virtual_key: 0x0D,
            }]
            .into_boxed_slice(),
            deactivate_keys: vec![
                ToggleHotkey {
                    modifiers: 0,
                    virtual_key: 0x0D,
                },
                ToggleHotkey {
                    modifiers: 0,
                    virtual_key: 0x1B,
                },
            ]
            .into_boxed_slice(),
        }
    }

    pub fn matches_process(&self, exe_path_lower: &str, exe_name_lower: &str) -> bool {
        if !self.enabled || self.executable.is_empty() {
            return false;
        }
        let mut pat = self.executable.to_ascii_lowercase();
        if pat.contains('/') {
            pat = pat.replace('/', "\\");
        }
        if pat.contains('\\') {
            exe_path_lower == pat
        } else {
            wildcard_match_ci(&pat, exe_name_lower)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ActiveGameKeys {
    pub active: bool,
    pub generation: u32,
    pub activate_len: u8,
    pub activate: [ToggleHotkey; MAX_GAME_KEYS],
    pub deactivate_len: u8,
    pub deactivate: [ToggleHotkey; MAX_GAME_KEYS],
}

impl ActiveGameKeys {
    pub fn from_profile(profile: &GameProfile, generation: u32) -> Self {
        let mut out = Self {
            active: true,
            generation,
            ..Self::default()
        };
        let mut a_len = 0usize;
        for &hk in profile.activate_keys.iter() {
            if hk.virtual_key != 0 && a_len < MAX_GAME_KEYS {
                out.activate[a_len] = hk;
                a_len += 1;
            }
        }
        out.activate_len = a_len as u8;

        let mut d_len = 0usize;
        for &hk in profile.deactivate_keys.iter() {
            if hk.virtual_key != 0 && d_len < MAX_GAME_KEYS {
                out.deactivate[d_len] = hk;
                d_len += 1;
            }
        }
        out.deactivate_len = d_len as u8;
        out
    }

    pub fn matches_activate(&self, vk: u16, modifiers: u8) -> bool {
        let len = (self.activate_len as usize).min(MAX_GAME_KEYS);
        self.activate[..len]
            .iter()
            .any(|b| b.virtual_key != 0 && b.virtual_key == vk && b.modifiers == modifiers)
    }

    pub fn matches_deactivate(&self, vk: u16, modifiers: u8) -> bool {
        let len = (self.deactivate_len as usize).min(MAX_GAME_KEYS);
        self.deactivate[..len]
            .iter()
            .any(|b| b.virtual_key != 0 && b.virtual_key == vk && b.modifiers == modifiers)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameKeyDecision {
    NoChange,
    StartChat,
    StopChat,
}

#[derive(Debug, Default)]
pub struct GameChatState {
    pub active_game: ActiveGameKeys,
    seen_generation: u32,
    pub is_chatting: bool,
    saved_global_enabled: Option<bool>,
    // bitmap 256 bit lọc key-repeat khi giữ phím kích hoạt hoặc tắt chat
    down_keys: [u64; 4],
}

impl GameChatState {
    pub const fn seen_generation(&self) -> u32 {
        self.seen_generation
    }

    pub fn sync_focus(&mut self, next: ActiveGameKeys, current_enabled: bool) -> Option<bool> {
        if next.generation == self.seen_generation {
            return None;
        }
        self.seen_generation = next.generation;
        self.down_keys = [0; 4];

        if next.active {
            if self.saved_global_enabled.is_none() {
                self.saved_global_enabled = Some(current_enabled);
            }
            self.active_game = next;
            self.is_chatting = false;
            return Some(false);
        }

        self.active_game = ActiveGameKeys::default();
        self.is_chatting = false;
        self.saved_global_enabled.take()
    }

    pub fn handle_key(&mut self, vk: u16, modifiers: u8, is_key_down: bool) -> GameKeyDecision {
        if !self.active_game.active {
            return GameKeyDecision::NoChange;
        }
        if !is_key_down {
            self.set_vk_down(vk, false);
            return GameKeyDecision::NoChange;
        }
        if self.is_vk_down(vk) {
            return GameKeyDecision::NoChange;
        }
        self.set_vk_down(vk, true);

        if !self.is_chatting {
            if self.active_game.matches_activate(vk, modifiers) {
                self.is_chatting = true;
                return GameKeyDecision::StartChat;
            }
        } else if self.active_game.matches_deactivate(vk, modifiers) {
            self.is_chatting = false;
            return GameKeyDecision::StopChat;
        }

        GameKeyDecision::NoChange
    }

    pub fn on_manual_toggle(&mut self, enabled: bool) {
        if self.active_game.active {
            self.is_chatting = enabled;
        }
    }

    fn is_vk_down(&self, vk: u16) -> bool {
        let idx = (vk as usize) & 0xFF;
        (self.down_keys[idx >> 6] & (1u64 << (idx & 63))) != 0
    }

    fn set_vk_down(&mut self, vk: u16, down: bool) {
        let idx = (vk as usize) & 0xFF;
        let bit = 1u64 << (idx & 63);
        if down {
            self.down_keys[idx >> 6] |= bit;
        } else {
            self.down_keys[idx >> 6] &= !bit;
        }
    }
}

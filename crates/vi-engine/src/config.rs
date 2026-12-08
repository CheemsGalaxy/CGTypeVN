#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum InputMethod {
    #[default]
    Telex = 0,
    Vni = 1,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum ToneRule {
    // đặt dấu trên nguyên âm chính với vần mở có âm đệm như oà, oè, uý
    #[default]
    Modern = 0,
    // đặt dấu trên âm đệm với vần mở như òa, òe, ùy
    Traditional = 1,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EngineConfig {
    pub enabled: bool,
    pub input_method: InputMethod,
    pub tone_rule: ToneRule,
    pub free_tone_marking: bool,
    pub spell_check: bool,
    pub restore_on_esc: bool,
    pub smart_w: bool,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            input_method: InputMethod::Telex,
            tone_rule: ToneRule::Modern,
            free_tone_marking: true,
            spell_check: true,
            restore_on_esc: true,
            smart_w: true,
        }
    }
}

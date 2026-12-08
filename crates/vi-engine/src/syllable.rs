#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum InitialConsonant {
    #[default]
    None,
    B,
    C,
    Ch,
    D,
    Dd,
    G,
    Gh,
    Gi,
    H,
    K,
    Kh,
    L,
    M,
    N,
    Ng,
    Ngh,
    Nh,
    P,
    Ph,
    // trạng thái chờ ghép với u để tạo thành tổ hợp phụ âm đầu qu
    Q,
    Qu,
    R,
    S,
    T,
    Th,
    Tr,
    V,
    X,
}

impl InitialConsonant {
    pub const fn as_lowercase_chars(self) -> &'static [char] {
        match self {
            Self::None => &[],
            Self::B => &['b'],
            Self::C => &['c'],
            Self::Ch => &['c', 'h'],
            Self::D => &['d'],
            Self::Dd => &['đ'],
            Self::G => &['g'],
            Self::Gh => &['g', 'h'],
            Self::Gi => &['g', 'i'],
            Self::H => &['h'],
            Self::K => &['k'],
            Self::Kh => &['k', 'h'],
            Self::L => &['l'],
            Self::M => &['m'],
            Self::N => &['n'],
            Self::Ng => &['n', 'g'],
            Self::Ngh => &['n', 'g', 'h'],
            Self::Nh => &['n', 'h'],
            Self::P => &['p'],
            Self::Ph => &['p', 'h'],
            Self::Q => &['q'],
            Self::Qu => &['q', 'u'],
            Self::R => &['r'],
            Self::S => &['s'],
            Self::T => &['t'],
            Self::Th => &['t', 'h'],
            Self::Tr => &['t', 'r'],
            Self::V => &['v'],
            Self::X => &['x'],
        }
    }

    pub const fn pop_last(self) -> Self {
        match self {
            Self::None
            | Self::B
            | Self::C
            | Self::D
            | Self::Dd
            | Self::G
            | Self::H
            | Self::K
            | Self::L
            | Self::M
            | Self::N
            | Self::P
            | Self::Q
            | Self::R
            | Self::S
            | Self::T
            | Self::V
            | Self::X => Self::None,
            Self::Ch => Self::C,
            Self::Gh | Self::Gi => Self::G,
            Self::Kh => Self::K,
            Self::Ng | Self::Nh => Self::N,
            Self::Ngh => Self::Ng,
            Self::Ph => Self::P,
            Self::Qu => Self::Q,
            Self::Th | Self::Tr => Self::T,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum Medial {
    #[default]
    None,
    O,
    U,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum Nucleus {
    #[default]
    None,
    A,
    Aw,
    Aa,
    E,
    Ee,
    I,
    Y,
    O,
    Oo,
    Ow,
    // giữ nguyên cặp oo trong các từ mượn như xoong, boong, mooc
    DoubleO,
    U,
    Uw,
    Ia,
    // phân biệt ie/ye chưa thêm mũ với iê/yê để không tự biến đổi sớm từ tiếng anh
    IePlain,
    Ie,
    Ya,
    YePlain,
    Ye,
    Ua,
    Uo,
    UaHorn,
    UoHorn,
}

impl Nucleus {
    pub const fn has_diacritic(self) -> bool {
        matches!(
            self,
            Self::Aw
                | Self::Aa
                | Self::Ee
                | Self::Oo
                | Self::Ow
                | Self::Uw
                | Self::Ie
                | Self::Ye
                | Self::Uo
                | Self::UaHorn
                | Self::UoHorn
        )
    }

    pub const fn is_diphthong(self) -> bool {
        matches!(
            self,
            Self::DoubleO
                | Self::Ia
                | Self::IePlain
                | Self::Ie
                | Self::Ya
                | Self::YePlain
                | Self::Ye
                | Self::Ua
                | Self::Uo
                | Self::UaHorn
                | Self::UoHorn
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum FinalConsonant {
    #[default]
    None,
    M,
    N,
    Ng,
    Nh,
    P,
    T,
    C,
    Ch,
    // xếp bán nguyên âm cuối vào đây để nhận diện vần đóng khi định vị dấu thanh
    I,
    Y,
    O,
    U,
}

impl FinalConsonant {
    pub const fn is_stop(self) -> bool {
        matches!(self, Self::P | Self::T | Self::C | Self::Ch)
    }

    pub const fn as_lowercase_chars(self) -> &'static [char] {
        match self {
            Self::None => &[],
            Self::M => &['m'],
            Self::N => &['n'],
            Self::Ng => &['n', 'g'],
            Self::Nh => &['n', 'h'],
            Self::P => &['p'],
            Self::T => &['t'],
            Self::C => &['c'],
            Self::Ch => &['c', 'h'],
            Self::I => &['i'],
            Self::Y => &['y'],
            Self::O => &['o'],
            Self::U => &['u'],
        }
    }

    pub const fn pop_last(self) -> Self {
        match self {
            Self::None
            | Self::M
            | Self::N
            | Self::P
            | Self::T
            | Self::C
            | Self::I
            | Self::Y
            | Self::O
            | Self::U => Self::None,
            Self::Ng | Self::Nh => Self::N,
            Self::Ch => Self::C,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum ToneMark {
    #[default]
    Ngang = 0,
    Sac = 1,
    Huyen = 2,
    Hoi = 3,
    Nga = 4,
    Nang = 5,
}

// gắn cờ viết hoa theo từng thành phần âm vị để không lệch vị trí khi biến âm muộn
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ComponentCase {
    pub initial: [bool; 3],
    pub medial: bool,
    pub nucleus: [bool; 2],
    pub final_consonant: [bool; 2],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Syllable {
    pub initial: InitialConsonant,
    pub medial: Medial,
    pub nucleus: Nucleus,
    pub final_consonant: FinalConsonant,
    pub tone: ToneMark,
    pub case: ComponentCase,
}

impl Syllable {
    pub const fn is_empty(&self) -> bool {
        matches!(self.initial, InitialConsonant::None)
            && matches!(self.medial, Medial::None)
            && matches!(self.nucleus, Nucleus::None)
            && matches!(self.final_consonant, FinalConsonant::None)
    }

    pub const fn has_vowel(&self) -> bool {
        !matches!(self.nucleus, Nucleus::None)
            || !matches!(self.medial, Medial::None)
            || matches!(self.initial, InitialConsonant::Gi)
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

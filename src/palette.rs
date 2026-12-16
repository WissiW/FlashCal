//! Theme tokens and the 25 Outlook category presets (same values as FlashCal v1.3 OutlookCategoryPalette).

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color { pub r: f32, pub g: f32, pub b: f32, pub a: f32 }

impl Color {
    pub const fn hex(v: u32) -> Self {
        Color { r: ((v >> 16) & 0xFF) as f32 / 255.0, g: ((v >> 8) & 0xFF) as f32 / 255.0, b: (v & 0xFF) as f32 / 255.0, a: 1.0 }
    }
    pub const fn rgba(r: u8, g: u8, b: u8, a: f32) -> Self {
        Color { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a }
    }
    pub fn with_alpha(self, a: f32) -> Self { Color { a: self.a * a, ..self } }
    pub fn lerp(self, o: Color, t: f32) -> Self {
        Color { r: self.r + (o.r - self.r) * t, g: self.g + (o.g - self.g) * t, b: self.b + (o.b - self.b) * t, a: self.a + (o.a - self.a) * t }
    }
    /// CSS filter: brightness(k) approximation
    pub fn brighten(self, k: f32) -> Self {
        Color { r: (self.r * k).min(1.0), g: (self.g * k).min(1.0), b: (self.b * k).min(1.0), a: self.a }
    }
}

#[derive(Clone, Copy)]
pub struct EvColors { pub surface: Color, pub border: Color, pub accent: Color, pub text: Color, pub muted: Color }

type Raw = (&'static str, [u32; 5], [u32; 5]);
static PRESETS: &[Raw] = &[
    ("default", [0x1B3858, 0x2B5B8E, 0x4DA3FF, 0xEEF5FC, 0xB8D3F0], [0xEBF3FC, 0xBDD8F4, 0x0F6CBD, 0x13293F, 0x3B5B7A]),
    ("preset0", [0x4D2024, 0x7D343A, 0xF26B72, 0xFDEEEF, 0xE8B7BA], [0xFDECEF, 0xF4C2C7, 0xC4314B, 0x42131B, 0x7A3440]),
    ("preset1", [0x4D2C16, 0x844B24, 0xF48D44, 0xFDF2EA, 0xE9C3A8], [0xFDF1E8, 0xF4CBAF, 0xCA5010, 0x421E08, 0x7A4524]),
    ("preset2", [0x422D1E, 0x6F4C33, 0xC78E65, 0xFAF2EC, 0xD8BFB0], [0xF7EFEA, 0xE3C9B8, 0x8E562E, 0x382012, 0x6A4834]),
    ("preset3", [0x473B12, 0x7A641E, 0xE6BC3C, 0xFBF6E6, 0xDFD09D], [0xFCF7E3, 0xEBDC9B, 0x9A7400, 0x3D2F05, 0x6E5A1E]),
    ("preset4", [0x1B3E28, 0x2E6A44, 0x4EC978, 0xECF9F0, 0xB2DCBF], [0xEBF7EE, 0xBBE3C6, 0x107C10, 0x12381A, 0x35643F]),
    ("preset5", [0x153C40, 0x24666D, 0x3DC1CC, 0xEBF9FA, 0xAFDCE0], [0xE8F6F7, 0xB3DFE3, 0x038387, 0x0F3438, 0x2F6166]),
    ("preset6", [0x323D1B, 0x56692E, 0x99BA4D, 0xF4F8EA, 0xCAD8A9], [0xF2F6E8, 0xD3E0B2, 0x5A7317, 0x27330C, 0x4E5F27]),
    ("preset7", [0x1B3858, 0x2B5B8E, 0x4DA3FF, 0xEEF5FC, 0xB8D3F0], [0xEBF3FC, 0xBDD8F4, 0x0F6CBD, 0x13293F, 0x3B5B7A]),
    ("preset8", [0x372452, 0x5D3E8A, 0xA87BF2, 0xF3EEFC, 0xCEBBE9], [0xF3EEFB, 0xD6C2F2, 0x744DA9, 0x2C1847, 0x593E7D]),
    ("preset9", [0x4B1F36, 0x7E335A, 0xE86AA8, 0xFCEEF5, 0xE5B5CE], [0xFCEBF4, 0xF0BED8, 0xB4009E, 0x42112B, 0x783257]),
    ("preset10", [0x283542, 0x43596E, 0x7FA3C4, 0xEEF3F7, 0xBAC9D6], [0xEEF2F6, 0xC8D5E2, 0x4E6A85, 0x1E2B38, 0x485C6F]),
    ("preset11", [0x222B36, 0x3A495C, 0x6C89AB, 0xECF1F6, 0xB3C1D1], [0xEAEFF4, 0xBFCBD9, 0x3B4F66, 0x1A232E, 0x425366]),
    ("preset12", [0x323336, 0x54565B, 0x9A9DA3, 0xF1F2F3, 0xC2C4C8], [0xF1F2F3, 0xD2D4D8, 0x61646B, 0x24262A, 0x52555C]),
    ("preset13", [0x2A2B2E, 0x484A4F, 0x84878E, 0xECEEEF, 0xB9BBC0], [0xECEEEF, 0xC8CBCF, 0x4C4F55, 0x1F2124, 0x4A4D53]),
    ("preset14", [0x242426, 0x45454A, 0x7A7A82, 0xF2F2F4, 0xB8B8C0], [0xEAEAEF, 0xC4C4CC, 0x323130, 0x18181A, 0x48484D]),
    ("preset15", [0x471A1E, 0x732930, 0xD9535E, 0xFCECED, 0xE0B0B5], [0xFAE9EB, 0xEBB8BD, 0xA4262C, 0x3D1014, 0x702C32]),
    ("preset16", [0x472614, 0x783F21, 0xDE7B3A, 0xFCF0E8, 0xE0BC9F], [0xFAEEE6, 0xECC4A8, 0xA8430D, 0x3B1A08, 0x6E3F24]),
    ("preset17", [0x3A2518, 0x613E29, 0xB07B54, 0xF8F0EA, 0xD1B8A6], [0xF4ECE6, 0xDAC1AF, 0x734422, 0x301B0E, 0x5E3F2B]),
    ("preset18", [0x3F3411, 0x6B581C, 0xCFA832, 0xFAF5E4, 0xD8C996], [0xF9F3DF, 0xE4D392, 0x836200, 0x332704, 0x63511B]),
    ("preset19", [0x173623, 0x26593A, 0x3EAD65, 0xEAF7EE, 0xAED4BA], [0xE8F4EB, 0xB4DABF, 0x0B6A0B, 0x0F2F15, 0x2F5938]),
    ("preset20", [0x133338, 0x1F565E, 0x32A8B3, 0xE9F7F8, 0xAAD4D9], [0xE6F3F5, 0xADD7DC, 0x00696E, 0x0D2C30, 0x2A565C]),
    ("preset21", [0x2B3517, 0x495927, 0x85A342, 0xF2F6E8, 0xC2D1A1], [0xEFF3E5, 0xCBD8AA, 0x4B6113, 0x222B0A, 0x455422]),
    ("preset22", [0x182E4C, 0x274D7E, 0x4B8CE0, 0xECF3FB, 0xB2C9E8], [0xE8F0FA, 0xB6CEF0, 0x004E8C, 0x10233B, 0x345075]),
    ("preset23", [0x2E1D47, 0x4E3278, 0x9468DB, 0xF2ECFB, 0xC7B5E3], [0xF0EBF9, 0xCEB9EC, 0x5C2D91, 0x25143D, 0x4F3673]),
    ("preset24", [0x421A2F, 0x702B4F, 0xD45896, 0xFBEBF3, 0xDFB0C8], [0xFAE9F2, 0xEBB6D2, 0x881798, 0x3B0E26, 0x6D2B4E]),
];

pub fn event_colors(preset: Option<&str>, dark: bool) -> EvColors {
    let key = preset.unwrap_or("default");
    let raw = PRESETS.iter().find(|p| p.0.eq_ignore_ascii_case(key)).unwrap_or(&PRESETS[0]);
    let a = if dark { raw.1 } else { raw.2 };
    EvColors { surface: Color::hex(a[0]), border: Color::hex(a[1]), accent: Color::hex(a[2]), text: Color::hex(a[3]), muted: Color::hex(a[4]) }
}

pub fn preset_count() -> usize { PRESETS.len() - 1 }

/// Same tokens as styles.css :root (dark) and html[data-theme=light]
#[derive(Clone, Copy)]
pub struct Theme {
    pub dark: bool,
    pub bg: Color,
    pub surface: Color,
    pub surface_hover: Color,
    pub surface_active: Color,
    pub popover: Color,
    pub border: Color,
    pub border_strong: Color,
    pub grid_hour: Color,
    pub grid_half: Color,
    pub ink: Color,
    pub ink2: Color,
    pub muted: Color,
    pub accent: Color,
    pub accent_solid: Color,
    pub accent_solid_hover: Color,
    pub accent_soft: Color,
    pub seg_active: Color,
    pub now: Color,
    pub ok: Color,
    pub warn: Color,
    pub danger: Color,
    pub scrim: Color,
    pub shadow: Color,
}

pub fn theme(dark: bool) -> Theme {
    if dark {
        Theme {
            dark,
            bg: Color::hex(0x1C1C1F),
            surface: Color::hex(0x242428),
            surface_hover: Color::hex(0x2C2C31),
            surface_active: Color::hex(0x34343A),
            popover: Color::hex(0x27272C),
            border: Color::rgba(255, 255, 255, 0.085),
            border_strong: Color::rgba(255, 255, 255, 0.15),
            grid_hour: Color::rgba(255, 255, 255, 0.08),
            grid_half: Color::rgba(255, 255, 255, 0.038),
            ink: Color::hex(0xF3F4F6),
            ink2: Color::hex(0xB7BAC2),
            muted: Color::hex(0x848894),
            accent: Color::hex(0x4DA3FF),
            accent_solid: Color::hex(0x1A78D8),
            accent_solid_hover: Color::hex(0x2587EB),
            accent_soft: Color::rgba(77, 163, 255, 0.16),
            seg_active: Color::rgba(255, 255, 255, 0.14),
            now: Color::hex(0xF06277),
            ok: Color::hex(0x4EC978),
            warn: Color::hex(0xE6BC3C),
            danger: Color::hex(0xF26B72),
            scrim: Color::rgba(0, 0, 0, 0.44),
            shadow: Color::rgba(0, 0, 0, 0.45),
        }
    } else {
        Theme {
            dark,
            bg: Color::hex(0xF6F7F9),
            surface: Color::hex(0xFFFFFF),
            surface_hover: Color::hex(0xEEF0F4),
            surface_active: Color::hex(0xE4E7EE),
            popover: Color::hex(0xFFFFFF),
            border: Color::rgba(15, 23, 42, 0.09),
            border_strong: Color::rgba(15, 23, 42, 0.16),
            grid_hour: Color::rgba(15, 23, 42, 0.09),
            grid_half: Color::rgba(15, 23, 42, 0.045),
            ink: Color::hex(0x17191F),
            ink2: Color::hex(0x4B505D),
            muted: Color::hex(0x6C7282),
            accent: Color::hex(0x0F6CBD),
            accent_solid: Color::hex(0x0F6CBD),
            accent_solid_hover: Color::hex(0x115EA3),
            accent_soft: Color::rgba(15, 108, 189, 0.12),
            seg_active: Color::hex(0xCFD9EA),
            now: Color::hex(0xD83B56),
            ok: Color::hex(0x107C10),
            warn: Color::hex(0x9A7400),
            danger: Color::hex(0xC4314B),
            scrim: Color::rgba(15, 23, 42, 0.22),
            shadow: Color::rgba(15, 23, 42, 0.14),
        }
    }
}

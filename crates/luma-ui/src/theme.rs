//! Unified Fluent Design color tokens (Dark & Light) shared across LumaShell apps.

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rgba {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Rgba {
    pub const fn new(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    pub const fn from_u8(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self {
            r: r as f32 / 255.0,
            g: g as f32 / 255.0,
            b: b as f32 / 255.0,
            a: a as f32 / 255.0,
        }
    }

    #[inline]
    pub const fn with_alpha(self, a: f32) -> Self {
        Self { a, ..self }
    }

    #[inline]
    pub fn mul_alpha(self, factor: f32) -> Self {
        Self {
            a: (self.a * factor).clamp(0.0, 1.0),
            ..self
        }
    }

    #[inline]
    pub fn lerp(self, other: Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        Self {
            r: self.r + (other.r - self.r) * t,
            g: self.g + (other.g - self.g) * t,
            b: self.b + (other.b - self.b) * t,
            a: self.a + (other.a - self.a) * t,
        }
    }

    #[cfg(windows)]
    #[inline]
    pub fn to_d2d(self) -> windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
        windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
            r: self.r,
            g: self.g,
            b: self.b,
            a: self.a,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct LumaPalette {
    pub is_dark: bool,
    pub window_bg: Rgba,
    pub sidebar_bg: Rgba,
    pub card_bg: Rgba,
    pub card_hover: Rgba,
    pub card_border: Rgba,
    pub card_border_hover: Rgba,
    pub specular_top: Rgba,
    pub accent: Rgba,
    pub accent_hover: Rgba,
    pub accent_soft: Rgba,
    pub text_primary: Rgba,
    pub text_secondary: Rgba,
    pub text_muted: Rgba,
    pub text_on_accent: Rgba,
    pub success: Rgba,
    pub success_soft: Rgba,
    pub warning: Rgba,
    pub warning_soft: Rgba,
    pub danger: Rgba,
    pub danger_soft: Rgba,
    pub toggle_off_track: Rgba,
    pub toggle_thumb: Rgba,
    pub pill_bg: Rgba,
    pub divider: Rgba,
}

impl LumaPalette {
    const fn base_dark() -> Self {
        Self {
            is_dark: true,
            window_bg: Rgba::from_u8(20, 20, 22, 255),
            sidebar_bg: Rgba::from_u8(26, 26, 29, 255),
            card_bg: Rgba::from_u8(34, 34, 38, 255),
            card_hover: Rgba::from_u8(44, 44, 49, 255),
            card_border: Rgba::new(1.0, 1.0, 1.0, 0.04),
            card_border_hover: Rgba::new(1.0, 1.0, 1.0, 0.16),
            specular_top: Rgba::new(1.0, 1.0, 1.0, 0.08),
            accent: Rgba::from_u8(76, 156, 255, 255),
            accent_hover: Rgba::from_u8(125, 185, 255, 255),
            accent_soft: Rgba::new(0.298, 0.612, 1.0, 0.14),
            text_primary: Rgba::from_u8(245, 245, 247, 255),
            text_secondary: Rgba::from_u8(184, 184, 191, 255),
            text_muted: Rgba::from_u8(137, 137, 147, 255),
            text_on_accent: Rgba::from_u8(16, 16, 18, 255),
            success: Rgba::from_u8(74, 222, 128, 255),
            success_soft: Rgba::new(0.29, 0.87, 0.50, 0.16),
            warning: Rgba::from_u8(251, 191, 36, 255),
            warning_soft: Rgba::new(0.98, 0.75, 0.14, 0.16),
            danger: Rgba::from_u8(248, 113, 113, 255),
            danger_soft: Rgba::new(0.97, 0.44, 0.44, 0.18),
            toggle_off_track: Rgba::from_u8(68, 68, 76, 255),
            toggle_thumb: Rgba::from_u8(248, 250, 252, 255),
            pill_bg: Rgba::from_u8(29, 29, 33, 255),
            divider: Rgba::new(1.0, 1.0, 1.0, 0.07),
        }
    }

    const fn base_light() -> Self {
        Self {
            is_dark: false,
            window_bg: Rgba::from_u8(243, 243, 246, 255),
            sidebar_bg: Rgba::from_u8(239, 239, 242, 255),
            card_bg: Rgba::from_u8(250, 250, 252, 255),
            card_hover: Rgba::from_u8(244, 244, 247, 255),
            card_border: Rgba::new(0.06, 0.10, 0.18, 0.09),
            card_border_hover: Rgba::new(0.15, 0.45, 0.92, 0.38),
            specular_top: Rgba::new(1.0, 1.0, 1.0, 0.65),
            accent: Rgba::from_u8(37, 99, 235, 255),
            accent_hover: Rgba::from_u8(29, 78, 216, 255),
            accent_soft: Rgba::new(0.145, 0.388, 0.922, 0.13),
            text_primary: Rgba::from_u8(28, 28, 30, 255),
            text_secondary: Rgba::from_u8(83, 83, 91, 255),
            text_muted: Rgba::from_u8(122, 133, 152, 255),
            text_on_accent: Rgba::from_u8(255, 255, 255, 255),
            success: Rgba::from_u8(22, 163, 74, 255),
            success_soft: Rgba::new(0.086, 0.639, 0.290, 0.13),
            warning: Rgba::from_u8(217, 119, 6, 255),
            warning_soft: Rgba::new(0.85, 0.47, 0.02, 0.13),
            danger: Rgba::from_u8(220, 38, 38, 255),
            danger_soft: Rgba::new(0.862, 0.149, 0.149, 0.13),
            toggle_off_track: Rgba::from_u8(198, 206, 220, 255),
            toggle_thumb: Rgba::from_u8(255, 255, 255, 255),
            pill_bg: Rgba::from_u8(225, 225, 230, 255),
            divider: Rgba::new(0.06, 0.10, 0.18, 0.08),
        }
    }

    pub fn dark() -> Self {
        Self::base_dark().personalized(preference())
    }

    pub fn light() -> Self {
        Self::base_light().personalized(preference())
    }

    fn personalized(mut self, code: usize) -> Self {
        let tint = match surface_of(code) {
            1 => Rgba::from_u8(61, 123, 213, 255),
            2 => Rgba::from_u8(122, 84, 192, 255),
            3 => Rgba::from_u8(22, 136, 123, 255),
            4 => Rgba::from_u8(185, 103, 63, 255),
            _ => self.window_bg,
        };
        if surface_of(code) != 0 {
            for surface in [
                &mut self.window_bg,
                &mut self.sidebar_bg,
            ] {
                *surface = surface.lerp(
                    tint.with_alpha(surface.a),
                    if self.is_dark { 0.045 } else { 0.035 },
                );
            }
        }
        if code & CUSTOM != 0 {
            let accent = Rgba::from_u8((code >> 16) as u8, (code >> 8) as u8, code as u8, 255);
            self = self.with_accent(accent);
            let linear = |v:f32| if v<=0.04045 {v/12.92} else {((v+0.055)/1.055).powf(2.4)};
            let l = 0.2126*linear(accent.r)+0.7152*linear(accent.g)+0.0722*linear(accent.b);
            self.text_on_accent = if l > 0.179 { Rgba::new(0.,0.,0.,1.) } else { Rgba::new(1.,1.,1.,1.) };
        } else if let Some(&(_, mut accent)) = ACCENT_PRESETS.get((code & 255).wrapping_sub(1)) {
            if !self.is_dark {
                accent = accent.lerp(Rgba::new(0., 0., 0., 1.), 0.45);
            }
            self = self.with_accent(accent);
        }
        self
    }

    pub fn for_dark_mode(dark: bool) -> Self {
        if dark { Self::dark() } else { Self::light() }
    }

    pub fn selection_ink(&self)->Rgba{
        if self.is_dark && surface_index()>=2 { self.text_primary } else { self.accent }
    }

    pub fn with_accent(mut self, accent: Rgba) -> Self {
        let hover = accent.lerp(
            Rgba::new(1.0, 1.0, 1.0, 1.0),
            if self.is_dark { 0.18 } else { 0.0 },
        );
        self.accent = accent;
        self.accent_hover = hover;
        self.accent_soft = accent.with_alpha(if self.is_dark { 0.18 } else { 0.13 });
        self.card_border_hover = accent.with_alpha(0.42);
        self
    }
}

pub const SURFACES: [&str; 5] = ["原色", "海蓝", "暮紫", "松绿", "暖陶"];
pub const ACCENT_PRESETS: [(&str, Rgba); 15] = [
    ("冰蓝", Rgba::from_u8(76, 156, 255, 255)),
    ("极光紫", Rgba::from_u8(167, 139, 250, 255)),
    ("翠绿", Rgba::from_u8(52, 211, 153, 255)),
    ("琥珀", Rgba::from_u8(251, 191, 36, 255)),
    ("珊瑚红", Rgba::from_u8(251, 113, 133, 255)),
    ("晴空", Rgba::from_u8(56, 189, 248, 255)),
    ("靛蓝", Rgba::from_u8(139, 153, 255, 255)),
    ("兰紫", Rgba::from_u8(211, 143, 255, 255)),
    ("蔷薇", Rgba::from_u8(244, 134, 195, 255)),
    ("橘橙", Rgba::from_u8(251, 146, 60, 255)),
    ("湖青", Rgba::from_u8(34, 211, 238, 255)),
    ("薄荷", Rgba::from_u8(45, 212, 191, 255)),
    ("青柠", Rgba::from_u8(163, 215, 79, 255)),
    ("麦金", Rgba::from_u8(225, 190, 128, 255)),
    ("银灰", Rgba::from_u8(173, 185, 202, 255)),
];

use std::sync::{
    OnceLock,
    atomic::{AtomicUsize, Ordering},
};
static COLORS: OnceLock<AtomicUsize> = OnceLock::new();

// 保留旧预设编码，自定义模式使用高位标记、底色编号和 24 位原色。
const CUSTOM: usize = 1 << 31;
fn surface_of(code: usize) -> usize {
    if code & CUSTOM != 0 { (code >> 24) & 127 } else { code >> 8 }
}
fn decode_colors(data: &serde_json::Value) -> usize {
    let tint = data["surface_idx"]
        .as_u64()
        .filter(|v| *v < SURFACES.len() as u64)
        .unwrap_or(0);
    if let Some(rgb) = data["accent_rgb"].as_u64().filter(|v| *v <= 0xffffff) {
        return CUSTOM | ((tint as usize) << 24) | rgb as usize;
    }
    let accent = data["accent_idx"]
        .as_u64()
        .filter(|v| *v < ACCENT_PRESETS.len() as u64)
        .map_or(0, |v| v + 1);
    ((tint << 8) | accent) as usize
}

fn load_colors() -> usize {
    std::env::var_os("LOCALAPPDATA")
        .map(std::path::PathBuf::from)
        .and_then(|dir| std::fs::read(dir.join("LumaShell/luma-ui-tokens.json")).ok())
        .and_then(|raw| serde_json::from_slice(&raw).ok())
        .map_or(0, |data| decode_colors(&data))
}

fn preference() -> usize {
    COLORS
        .get_or_init(|| AtomicUsize::new(load_colors()))
        .load(Ordering::Relaxed)
}
pub fn surface_index() -> usize {
    surface_of(preference())
}
pub fn accent_index() -> Option<usize> {
    let code=preference();
    if code & CUSTOM != 0 { None } else { (code & 255).checked_sub(1) }
}
pub fn accent_rgb() -> Option<u32> {
    let code=preference();
    (code & CUSTOM != 0).then_some((code & 0xffffff) as u32)
}
pub fn custom_accent() -> bool {
    preference() & (CUSTOM | 255) != 0
}
pub fn reload_colors() {
    COLORS
        .get_or_init(|| AtomicUsize::new(0))
        .store(load_colors(), Ordering::Relaxed);
}

#[cfg(windows)]
pub fn colors_changed(msg: u32) -> bool {
    static EVENT: OnceLock<u32> = OnceLock::new();
    if msg < 0xc000
        || msg
            != *EVENT.get_or_init(|| unsafe {
                windows::Win32::UI::WindowsAndMessaging::RegisterWindowMessageW(windows::core::w!(
                    "LumaShell.ReloadColors"
                ))
            })
    {
        return false;
    }
    reload_colors();
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neutral_cards_keep_their_color_across_surfaces(){
        let base=LumaPalette::base_dark();
        for i in 1..=4 {
            let p=base.personalized(i<<8);
            assert_eq!(p.card_bg,base.card_bg);
            assert_eq!(p.pill_bg,base.pill_bg);
            assert_ne!(p.window_bg,base.window_bg);
            assert!((p.window_bg.r-base.window_bg.r).abs()<0.06);
        }
    }
    #[test]
    fn independent_surface_and_accent_preserve_semantics() {
        use super::*;
        assert_eq!(
            decode_colors(&serde_json::json!({"surface_idx":7,"accent_idx":-1})),
            0
        );
        for base in [LumaPalette::base_dark(), LumaPalette::base_light()] {
            let tinted = base.personalized(2 << 8);
            assert_ne!(base.window_bg, tinted.window_bg);
            assert_eq!(base.accent, tinted.accent);
            let styled = base.personalized((2 << 8) | 3);
            assert_eq!(styled.window_bg, tinted.window_bg);
            assert_ne!(styled.accent, tinted.accent);
            assert_eq!(styled.danger, base.danger);
            assert_eq!(styled.success, base.success);
        }
    }

    #[test]
    fn accent_presets_keep_indices_and_tint_interaction_colors() {
        for (idx, &(_, color)) in ACCENT_PRESETS.iter().enumerate() {
            let code = decode_colors(&serde_json::json!({"surface_idx": 3, "accent_idx": idx}));
            assert_eq!(code, (3 << 8) | (idx + 1));
            for base in [LumaPalette::base_dark(), LumaPalette::base_light()] {
                let p = base.personalized(code);
                let ink = if p.is_dark { color } else { color.lerp(Rgba::new(0.,0.,0.,1.), 0.45) };
                assert_eq!(p.accent, ink);
                assert_eq!(p.accent_soft.with_alpha(1.), ink);
                assert_eq!(p.card_border_hover.with_alpha(1.), ink);
                assert_eq!(p.warning, base.warning);
                assert_eq!(p.danger, base.danger);
                assert_eq!(p.success, base.success);
            }
        }
        assert_eq!(decode_colors(&serde_json::json!({"accent_idx": ACCENT_PRESETS.len()})), 0);
    }

    #[test]
    fn custom_rgb_roundtrips_both_modes_and_surface() {
        for rgb in [0u32,0xffffff,0x7b39a2,0x010001] {
            let code=decode_colors(&serde_json::json!({"surface_idx":4,"accent_idx":2,"accent_rgb":rgb}));
            assert_eq!(surface_of(code),4);
            for base in [LumaPalette::base_dark(),LumaPalette::base_light()] {
                let p=base.personalized(code);
                assert_eq!(p.accent,Rgba::from_u8((rgb>>16) as u8,(rgb>>8) as u8,rgb as u8,255));
                assert_ne!(p.accent,p.text_on_accent);
                assert_eq!(p.window_bg,base.personalized(4<<8).window_bg);
            }
        }
        assert_eq!(decode_colors(&serde_json::json!({"accent_rgb":16777216,"accent_idx":3})),4);
    }

    #[test]
    fn rgba_lerp_endpoints_and_mid() {
        let a = Rgba::new(0.0, 0.0, 0.0, 0.0);
        let b = Rgba::new(1.0, 0.5, 0.2, 1.0);
        let mid = a.lerp(b, 0.5);
        assert!((mid.r - 0.5).abs() < 0.001);
        assert!((mid.g - 0.25).abs() < 0.001);
        assert!((mid.a - 0.5).abs() < 0.001);
    }
}

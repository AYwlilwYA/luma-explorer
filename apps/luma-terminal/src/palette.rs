use luma_ui::Rgba;

#[cfg(test)]
pub(crate) const BACK: Rgba = Rgba::from_u8(15, 19, 27, 255);
pub(crate) const INK: Rgba = Rgba::from_u8(223, 230, 243, 255);
pub(crate) const MINT: Rgba = Rgba::from_u8(105, 224, 194, 255);

#[derive(Debug, Clone, Copy)]
pub(crate) struct Scheme {
    pub name: &'static str,
    pub ansi: [Rgba; 16],
    pub back: Rgba,
    pub ink: Rgba,
    pub cursor: Rgba,
    pub selection: Rgba,
}

const fn rgb(v: u32) -> Rgba {
    Rgba::from_u8((v >> 16) as u8, (v >> 8) as u8, v as u8, 255)
}

const fn scheme(
    name: &'static str,
    back: u32,
    ink: u32,
    cursor: u32,
    selection: u32,
    table: [u32; 16],
) -> Scheme {
    let mut ansi = [rgb(0); 16];
    let mut i = 0;
    while i < 16 {
        ansi[i] = rgb(table[i]);
        i += 1;
    }
    Scheme {
        name,
        ansi,
        back: rgb(back),
        ink: rgb(ink),
        cursor: rgb(cursor),
        selection: rgb(selection),
    }
}

#[rustfmt::skip]
pub(crate) const SCHEMES: &[Scheme] = &[
    scheme("Campbell", 0x0C0C0C, 0xCCCCCC, 0xFFFFFF, 0xFFFFFF, [
        0x0C0C0C, 0xC50F1F, 0x13A10E, 0xC19C00, 0x0037DA, 0x881798, 0x3A96DD, 0xCCCCCC,
        0x767676, 0xE74856, 0x16C60C, 0xF9F1A5, 0x3B78FF, 0xB4009E, 0x61D6D6, 0xF2F2F2,
    ]),
    scheme("One Half Dark", 0x282C34, 0xDCDFE4, 0xFFFFFF, 0xFFFFFF, [
        0x282C34, 0xE06C75, 0x98C379, 0xE5C07B, 0x61AFEF, 0xC678DD, 0x56B6C2, 0xDCDFE4,
        0x5A6374, 0xE06C75, 0x98C379, 0xE5C07B, 0x61AFEF, 0xC678DD, 0x56B6C2, 0xDCDFE4,
    ]),
    scheme("One Half Light", 0xFAFAFA, 0x383A42, 0x4F525D, 0x383A42, [
        0x383A42, 0xE45649, 0x50A14F, 0xC18301, 0x0184BC, 0xA626A4, 0x0997B3, 0xFAFAFA,
        0x4F525D, 0xDF6C75, 0x98C379, 0xE4C07A, 0x61AFEF, 0xC577DD, 0x56B5C1, 0xFFFFFF,
    ]),
    scheme("Tango Dark", 0x000000, 0xD3D7CF, 0xFFFFFF, 0xFFFFFF, [
        0x000000, 0xCC0000, 0x4E9A06, 0xC4A000, 0x3465A4, 0x75507B, 0x06989A, 0xD3D7CF,
        0x555753, 0xEF2929, 0x8AE234, 0xFCE94F, 0x729FCF, 0xAD7FA8, 0x34E2E2, 0xEEEEEC,
    ]),
    scheme("Tango Light", 0xFFFFFF, 0x555753, 0x000000, 0x141414, [
        0x000000, 0xCC0000, 0x4E9A06, 0xC4A000, 0x3465A4, 0x75507B, 0x06989A, 0xD3D7CF,
        0x555753, 0xEF2929, 0x8AE234, 0xFCE94F, 0x729FCF, 0xAD7FA8, 0x34E2E2, 0xEEEEEC,
    ]),
    scheme("Solarized Dark", 0x002B36, 0x839496, 0xFFFFFF, 0xFFFFFF, [
        0x002B36, 0xDC322F, 0x859900, 0xB58900, 0x268BD2, 0xD33682, 0x2AA198, 0xEEE8D5,
        0x073642, 0xCB4B16, 0x586E75, 0x657B83, 0x839496, 0x6C71C4, 0x93A1A1, 0xFDF6E3,
    ]),
    scheme("Solarized Light", 0xFDF6E3, 0x657B83, 0x002B36, 0x2C4D57, [
        0x002B36, 0xDC322F, 0x859900, 0xB58900, 0x268BD2, 0xD33682, 0x2AA198, 0xEEE8D5,
        0x073642, 0xCB4B16, 0x586E75, 0x657B83, 0x839496, 0x6C71C4, 0x93A1A1, 0xFDF6E3,
    ]),
    scheme("Campbell Powershell", 0x012456, 0xCCCCCC, 0xFFFFFF, 0xFFFFFF, [
        0x0C0C0C, 0xC50F1F, 0x13A10E, 0xC19C00, 0x0037DA, 0x881798, 0x3A96DD, 0xCCCCCC,
        0x767676, 0xE74856, 0x16C60C, 0xF9F1A5, 0x3B78FF, 0xB4009E, 0x61D6D6, 0xF2F2F2,
    ]),
    scheme("Vintage", 0x000000, 0xC0C0C0, 0xFFFFFF, 0xFFFFFF, [
        0x000000, 0x800000, 0x008000, 0x808000, 0x000080, 0x800080, 0x008080, 0xC0C0C0,
        0x808080, 0xFF0000, 0x00FF00, 0xFFFF00, 0x0000FF, 0xFF00FF, 0x00FFFF, 0xFFFFFF,
    ]),
    scheme("Dark+", 0x1E1E1E, 0xCCCCCC, 0x808080, 0xFFFFFF, [
        0x000000, 0xCD3131, 0x0DBC79, 0xE5E510, 0x2472C8, 0xBC3FBC, 0x11A8CD, 0xE5E5E5,
        0x666666, 0xF14C4C, 0x23D18B, 0xF5F543, 0x3B8EEA, 0xD670D6, 0x29B8DB, 0xE5E5E5,
    ]),
    scheme("VSCode Dark Modern", 0x1F1F1F, 0xCCCCCC, 0xFFFFFF, 0x264F78, [
        0x000000, 0xCD3131, 0x0DBC79, 0xE5E510, 0x2472C8, 0xBC3FBC, 0x11A8CD, 0xE5E5E5,
        0x666666, 0xF14C4C, 0x23D18B, 0xF5F543, 0x3B8EEA, 0xD670D6, 0x29B8DB, 0xE5E5E5,
    ]),
    scheme("VSCode Light Modern", 0xFFFFFF, 0x3B3B3B, 0x000000, 0xADD6FF, [
        0x000000, 0xCD3131, 0x00BC00, 0x949800, 0x0451A5, 0xBC05BC, 0x0598BC, 0x555555,
        0x666666, 0xCD3131, 0x14CE14, 0xB5BA00, 0x0451A5, 0xBC05BC, 0x0598BC, 0xA5A5A5,
    ]),
    scheme("Dimidium", 0x141414, 0xBAB7B6, 0x37E57B, 0x8DB8E5, [
        0x000000, 0xCF494C, 0x60B442, 0xDB9C11, 0x0575D8, 0xAF5ED2, 0x1DB6BB, 0xBAB7B6,
        0x817E7E, 0xFF643B, 0x37E57B, 0xFCCD1A, 0x688DFD, 0xED6FE9, 0x32E0FB, 0xDEE3E4,
    ]),
    scheme("Ottosson", 0x000000, 0xBEBEBE, 0xFFFFFF, 0x92A4FD, [
        0x000000, 0xBE2C21, 0x3FAE3A, 0xBE9A4A, 0x204DBE, 0xBB54BE, 0x00A7B2, 0xBEBEBE,
        0x808080, 0xFF3E30, 0x58EA51, 0xFFC944, 0x2F6AFF, 0xFC74FF, 0x00E1F0, 0xFFFFFF,
    ]),
    scheme("CGA", 0x000000, 0xAAAAAA, 0x00AA00, 0xFFFFFF, [
        0x000000, 0xAA0000, 0x00AA00, 0xAA5500, 0x0000AA, 0xAA00AA, 0x00AAAA, 0xAAAAAA,
        0x555555, 0xFF5555, 0x55FF55, 0xFFFF55, 0x5555FF, 0xFF55FF, 0x55FFFF, 0xFFFFFF,
    ]),
    scheme("IBM 5153", 0x000000, 0xAAAAAA, 0x00AA00, 0xFFFFFF, [
        0x000000, 0xAA0000, 0x00AA00, 0xC47E00, 0x0000AA, 0xAA00AA, 0x00AAAA, 0xAAAAAA,
        0x555555, 0xFF5555, 0x55FF55, 0xFFFF55, 0x5555FF, 0xFF55FF, 0x55FFFF, 0xFFFFFF,
    ]),
    scheme("Luma", 0x0F131B, 0xDFE6F3, 0x69E0C2, 0x355F8B, [
        0x212733, 0xFA7079, 0x64D595, 0xF2C46B, 0x71A2F9, 0xC992F3, 0x4FCBDC, 0xD0D8E5,
        0x68748B, 0xFF9498, 0x8FE9AF, 0xFEDD8C, 0x96C0FF, 0xE3B6FB, 0x8BE8F0, 0xFEFEFE,
    ]),
];

#[derive(Clone, Copy)]
pub(crate) struct Style {
    pub scheme: &'static Scheme,
    pub selection_ink: Rgba,
    bright_bold: bool,
}

thread_local! {
    static ACTIVE: std::cell::Cell<Style> = const { std::cell::Cell::new(Style {
        scheme: &SCHEMES[0],
        selection_ink: rgb(0),
        bright_bold: true,
    }) };
}

// 同步当前界面线程的绘制与终端颜色查询。
pub(crate) fn apply(index: usize, bright: bool) {
    let scheme = SCHEMES.get(index).unwrap_or(&SCHEMES[0]);
    let bg = scheme.selection;
    let lightness = bg.r * 0.2126 + bg.g * 0.7152 + bg.b * 0.0722;
    ACTIVE.set(Style {
        scheme,
        selection_ink: if lightness < 0.5 {
            rgb(0xFFFFFF)
        } else {
            rgb(0)
        },
        bright_bold: bright,
    });
    tracing::debug!(scheme = scheme.name, bright, "终端配色已应用");
}

pub(crate) fn active() -> Style {
    ACTIVE.get()
}

impl Style {
    pub fn foreground(self, cell: &vt100::Cell) -> Rgba {
        match cell.fgcolor() {
            vt100::Color::Idx(i @ 0..=7) if self.bright_bold && cell.bold() => {
                self.scheme.ansi[usize::from(i) + 8]
            }
            fg => self.scheme.color(fg, self.scheme.ink),
        }
    }
}

impl Scheme {
    pub fn color(&self, value: vt100::Color, default: Rgba) -> Rgba {
        let (r, g, b) = match value {
            vt100::Color::Default => return default,
            vt100::Color::Rgb(r, g, b) => (r, g, b),
            vt100::Color::Idx(i @ 0..=15) => return self.ansi[usize::from(i)],
            vt100::Color::Idx(i @ 16..=231) => {
                let n = i - 16;
                let c = |v: u8| if v == 0 { 0 } else { 55 + 40 * v };
                (c(n / 36), c((n / 6) % 6), c(n % 6))
            }
            vt100::Color::Idx(i) => {
                let v = 8 + 10 * (i - 232);
                (v, v, v)
            }
        };
        Rgba::from_u8(r, g, b, 255)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn campbell_is_the_default_and_invalid_index_fallback() {
        apply(usize::MAX, true);
        let s = active().scheme;
        assert_eq!(s.name, "Campbell");
        assert_eq!(
            (s.back, s.ink, s.cursor, s.selection),
            (rgb(0x0C0C0C), rgb(0xCCCCCC), rgb(0xFFFFFF), rgb(0xFFFFFF))
        );
        assert_eq!(
            s.ansi,
            [
                0x0C0C0C, 0xC50F1F, 0x13A10E, 0xC19C00, 0x0037DA, 0x881798, 0x3A96DD, 0xCCCCCC,
                0x767676, 0xE74856, 0x16C60C, 0xF9F1A5, 0x3B78FF, 0xB4009E, 0x61D6D6, 0xF2F2F2,
            ]
            .map(rgb)
        );
    }

    #[test]
    fn extended_colors_are_independent_of_scheme() {
        for (i, s) in SCHEMES.iter().enumerate() {
            apply(i, true);
            assert_eq!(active().scheme.name, s.name);
            assert_ne!(active().selection_ink, s.selection);
            assert_ne!(s.back, s.ink);
            assert_ne!(s.cursor, s.back);
            for (id, hex) in [
                (16, 0),
                (21, 0x0000FF),
                (22, 0x005F00),
                (67, 0x5F87AF),
                (231, 0xFFFFFF),
                (232, 0x080808),
                (255, 0xEEEEEE),
            ] {
                assert_eq!(s.color(vt100::Color::Idx(id), s.ink), rgb(hex));
            }
            assert_eq!(s.color(vt100::Color::Rgb(99, 33, 0), s.ink), rgb(0x632100));
        }
        apply(0, true);
    }
}

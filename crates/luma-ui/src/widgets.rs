//! Reusable Apple HIG × Fluent Design geometry & Direct2D1/DirectWrite widget primitives.
//!
//! Includes hardware-accelerated **Cursor-Proximity Reveal Border Glow**
//! (`ID2D1RadialGradientBrush` centered at the live cursor) across all buttons, cards,
//! list rows, segmented controls, checkboxes, radios, steppers, inputs, and popups.

/// 统一的鼠标邻近打光默认参数。
pub const DEFAULT_REVEAL_RADIUS: f32 = 140.0;
pub const DEFAULT_REVEAL_INTENSITY: f32 = 0.95;
pub const REVEAL_RADIUS_MIN: f32 = 40.0;
pub const REVEAL_RADIUS_MAX: f32 = 260.0;
pub const REVEAL_INTENSITY_MAX: f32 = 1.2;
const REVEAL_BORDER_GAIN: f32 = 0.58;
const REVEAL_BORDER_OPACITY_MAX: f32 = 0.72;
const REVEAL_FILL_RADIUS_SCALE: f32 = 0.9;
const REVEAL_FILL_OPACITY: f32 = 0.45;
const REVEAL_STROKE_WIDTH: f32 = 1.35;
const BORDERLESS_HOVER_BASE: f32 = 0.68;
const BORDERLESS_HOVER_GAIN: f32 = 0.2;

/// Device-independent pixel (DIP) rectangle with clean hit-testing helpers.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[cfg(any(windows, test))]
fn checkbox_geometry(rect: RectF) -> (RectF, f32) {
    let side = rect.w.min(rect.h).max(0.);
    let stroke = 1.3_f32.min(side);
    (RectF::new(rect.x + (rect.w-side+stroke)*0.5, rect.y + (rect.h-side+stroke)*0.5,
        side - stroke, side - stroke), stroke)
}

#[test]
fn checkbox_outer_edges_match_the_supplied_square_at_all_sizes() {
    for size in [14., 16., 18., 19., 22.] {
        let (r, stroke) = checkbox_geometry(RectF::new(3., 4., size, size));
        assert!((r.x - stroke/2. - 3.).abs() < 0.001);
        assert!((r.bottom() + stroke/2. - 4. - size).abs() < 0.001);
        assert_eq!(r.w, r.h);
    }
}

impl RectF {
    #[inline]
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    #[inline]
    pub fn right(self) -> f32 {
        self.x + self.w
    }

    #[inline]
    pub fn bottom(self) -> f32 {
        self.y + self.h
    }

    #[inline]
    pub fn contains(self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }

    /// Shortest Euclidean distance from point `(px, py)` to this rectangle (`0.0` if inside).
    #[inline]
    pub fn distance_to_point(self, px: f32, py: f32) -> f32 {
        let dx = if px < self.x {
            self.x - px
        } else if px > self.x + self.w {
            px - (self.x + self.w)
        } else {
            0.0
        };
        let dy = if py < self.y {
            self.y - py
        } else if py > self.y + self.h {
            py - (self.y + self.h)
        } else {
            0.0
        };
        (dx * dx + dy * dy).sqrt()
    }

    #[inline]
    pub fn inset(self, dx: f32, dy: f32) -> Self {
        Self {
            x: self.x + dx,
            y: self.y + dy,
            w: (self.w - dx * 2.0).max(0.0),
            h: (self.h - dy * 2.0).max(0.0),
        }
    }

    #[inline]
    pub fn translate(self, dx: f32, dy: f32) -> Self {
        Self {
            x: self.x + dx,
            y: self.y + dy,
            w: self.w,
            h: self.h,
        }
    }

    #[inline]
    pub fn lerp(self, other: Self, t: f32) -> Self {
        Self {
            x: self.x + (other.x - self.x) * t,
            y: self.y + (other.y - self.y) * t,
            w: self.w + (other.w - self.w) * t,
            h: self.h + (other.h - self.h) * t,
        }
    }

    #[cfg(windows)]
    #[inline]
    pub fn to_d2d(self) -> windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F {
        windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F {
            left: self.x,
            top: self.y,
            right: self.x + self.w,
            bottom: self.y + self.h,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonTone {
    Primary,
    Secondary,
    Tinted,
    Danger,
    Ghost,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BannerTone {
    Info,
    Success,
    Warning,
    Danger,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextStyle {
    Title,
    Heading,
    Body,
    BodyBold,
    Caption,
    Badge,
}

#[cfg(windows)]
pub mod d2d {
    use super::{
        BORDERLESS_HOVER_BASE, BORDERLESS_HOVER_GAIN, BannerTone, ButtonTone,
        DEFAULT_REVEAL_INTENSITY, DEFAULT_REVEAL_RADIUS, REVEAL_BORDER_GAIN,
        REVEAL_BORDER_OPACITY_MAX, REVEAL_FILL_OPACITY, REVEAL_FILL_RADIUS_SCALE,
        REVEAL_INTENSITY_MAX, REVEAL_RADIUS_MAX, REVEAL_RADIUS_MIN, REVEAL_STROKE_WIDTH, RectF,
        TextStyle,
    };
    use crate::motion::{ClickEffectStyle, ClickRipple, ParticleBurst, RippleLayer, RipplePool, SlideIndicator, area_opacity_factor, current_motion_budget};
    use crate::text_input::TextFieldState;
    use crate::theme::{LumaPalette, Rgba};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Direct2D::Common::{
        D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_GRADIENT_STOP,
        D2D1_PIXEL_FORMAT,
    };
    use windows::Win32::Graphics::Direct2D::{
        D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE,
        D2D1_EXTEND_MODE_CLAMP, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_GAMMA_2_2,
        D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_PRESENT_OPTIONS_NONE,
        D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES, D2D1_RENDER_TARGET_PROPERTIES,
        D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_ROUNDED_RECT, D2D1CreateFactory, ID2D1Factory,
        D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_LAYER_OPTIONS_NONE, D2D1_LAYER_PARAMETERS,
        ID2D1Bitmap, ID2D1Geometry, ID2D1HwndRenderTarget, ID2D1Layer, ID2D1RadialGradientBrush,
        ID2D1RenderTarget, ID2D1SolidColorBrush,
    };
    use windows::Win32::Graphics::DirectWrite::{
        DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
        DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
        DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
        DWRITE_PARAGRAPH_ALIGNMENT_NEAR, DWRITE_TEXT_ALIGNMENT_CENTER,
        DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_WORD_WRAPPING_NO_WRAP, DWriteCreateFactory,
        IDWriteFactory, IDWriteTextFormat,
    };
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
    use windows::core::{Interface, PCWSTR, w};

    /// Shared Direct2D1 + DirectWrite surface & Apple HIG × Fluent Reveal widget painter.
    pub struct LumaCanvas {
        pub factory: ID2D1Factory,
        pub dwrite: IDWriteFactory,
        pub target: ID2D1RenderTarget,
        pub hwnd_target: Option<ID2D1HwndRenderTarget>,
        pub brush: ID2D1SolidColorBrush,
        pub reveal_border_dark: Option<ID2D1RadialGradientBrush>,
        pub reveal_border_light: Option<ID2D1RadialGradientBrush>,
        pub reveal_fill_dark: Option<ID2D1RadialGradientBrush>,
        pub reveal_fill_light: Option<ID2D1RadialGradientBrush>,
        pub ripple_dark: Option<ID2D1RadialGradientBrush>,
        pub ripple_light: Option<ID2D1RadialGradientBrush>,
        pub water_fill_brush: Option<ID2D1RadialGradientBrush>,
        pub water_soft_brush: Option<ID2D1RadialGradientBrush>,
        pub(crate) dock_light: std::cell::RefCell<Option<([f32; 3], ID2D1RadialGradientBrush)>>,
        pub clip_layer: Option<ID2D1Layer>,
        pub cursor_pos: Option<(f32, f32)>,
        pub reveal_radius: f32,
        pub reveal_intensity: f32,
        pub fmt_title: IDWriteTextFormat,
        pub fmt_heading: IDWriteTextFormat,
        pub fmt_body: IDWriteTextFormat,
        pub fmt_body_bold: IDWriteTextFormat,
        pub fmt_caption: IDWriteTextFormat,
        pub(crate) type_layouts: std::cell::RefCell<crate::type_layout::TypeLayouts>,
        pub fmt_badge: IDWriteTextFormat,
        pub icon_cache: std::cell::RefCell<std::collections::HashMap<String, Option<ID2D1Bitmap>>>,
        pub pending_icons: std::cell::RefCell<std::collections::HashSet<String>>,
    }

    type DecodedShellIcon = Option<(u32, u32, Vec<u8>)>;

    struct AsyncIconWorker {
        tx: std::sync::mpsc::Sender<(String, String)>,
        completed: std::sync::Arc<std::sync::Mutex<Vec<(String, DecodedShellIcon)>>>,
        in_flight: std::sync::Arc<std::sync::Mutex<std::collections::HashSet<String>>>,
    }

    fn async_icon_worker() -> &'static AsyncIconWorker {
        static WORKER: std::sync::OnceLock<AsyncIconWorker> = std::sync::OnceLock::new();
        WORKER.get_or_init(|| {
            let (tx, rx) = std::sync::mpsc::channel::<(String, String)>();
            let completed = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
            let in_flight = std::sync::Arc::new(std::sync::Mutex::new(std::collections::HashSet::new()));
            let completed_bg = std::sync::Arc::clone(&completed);
            let in_flight_bg = std::sync::Arc::clone(&in_flight);
            let _ = std::thread::Builder::new()
                .name("luma-icon-loader".into())
                .spawn(move || {
                    while let Ok((key, path)) = rx.recv() {
                        let decoded = extract_shell_icon_bgra(&path);
                        if let Ok(mut guard) = completed_bg.lock() {
                            guard.push((key.clone(), decoded));
                        }
                        if let Ok(mut guard) = in_flight_bg.lock() {
                            guard.remove(&key);
                        }
                    }
                });
            AsyncIconWorker {
                tx,
                completed,
                in_flight,
            }
        })
    }

    fn enqueue_async_shell_icon(key: String, path: String) {
        let worker = async_icon_worker();
        let should_send = worker
            .in_flight
            .lock()
            .map(|mut g| g.insert(key.clone()))
            .unwrap_or(false);
        if should_send {
            let _ = worker.tx.send((key, path));
        }
    }

    fn drain_ready_shell_icons() -> Vec<(String, DecodedShellIcon)> {
        let worker = async_icon_worker();
        worker
            .completed
            .lock()
            .map(|mut g| std::mem::take(&mut *g))
            .unwrap_or_default()
    }

    fn extract_shell_icon_bgra(path: &str) -> DecodedShellIcon {
        use windows::Win32::Graphics::Gdi::*;
        use windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES;
        use windows::Win32::UI::Shell::{SHFILEINFOW, SHGFI_ICON, SHGFI_SMALLICON, SHGetFileInfoW};
        use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, ICONINFO};

        let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
        let mut sfi = SHFILEINFOW::default();
        let ok = unsafe {
            SHGetFileInfoW(
                PCWSTR(wide.as_ptr()),
                FILE_FLAGS_AND_ATTRIBUTES(0),
                Some(&mut sfi),
                std::mem::size_of::<SHFILEINFOW>() as u32,
                SHGFI_ICON | SHGFI_SMALLICON,
            )
        };
        if ok == 0 || sfi.hIcon.is_invalid() {
            return None;
        }
        let hicon = sfi.hIcon;
        let mut ii = ICONINFO::default();
        let got = unsafe { GetIconInfo(hicon, &mut ii) }.is_ok();
        let _ = unsafe { DestroyIcon(hicon) };
        if !got {
            return None;
        }

        let res = (|| -> DecodedShellIcon {
            let hbm = if !ii.hbmColor.is_invalid() {
                ii.hbmColor
            } else {
                return None;
            };
            let mut bm = BITMAP::default();
            let got_obj = unsafe {
                GetObjectW(
                    hbm.into(),
                    std::mem::size_of::<BITMAP>() as i32,
                    Some((&raw mut bm).cast()),
                )
            };
            if got_obj == 0 || bm.bmWidth <= 0 || bm.bmHeight <= 0 {
                return None;
            }
            let w = bm.bmWidth as u32;
            let h = bm.bmHeight as u32;
            let mut bmi = BITMAPINFO::default();
            bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            bmi.bmiHeader.biWidth = w as i32;
            bmi.bmiHeader.biHeight = -(h as i32); // top-down
            bmi.bmiHeader.biPlanes = 1;
            bmi.bmiHeader.biBitCount = 32;
            bmi.bmiHeader.biCompression = BI_RGB.0;

            let mut pixels = vec![0u8; (w as usize) * (h as usize) * 4];
            let hdc = unsafe { GetDC(None) };
            if hdc.is_invalid() {
                return None;
            }
            let lines = unsafe {
                GetDIBits(
                    hdc,
                    hbm,
                    0,
                    h,
                    Some(pixels.as_mut_ptr().cast()),
                    &mut bmi,
                    DIB_RGB_COLORS,
                )
            };
            let _ = unsafe { ReleaseDC(None, hdc) };
            if lines == 0 {
                return None;
            }

            let any_alpha = pixels.chunks_exact(4).any(|px| px[3] != 0);
            if !any_alpha {
                for px in pixels.chunks_exact_mut(4) {
                    if px[0] != 0 || px[1] != 0 || px[2] != 0 {
                        px[3] = 255;
                    }
                }
            } else {
                for px in pixels.chunks_exact_mut(4) {
                    let a = px[3] as u16;
                    px[0] = ((px[0] as u16 * a) / 255) as u8;
                    px[1] = ((px[1] as u16 * a) / 255) as u8;
                    px[2] = ((px[2] as u16 * a) / 255) as u8;
                }
            }
            Some((w, h, pixels))
        })();

        unsafe {
            if !ii.hbmColor.is_invalid() {
                let _ = DeleteObject(ii.hbmColor.into());
            }
            if !ii.hbmMask.is_invalid() {
                let _ = DeleteObject(ii.hbmMask.into());
            }
        }
        res
    }

    fn make_text_format(
        dwrite: &IDWriteFactory,
        size: f32,
        weight: windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT,
        centered: bool,
    ) -> windows::core::Result<IDWriteTextFormat> {
        unsafe {
            let fmt = dwrite.CreateTextFormat(
                w!("Microsoft YaHei UI"),
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("zh-CN"),
            )?;
            let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            let _ = fmt.SetParagraphAlignment(if centered {
                DWRITE_PARAGRAPH_ALIGNMENT_CENTER
            } else {
                DWRITE_PARAGRAPH_ALIGNMENT_NEAR
            });
            let _ = fmt.SetTextAlignment(if centered {
                DWRITE_TEXT_ALIGNMENT_CENTER
            } else {
                DWRITE_TEXT_ALIGNMENT_LEADING
            });
            Ok(fmt)
        }
    }

    fn make_radial_brush(
        target: &ID2D1RenderTarget,
        stops: &[D2D1_GRADIENT_STOP],
    ) -> Option<ID2D1RadialGradientBrush> {
        unsafe {
            let zero = D2D1_ELLIPSE::default().point;
            let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                center: zero,
                gradientOriginOffset: zero,
                radiusX: 120.0,
                radiusY: 120.0,
            };
            let sc = target
                .CreateGradientStopCollection(stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
                .ok()?;
            target.CreateRadialGradientBrush(&props, None, &sc).ok()
        }
    }

    #[cfg(test)]
    mod feedback_tests {
        use super::*;

        #[test]
        fn file_reveal_respects_active_layer_and_pointer_leave() {
            let cursor = LumaCanvas::file_cursor;
            assert_eq!(cursor((0., 0.), true), Some((0., 0.)));
            assert_eq!(cursor((41., 22.), false), None);
            assert_eq!(cursor((-1., -1.), true), None);
            assert_eq!(cursor((1., f32::NAN), true), None);
        }

        #[test]
        fn borderless_edge_fades_to_zero_outside_radius() {
            let gain = LumaCanvas::borderless_gain;
            assert_eq!(gain(120., 120., 1.), 0.);
            assert_eq!(gain(125., 120., 0.), 0.);
            assert!(gain(0., 120., 1.) > gain(0., 120., 0.));
            assert!(gain(5., 120., 0.) > gain(70., 120., 0.));
            assert!(gain(70., 120., 0.) > 0.);
        }

        #[test]
        fn pending_ring_tracks_stretched_thumb_and_respects_reduced_motion() {
            let r = RectF::new(15., 24., 44., 24.);
            for stretch in [0., 3., 7., 30.] {
                for phase in [-0.05, 0., 0.5, 1., 1.05] {
                    let thumb = LumaCanvas::toggle_thumb_rect(r, phase, stretch);
                    assert!(thumb.x >= r.x && thumb.right() <= r.right());
                    assert!(thumb.h * 0.28 + 0.825 < thumb.h * 0.5);
                }
            }
            let angle = LumaCanvas::pending_angle;
            assert_eq!(angle(0., true), angle(1., true));
            assert_ne!(angle(0.25, true), angle(0.75, true));
            assert_eq!(angle(0.25, false), angle(0.75, false));
            assert!(angle(f32::NAN, true).is_finite());
        }
    }

    impl LumaCanvas {
        pub fn new(hwnd: HWND, width_px: u32, height_px: u32, dpi: f32) -> windows::core::Result<Self> {
            unsafe {
                let factory: ID2D1Factory =
                    D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
                let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
                let rt_props = D2D1_RENDER_TARGET_PROPERTIES {
                    r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: dpi.max(96.0),
                    dpiY: dpi.max(96.0),
                    ..Default::default()
                };
                let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
                    hwnd,
                    pixelSize: D2D_SIZE_U {
                        width: width_px.max(1),
                        height: height_px.max(1),
                    },
                    presentOptions: D2D1_PRESENT_OPTIONS_NONE,
                };
                let hwnd_rt = factory.CreateHwndRenderTarget(&rt_props, &hwnd_props)?;
                let target: ID2D1RenderTarget = hwnd_rt.cast()?;
                Self::from_render_target_inner(factory, dwrite, target, Some(hwnd_rt))
            }
        }

        /// Creates a `LumaCanvas` bound to an existing Direct2D render target (such as a shared
        /// DirectComposition `ID2D1DeviceContext`), enabling full `luma-ui` widget rendering onto
        /// per-pixel transparent hardware surfaces with zero extra render targets.
        pub fn from_render_target(
            factory: ID2D1Factory,
            dwrite: IDWriteFactory,
            target: ID2D1RenderTarget,
        ) -> windows::core::Result<Self> {
            Self::from_render_target_inner(factory, dwrite, target, None)
        }

        // 只在画布创建或强调色变化后重建底缘光源。
        pub fn draw_dock_uplight(&self, body: RectF, radius: f32, slot: RectF, accent: Rgba,
            active: f32, hover: f32, presence: f32) {
            let a = active.clamp(0., 1.);
            let h = hover.clamp(0., 1.);
            let peak = (a * 0.36 + h * 0.24 - a * h * 0.12) * presence.clamp(0., 1.);
            if peak <= 0.004 || slot.w <= 0. || body.w <= 2. || body.h <= 2. { return; }
            let key = [accent.r, accent.g, accent.b];
            let mut cache = self.dock_light.borrow_mut();
            if cache.as_ref().is_none_or(|(old, _)| *old != key) {
                let stops = [(0., 1.), (0.28, 0.62), (0.58, 0.24), (0.84, 0.05), (1., 0.)]
                    .map(|(position, a)| D2D1_GRADIENT_STOP { position,
                        color: D2D1_COLOR_F { r: key[0], g: key[1], b: key[2], a } });
                *cache = make_radial_brush(&self.target, &stops).map(|brush| (key, brush));
            }
            let Some((_, brush)) = cache.as_ref() else { return };
            let clip = body.inset(0.5, 0.5);
            let rr = D2D1_ROUNDED_RECT { rect: clip.to_d2d(), radiusX: radius, radiusY: radius };
            let mut center = D2D1_ELLIPSE::default().point;
            center.X = slot.x + slot.w * 0.5;
            center.Y = clip.bottom();
            unsafe {
                brush.SetCenter(center);
                brush.SetRadiusX((slot.w * (0.76 + 0.18 * h)).max(24.));
                brush.SetRadiusY((clip.h * (0.86 + 0.14 * h)).max(26.));
                brush.SetOpacity(peak);
                self.target.FillRoundedRectangle(&rr, brush);
                brush.SetRadiusX((slot.w * (0.48 + 0.16 * h)).max(14.));
                brush.SetRadiusY(3.5);
                brush.SetOpacity(peak * 1.15);
                self.target.FillRoundedRectangle(&rr, brush);
            }
        }

        // 在当前绘制目标上创建相同的轮廓与内光画刷。
        pub(crate) fn reveal_brushes(target: &ID2D1RenderTarget, dark: bool)
            -> (Option<ID2D1RadialGradientBrush>, Option<ID2D1RadialGradientBrush>)
        {
            let border = make_radial_brush(target, if dark {
                &[
                    D2D1_GRADIENT_STOP { position: 0.0, color: D2D1_COLOR_F { r: 0.94, g: 0.97, b: 1.0, a: 0.72 } },
                    D2D1_GRADIENT_STOP { position: 0.55, color: D2D1_COLOR_F { r: 0.72, g: 0.85, b: 1.0, a: 0.30 } },
                    D2D1_GRADIENT_STOP { position: 1.0, color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.0 } },
                ]
            } else {
                &[
                    D2D1_GRADIENT_STOP { position: 0.0, color: D2D1_COLOR_F { r: 0.14, g: 0.39, b: 0.92, a: 0.58 } },
                    D2D1_GRADIENT_STOP { position: 0.55, color: D2D1_COLOR_F { r: 0.22, g: 0.48, b: 0.96, a: 0.22 } },
                    D2D1_GRADIENT_STOP { position: 1.0, color: D2D1_COLOR_F { r: 0.22, g: 0.48, b: 0.96, a: 0.0 } },
                ]
            });
            let fill = make_radial_brush(target, if dark {
                &[
                    D2D1_GRADIENT_STOP { position: 0.0, color: D2D1_COLOR_F { r: 0.88, g: 0.94, b: 1.0, a: 0.12 } },
                    D2D1_GRADIENT_STOP { position: 0.65, color: D2D1_COLOR_F { r: 0.75, g: 0.88, b: 1.0, a: 0.04 } },
                    D2D1_GRADIENT_STOP { position: 1.0, color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.0 } },
                ]
            } else {
                &[
                    D2D1_GRADIENT_STOP { position: 0.0, color: D2D1_COLOR_F { r: 0.15, g: 0.40, b: 0.95, a: 0.09 } },
                    D2D1_GRADIENT_STOP { position: 0.65, color: D2D1_COLOR_F { r: 0.15, g: 0.40, b: 0.95, a: 0.03 } },
                    D2D1_GRADIENT_STOP { position: 1.0, color: D2D1_COLOR_F { r: 0.15, g: 0.40, b: 0.95, a: 0.0 } },
                ]
            });
            (border, fill)
        }

        fn from_render_target_inner(
            factory: ID2D1Factory,
            dwrite: IDWriteFactory,
            target: ID2D1RenderTarget,
            hwnd_target: Option<ID2D1HwndRenderTarget>,
        ) -> windows::core::Result<Self> {
            unsafe {
                target.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                let brush = target.CreateSolidColorBrush(&Rgba::new(1.0, 1.0, 1.0, 1.0).to_d2d(), None)?;

                let (reveal_border_dark, reveal_fill_dark) = Self::reveal_brushes(&target, true);
                let (reveal_border_light, reveal_fill_light) = Self::reveal_brushes(&target, false);

                // Soft liquid-light feathered radial brushes for click ripples (no harsh Material 1.0 hard edge)
                let ripple_dark = make_radial_brush(
                    &target,
                    &[
                        D2D1_GRADIENT_STOP { position: 0.0, color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.28 } },
                        D2D1_GRADIENT_STOP { position: 0.52, color: D2D1_COLOR_F { r: 0.94, g: 0.97, b: 1.0, a: 0.58 } },
                        D2D1_GRADIENT_STOP { position: 0.80, color: D2D1_COLOR_F { r: 0.90, g: 0.95, b: 1.0, a: 0.22 } },
                        D2D1_GRADIENT_STOP { position: 1.0, color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.0 } },
                    ],
                );
                let ripple_light = make_radial_brush(
                    &target,
                    &[
                        D2D1_GRADIENT_STOP { position: 0.0, color: D2D1_COLOR_F { r: 0.16, g: 0.22, b: 0.34, a: 0.14 } },
                        D2D1_GRADIENT_STOP { position: 0.52, color: D2D1_COLOR_F { r: 0.16, g: 0.22, b: 0.34, a: 0.32 } },
                        D2D1_GRADIENT_STOP { position: 0.80, color: D2D1_COLOR_F { r: 0.16, g: 0.22, b: 0.34, a: 0.12 } },
                        D2D1_GRADIENT_STOP { position: 1.0, color: D2D1_COLOR_F { r: 0.16, g: 0.22, b: 0.34, a: 0.0 } },
                    ],
                );
                // Pure-white feathered liquid water-fill radial brush (uniform white core + soft water edge)
                let water_fill_brush = make_radial_brush(
                    &target,
                    &[
                        D2D1_GRADIENT_STOP { position: 0.0, color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 1.0 } },
                        D2D1_GRADIENT_STOP { position: 0.72, color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.96 } },
                        D2D1_GRADIENT_STOP { position: 0.88, color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.55 } },
                        D2D1_GRADIENT_STOP { position: 0.96, color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.16 } },
                        D2D1_GRADIENT_STOP { position: 1.0, color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.0 } },
                    ],
                );
                // Extra-soft wide-feathered white ink mist brush
                let water_soft_brush = make_radial_brush(
                    &target,
                    &[
                        D2D1_GRADIENT_STOP { position: 0.0, color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 1.0 } },
                        D2D1_GRADIENT_STOP { position: 0.48, color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.82 } },
                        D2D1_GRADIENT_STOP { position: 0.78, color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.34 } },
                        D2D1_GRADIENT_STOP { position: 1.0, color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.0 } },
                    ],
                );
                let clip_layer = target.CreateLayer(None).ok();

                Ok(Self {
                    fmt_title: make_text_format(&dwrite, 22.0, DWRITE_FONT_WEIGHT_BOLD, false)?,
                    fmt_heading: make_text_format(&dwrite, 14.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, false)?,
                    fmt_body: make_text_format(&dwrite, 13.0, DWRITE_FONT_WEIGHT_NORMAL, false)?,
                    fmt_body_bold: make_text_format(&dwrite, 13.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, false)?,
                    type_layouts: Default::default(),
                    fmt_caption: make_text_format(&dwrite, 11.5, DWRITE_FONT_WEIGHT_NORMAL, false)?,
                    fmt_badge: make_text_format(&dwrite, 11.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, true)?,
                    factory,
                    dwrite,
                    target,
                    hwnd_target,
                    brush,
                    reveal_border_dark,
                    reveal_border_light,
                    reveal_fill_dark,
                    reveal_fill_light,
                    ripple_dark,
                    ripple_light,
                    water_fill_brush,
                    water_soft_brush,
                    dock_light: std::cell::RefCell::new(None),
                    clip_layer,
                    cursor_pos: None,
                    reveal_radius: DEFAULT_REVEAL_RADIUS,
                    reveal_intensity: DEFAULT_REVEAL_INTENSITY,
                    icon_cache: std::cell::RefCell::new(std::collections::HashMap::new()),
                    pending_icons: std::cell::RefCell::new(std::collections::HashSet::new()),
                })
            }
        }

        /// Updates live cursor coordinates & proximity reveal parameters for this frame.
        pub fn set_reveal(&mut self, cursor: Option<(f32, f32)>, radius: f32, intensity: f32) {
            self.cursor_pos = cursor;
            self.reveal_radius = radius.clamp(REVEAL_RADIUS_MIN, REVEAL_RADIUS_MAX);
            self.reveal_intensity = intensity.clamp(0.0, REVEAL_INTENSITY_MAX);
        }

        /// 使用统一默认值设置本帧邻近光源；关闭动效或指针不可用时熄灭。
        pub fn set_proximity_reveal(&mut self, cursor: Option<(f32, f32)>) {
            let live = if current_motion_budget().allows_reveal_highlight {
                cursor.filter(|(x, y)| x.is_finite() && y.is_finite() && *x >= 0. && *y >= 0.)
            } else {
                None
            };
            self.set_reveal(
                live,
                DEFAULT_REVEAL_RADIUS,
                if live.is_some() { DEFAULT_REVEAL_INTENSITY } else { 0.0 },
            );
        }

        pub fn resize(&self, width_px: u32, height_px: u32, dpi: f32) {
            unsafe {
                self.target.SetDpi(dpi.max(96.0), dpi.max(96.0));
                if let Some(ht) = &self.hwnd_target {
                    let _ = ht.Resize(&D2D_SIZE_U {
                        width: width_px.max(1),
                        height: height_px.max(1),
                    });
                }
            }
        }


        /// Creates a Direct2D bitmap from premultiplied BGRA8 pixel data.
        pub fn create_bitmap_from_bgra(&self, width: u32, height: u32, bgra: &[u8]) -> Option<ID2D1Bitmap> {
            if width == 0 || height == 0 || bgra.len() < (width as usize * height as usize * 4) {
                return None;
            }
            let props = windows::Win32::Graphics::Direct2D::D2D1_BITMAP_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
            };
            unsafe {
                self.target
                    .CreateBitmap(
                        D2D_SIZE_U { width, height },
                        Some(bgra.as_ptr().cast()),
                        width * 4,
                        &props,
                    )
                    .ok()
            }
        }

        /// Non-blocking native Windows shell/executable icon draw.
        /// Cache hits draw immediately; cache misses enqueue background extraction
        /// on a dedicated worker thread and return `false` so callers draw a crisp
        /// vector placeholder on frame 1 without ever blocking `WM_PAINT`.
        pub fn draw_file_icon(&self, path: &str, dst: RectF, alpha: f32) -> bool {
            if path.is_empty() || alpha <= 0.01 {
                return false;
            }
            // Opportunistically drain any icons already decoded by the background worker.
            let _ = self.poll_ready_icons();
            let key = path.to_ascii_lowercase();
            {
                let cache = self.icon_cache.borrow();
                if let Some(entry) = cache.get(&key) {
                    if let Some(bmp) = entry {
                        self.draw_bitmap(bmp, dst, alpha);
                        return true;
                    }
                    return false;
                }
            }
            let mut pending = self.pending_icons.borrow_mut();
            if pending.insert(key.clone()) {
                enqueue_async_shell_icon(key, path.to_string());
            }
            false
        }

        /// Uploads decoded BGRA icons produced by the background shell icon worker
        /// into this canvas's Direct2D bitmap cache. Returns `true` if at least one
        /// icon finished and the window should repaint.
        pub fn poll_ready_icons(&self) -> bool {
            let ready = drain_ready_shell_icons();
            if ready.is_empty() {
                return false;
            }
            let mut cache = self.icon_cache.borrow_mut();
            let mut pending = self.pending_icons.borrow_mut();
            if cache.len() >= 512 {
                cache.clear();
            }
            let mut changed = false;
            for (key, decoded) in ready {
                pending.remove(&key);
                let bmp = decoded.and_then(|(w, h, pixels)| self.create_bitmap_from_bgra(w, h, &pixels));
                cache.insert(key, bmp);
                changed = true;
            }
            changed
        }

        /// Returns `true` while any requested shell icon is still decoding in the background.
        pub fn has_pending_icons(&self) -> bool {
            !self.pending_icons.borrow().is_empty()
        }

        /// Draws a Direct2D bitmap into `dst` with linear interpolation and `alpha`.
        pub fn draw_bitmap(&self, bmp: &ID2D1Bitmap, dst: RectF, alpha: f32) {
            if alpha <= 0.01 {
                return;
            }
            unsafe {
                let r = dst.to_d2d();
                self.target.DrawBitmap(
                    bmp,
                    Some(&r),
                    alpha.clamp(0.0, 1.0),
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    None,
                );
            }
        }

        #[inline]
        pub fn begin_draw(&self, clear: Rgba) {
            unsafe {
                self.target.BeginDraw();
                self.target.Clear(Some(&clear.to_d2d()));
            }
        }

        #[inline]
        pub fn end_draw(&self) -> windows::core::Result<()> {
            unsafe { self.target.EndDraw(None, None) }
        }

        #[inline]
        pub fn push_clip(&self, rect: RectF) {
            unsafe {
                self.target.PushAxisAlignedClip(&rect.to_d2d(), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            }
        }

        #[inline]
        pub fn pop_clip(&self) {
            unsafe {
                self.target.PopAxisAlignedClip();
            }
        }

        #[inline]
        pub fn set_translation(&self, dx: f32, dy: f32) {
            let mut m = D2D1_LAYER_PARAMETERS::default().maskTransform;
            m.M11 = 1.0;
            m.M22 = 1.0;
            m.M31 = dx;
            m.M32 = dy;
            unsafe {
                self.target.SetTransform(&m);
            }
        }

        #[inline]
        pub fn with_press(&self,r:RectF,press:f32,paint:impl FnOnce()){
            let t=press.clamp(0.,1.);
            if t<=0.001 || crate::motion::effective_motion_level()==0 {paint();return}
            let mut saved=D2D1_LAYER_PARAMETERS::default().maskTransform;
            unsafe{self.target.GetTransform(&mut saved);}
            let mut m=saved;
            let k=1.-0.024*t;
            let x=(r.x+r.w*0.5)*(1.-k);
            let y=(r.y+r.h*0.5)*(1.-k);
            m.M31+=x*saved.M11+y*saved.M21;
            m.M32+=x*saved.M12+y*saved.M22;
            m.M11*=k;m.M12*=k;m.M21*=k;m.M22*=k;
            unsafe{self.target.SetTransform(&m);}
            paint();
            unsafe{self.target.SetTransform(&saved);}
        }

        pub fn reset_transform(&self) {
            self.set_translation(0.0, 0.0);
        }

        #[inline]
        pub fn fill_rect(&self, rect: RectF, color: Rgba) {
            if color.a <= 0.002 {
                return;
            }
            unsafe {
                self.brush.SetColor(&color.to_d2d());
                self.target.FillRectangle(&rect.to_d2d(), &self.brush);
            }
        }

        #[inline]
        pub fn fill_rounded(&self, rect: RectF, radius: f32, color: Rgba) {
            if color.a <= 0.002 {
                return;
            }
            unsafe {
                self.brush.SetColor(&color.to_d2d());
                let rr = D2D1_ROUNDED_RECT {
                    rect: rect.to_d2d(),
                    radiusX: radius,
                    radiusY: radius,
                };
                self.target.FillRoundedRectangle(&rr, &self.brush);
            }
        }

        #[inline]
        pub fn stroke_rounded(&self, rect: RectF, radius: f32, width: f32, color: Rgba) {
            if color.a <= 0.002 {
                return;
            }
            unsafe {
                self.brush.SetColor(&color.to_d2d());
                let rr = D2D1_ROUNDED_RECT {
                    rect: rect.to_d2d(),
                    radiusX: radius,
                    radiusY: radius,
                };
                self.target.DrawRoundedRectangle(&rr, &self.brush, width, None);
            }
        }

        #[inline]
        pub fn draw_line(&self, x0: f32, y0: f32, x1: f32, y1: f32, width: f32, color: Rgba) {
            if color.a <= 0.002 {
                return;
            }
            unsafe {
                self.brush.SetColor(&color.to_d2d());
                let mut p0 = D2D1_ELLIPSE::default().point;
                p0.X = x0;
                p0.Y = y0;
                let mut p1 = D2D1_ELLIPSE::default().point;
                p1.X = x1;
                p1.Y = y1;
                self.target.DrawLine(p0, p1, &self.brush, width, None);
            }
        }

        /// Draws a crisp rotatable vector chevron (`angle_rad = 0` points right `>`, `PI/2` points down `v`).
        pub fn draw_chevron(&self, cx: f32, cy: f32, size: f32, angle_rad: f32, width: f32, color: Rgba) {
            let (s, c) = angle_rad.sin_cos();
            let rot = |lx: f32, ly: f32| (cx + lx * c - ly * s, cy + lx * s + ly * c);
            let half = size * 0.5;
            let (x0, y0) = rot(-half * 0.55, -half);
            let (x1, y1) = rot(half * 0.55, 0.0);
            let (x2, y2) = rot(-half * 0.55, half);
            self.draw_line(x0, y0, x1, y1, width, color);
            self.draw_line(x1, y1, x2, y2, width, color);
        }

        /// Draws a crisp vector magnifying glass icon (replaces emoji).
        pub fn draw_search_icon(&self, cx: f32, cy: f32, radius: f32, color: Rgba) {
            if color.a <= 0.002 {
                return;
            }
            unsafe {
                self.brush.SetColor(&color.to_d2d());
                let mut pt = D2D1_ELLIPSE::default().point;
                pt.X = cx - 1.2;
                pt.Y = cy - 1.2;
                let ell = D2D1_ELLIPSE { point: pt, radiusX: radius, radiusY: radius };
                self.target.DrawEllipse(&ell, &self.brush, 1.5, None);
            }
            let d = radius * 0.72;
            self.draw_line(cx - 1.2 + d, cy - 1.2 + d, cx + radius + 2.4, cy + radius + 2.4, 1.7, color);
        }

        /// Draws a crisp vector `×` close icon.
        pub fn draw_luma_icon(&self, icon: crate::icons::LumaIcon, cx: f32, cy: f32, size: f32, color: Rgba) {
            crate::icons::d2d::draw_icon(&self.target, &self.brush, icon, cx, cy, size, color);
        }

        pub fn draw_close_icon(&self, cx: f32, cy: f32, half: f32, color: Rgba) {
            self.draw_line(cx - half, cy - half, cx + half, cy + half, 1.5, color);
            self.draw_line(cx + half, cy - half, cx - half, cy + half, 1.5, color);
        }

        /// Measures exact horizontal caret offset in DIPs for `char_idx` in `text` via DirectWrite.
        pub fn measure_text_x(&self, text: &str, char_idx: usize) -> f32 {
            let prefix: String = text.chars().take(char_idx).collect();
            self.measure_text_width(&prefix, TextStyle::Body)
        }

        // 按绘制时的字体和字重测量单行文字的实际宽度。
        pub fn measure_text_width(&self, text: &str, style: TextStyle) -> f32 {
            if text.is_empty() {
                return 0.;
            }
            let format = match style {
                TextStyle::Title => &self.fmt_title,
                TextStyle::Heading => &self.fmt_heading,
                TextStyle::Body => &self.fmt_body,
                TextStyle::BodyBold => &self.fmt_body_bold,
                TextStyle::Caption => &self.fmt_caption,
                TextStyle::Badge => &self.fmt_badge,
            };
            let wide: Vec<u16> = text.encode_utf16().collect();
            unsafe {
                if let Ok(layout) = self.dwrite.CreateTextLayout(&wide, format, 16384., 48.) {
                    let mut metrics = windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_METRICS::default();
                    if layout.GetMetrics(&mut metrics).is_ok() {
                        return metrics.widthIncludingTrailingWhitespace;
                    }
                }
                let em = format.GetFontSize();
                text.chars().map(|ch| if ch.is_ascii() { em * 0.57 } else { em }).sum()
            }
        }

        /// Maps a local X offset (DIPs) inside a single-line text field to the nearest `char` index.
        pub fn hit_test_text_char(&self, text: &str, local_x: f32) -> usize {
            if local_x <= 0.0 || text.is_empty() {
                return 0;
            }
            let total = text.chars().count();
            let mut best = total;
            let mut best_dist = f32::MAX;
            for i in 0..=total {
                let x = self.measure_text_x(text, i);
                let d = (x - local_x).abs();
                if d < best_dist {
                    best_dist = d;
                    best = i;
                }
            }
            best
        }

        /// Draws hardware-accelerated **Cursor-Proximity Reveal Border Glow** (and subtle inner
        /// illumination) around `rect` whenever the cursor is within `self.reveal_radius`.
        pub fn draw_proximity_reveal(
            &self,
            rect: RectF,
            corner_radius: f32,
            palette: &LumaPalette,
            alpha: f32,
            include_fill: bool,
        ) {
            self.paint_reveal(rect,corner_radius,palette,alpha,include_fill,self.reveal_radius,self.reveal_intensity);
        }

        pub fn draw_row_reveal(&self,rect:RectF,corner_radius:f32,palette:&LumaPalette,alpha:f32,include_fill:bool){
            self.paint_reveal(rect,corner_radius,palette,alpha,include_fill,self.reveal_radius.min(82.),self.reveal_intensity.min(0.50));
        }

        fn paint_reveal(&self,rect:RectF,corner_radius:f32,palette:&LumaPalette,alpha:f32,include_fill:bool,radius:f32,intensity:f32){
            if !current_motion_budget().allows_reveal_highlight || intensity <= 0.01 {
                return;
            }
            let Some((cx, cy)) = self.cursor_pos else {
                return;
            };
            let dist = rect.distance_to_point(cx, cy);
            if dist >= radius {
                return;
            }
            let rr = D2D1_ROUNDED_RECT {
                rect: rect.to_d2d(),
                radiusX: corner_radius,
                radiusY: corner_radius,
            };
            let mut center = D2D1_ELLIPSE::default().point;
            center.X = cx;
            center.Y = cy;
            let op = (intensity * alpha * REVEAL_BORDER_GAIN)
                .clamp(0.0, REVEAL_BORDER_OPACITY_MAX);

            unsafe {
                if include_fill {
                    let fill_b = if palette.is_dark {
                        self.reveal_fill_dark.as_ref()
                    } else {
                        self.reveal_fill_light.as_ref()
                    };
                    if let Some(fb) = fill_b {
                        fb.SetCenter(center);
                        fb.SetRadiusX(radius * REVEAL_FILL_RADIUS_SCALE);
                        fb.SetRadiusY(radius * REVEAL_FILL_RADIUS_SCALE);
                        fb.SetOpacity(op * REVEAL_FILL_OPACITY);
                        self.target.FillRoundedRectangle(&rr, fb);
                    }
                }
                let border_b = if palette.is_dark {
                    self.reveal_border_dark.as_ref()
                } else {
                    self.reveal_border_light.as_ref()
                };
                if let Some(bb) = border_b {
                    bb.SetCenter(center);
                    bb.SetRadiusX(radius);
                    bb.SetRadiusY(radius);
                    bb.SetOpacity(op);
                    self.target.DrawRoundedRectangle(&rr, bb, REVEAL_STROKE_WIDTH, None);
                }
            }
        }

        pub fn fit_label<'a>(&self, text: &'a str, width: f32, style: TextStyle) -> std::borrow::Cow<'a,str> {
            if self.measure_text_width(text, style) <= width { return text.into(); }
            if self.measure_text_width("…", style) > width {return "".into();}
            let mut range = (0, text.chars().count());
            while range.0 < range.1 {
                let mid = (range.0 + range.1 + 1) / 2;
                let mut candidate: String = text.chars().take(mid).collect();
                candidate.push('…');
                if self.measure_text_width(&candidate, style) <= width {range.0=mid;} else {range.1=mid-1;}
            }
            let mut out:String=text.chars().take(range.0).collect();
            out.push('…');
            out.into()
        }

        pub fn draw_text(&self, text: &str, rect: RectF, style: TextStyle, color: Rgba) {
            if color.a <= 0.002 || text.is_empty() {
                return;
            }
            let fmt = match style {
                TextStyle::Title => &self.fmt_title,
                TextStyle::Heading => &self.fmt_heading,
                TextStyle::Body => &self.fmt_body,
                TextStyle::BodyBold => &self.fmt_body_bold,
                TextStyle::Caption => &self.fmt_caption,
                TextStyle::Badge => &self.fmt_badge,
            };
            let wide: Vec<u16> = text.encode_utf16().collect();
            unsafe {
                self.brush.SetColor(&color.to_d2d());
                self.target.DrawText(
                    &wide,
                    fmt,
                    &rect.to_d2d(),
                    &self.brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
        }

        /// Draws left-aligned text vertically centered inside `rect`.
        pub fn draw_text_vcenter(&self, text: &str, rect: RectF, style: TextStyle, color: Rgba) {
            if color.a <= 0.002 || text.is_empty() {
                return;
            }
            let fmt = match style {
                TextStyle::Title => &self.fmt_title,
                TextStyle::Heading => &self.fmt_heading,
                TextStyle::Body => &self.fmt_body,
                TextStyle::BodyBold => &self.fmt_body_bold,
                TextStyle::Caption => &self.fmt_caption,
                TextStyle::Badge => &self.fmt_badge,
            };
            let wide: Vec<u16> = text.encode_utf16().collect();
            unsafe {
                let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
                self.brush.SetColor(&color.to_d2d());
                self.target.DrawText(
                    &wide,
                    fmt,
                    &rect.to_d2d(),
                    &self.brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
                if !matches!(style, TextStyle::Badge) {
                    let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
                }
            }
        }

        pub fn draw_text_centered(&self, text: &str, rect: RectF, style: TextStyle, color: Rgba) {
            if color.a <= 0.002 || text.is_empty() {
                return;
            }
            let fmt = match style {
                TextStyle::Badge => &self.fmt_badge,
                _ => {
                    unsafe {
                        let _ = self.fmt_body_bold.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
                        let _ = self.fmt_body_bold.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
                    }
                    &self.fmt_body_bold
                }
            };
            let wide: Vec<u16> = text.encode_utf16().collect();
            unsafe {
                self.brush.SetColor(&color.to_d2d());
                self.target.DrawText(
                    &wide,
                    fmt,
                    &rect.to_d2d(),
                    &self.brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
                if !matches!(style, TextStyle::Badge) {
                    let _ = self.fmt_body_bold.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
                    let _ = self.fmt_body_bold.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
                }
            }
        }

        /// Draws a Fluent card with smooth hover glow, press micro-inset, specular highlight & proximity reveal border.
        pub fn draw_card(
            &self,
            rect: RectF,
            palette: &LumaPalette,
            hover: f32,
            press: f32,
            alpha: f32,
        ) {
            self.draw_card_rounded(rect, 10.0, palette, hover, press, alpha);
        }

        pub fn draw_card_rounded(
            &self,
            rect: RectF,
            radius: f32,
            palette: &LumaPalette,
            hover: f32,
            press: f32,
            alpha: f32,
        ) {
            let r = rect;
            let bg = palette.card_bg.lerp(palette.card_hover, hover).lerp(Rgba::new(0.,0.,0.,1.),0.075*press).mul_alpha(alpha);
            let border = palette.card_border.lerp(palette.card_border_hover, hover).mul_alpha(alpha);
            self.fill_rounded(r, radius, bg);
            self.stroke_rounded(r, radius, 1.0, border);
            let pad = (radius + 2.0).min(r.w * 0.4);
            let spec = RectF::new(r.x + pad, r.y + 0.75, (r.w - pad * 2.0).max(0.0), 1.0);
            self.fill_rect(spec, palette.specular_top.mul_alpha(alpha));
            self.draw_proximity_reveal(r, radius, palette, alpha, false);
        }

        /// Draws a Fluent/Apple button with smooth hover/press feedback + proximity reveal border glow.
        pub fn draw_button(
            &self,
            rect: RectF,
            label: &str,
            tone: ButtonTone,
            palette: &LumaPalette,
            hover: f32,
            press: f32,
            alpha: f32,
        ) {
            self.draw_button_rounded(rect, 7.0, label, tone, palette, hover, press, alpha);
        }

        /// 面包屑按按钮实际字体量字，过长时保留前缀并显式省略。
        pub fn breadcrumb_label(&self, label: &str, limit: f32) -> (String, f32) {
            let room = (limit - 16.).max(24.);
            let measure = |s: &str| self.measure_text_width(s, TextStyle::BodyBold).ceil();
            let width = measure(label);
            if width <= room {
                return (label.to_owned(), width.max(24.) + 16.);
            }
            let cuts: Vec<_> = label.char_indices().map(|(i, _)| i).collect();
            let n = cuts.partition_point(|&i| measure(&format!("{}…", &label[..i])) <= room);
            let end = cuts[n.saturating_sub(1)];
            (format!("{}…", &label[..end]), room + 16.)
        }

        pub fn draw_button_rounded(
            &self,
            rect: RectF,
            radius: f32,
            label: &str,
            tone: ButtonTone,
            palette: &LumaPalette,
            hover: f32,
            press: f32,
            alpha: f32,
        ) {
            let r=rect;
            self.with_press(r,if matches!(tone,ButtonTone::Ghost){0.}else{press},||{
            let (bg, border, fg) = match tone {
                ButtonTone::Primary => (
                    palette.accent.lerp(palette.accent_hover, hover),
                    palette.accent.with_alpha(0.0),
                    palette.text_on_accent,
                ),
                ButtonTone::Secondary => (
                    palette.card_bg.lerp(palette.card_hover, 0.35 + hover * 0.65),
                    palette.card_border.lerp(palette.card_border_hover, hover),
                    palette.text_primary,
                ),
                ButtonTone::Tinted => (
                    palette.accent_soft.lerp(palette.accent, hover * 0.25),
                    palette.accent.with_alpha(0.26 + hover * 0.28),
                    palette.accent,
                ),
                ButtonTone::Danger => (
                    palette.danger_soft.lerp(palette.danger, hover * 0.35),
                    palette.danger.with_alpha(0.35 + hover * 0.35),
                    palette.danger,
                ),
                ButtonTone::Ghost => (
                    palette.accent_soft.mul_alpha(hover),
                    palette.card_border.with_alpha(0.0),
                    palette.text_secondary.lerp(palette.text_primary, hover),
                ),
            };
            self.fill_rounded(r, radius, bg.mul_alpha(alpha));
            if press>0.001{self.fill_rounded(r,radius,Rgba::new(0.,0.,0.,0.09*alpha*press));}
            if border.a > 0.002 {
                self.stroke_rounded(r, radius, 1.0, border.mul_alpha(alpha));
            }
            self.draw_proximity_reveal(r, radius, palette, alpha, true);
            self.draw_text_centered(label, r, TextStyle::BodyBold, fg.mul_alpha(alpha*(1.-0.18*press)));
            });
        }

        /// Draws an **Animated Segmented Control** with a spring-gliding active pill (`SlideIndicator`)
        /// + velocity-driven stretch + proximity reveal border glow on each segment.
        pub fn draw_segmented_control(
            &self,
            rect: RectF,
            radius: f32,
            labels: &[&str],
            active_idx: usize,
            indicator: &SlideIndicator,
            palette: &LumaPalette,
            alpha: f32,
        ) -> Vec<RectF> {
            let count = labels.len().max(1);
            let outer_rad = radius + 2.0;
            let pad = 3.0;
            let inner_rad = (outer_rad - pad).max(3.0);

            self.fill_rounded(rect, outer_rad, palette.pill_bg.mul_alpha(alpha));
            self.stroke_rounded(rect, outer_rad, 1.0, palette.card_border.mul_alpha(alpha));

            let seg_w = (rect.w - pad * 2.0) / count as f32;
            let seg_h = (rect.h - pad * 2.0).max(16.0);

            // Subtle dividers between adjacent inactive segments (faded out next to the active pill)
            for i in 1..count {
                let sep_x = rect.x + pad + i as f32 * seg_w;
                let dist_to_active = (indicator.pos.value - i as f32 + 0.5).abs();
                let sep_a = ((dist_to_active - 0.65) * 1.4).clamp(0.0, 1.0) * 0.55 * alpha;
                if sep_a > 0.02 {
                    self.draw_line(
                        sep_x,
                        rect.y + pad + 6.0,
                        sep_x,
                        rect.bottom() - pad - 6.0,
                        1.0,
                        palette.card_border.mul_alpha(sep_a),
                    );
                }
            }

            let mut out = Vec::with_capacity(count);
            for i in 0..count {
                out.push(RectF::new(
                    rect.x + pad + i as f32 * seg_w,
                    rect.y + pad,
                    seg_w,
                    seg_h,
                ));
            }

            // Spring-gliding concentric active pill (clean fill + subtle top highlight, no clashing border)
            let stretch = indicator.stretch_bonus();
            let pill_x = (rect.x + pad + indicator.pos.value * seg_w - stretch * 0.5)
                .clamp(rect.x + pad, rect.right() - pad - seg_w);
            let pill_w = (seg_w + stretch).min(rect.w - pad * 2.0);
            let pill_r = RectF::new(pill_x, rect.y + pad, pill_w, seg_h);
            let selected_bg = if palette.is_dark {
                palette.card_hover.lerp(palette.text_primary, 0.14)
            } else {
                let mut shadow = pill_r;
                shadow.y += 1.;
                self.fill_rounded(shadow, inner_rad, palette.text_primary.with_alpha(0.11 * alpha));
                Rgba::from_u8(255,255,255,255)
            };
            self.fill_rounded(pill_r, inner_rad, selected_bg.mul_alpha(alpha));
            self.stroke_rounded(pill_r,inner_rad,1.,palette.text_primary.with_alpha(0.15 * alpha));
            self.draw_line(
                pill_r.x + inner_rad,
                pill_r.y + 0.75,
                pill_r.right() - inner_rad,
                pill_r.y + 0.75,
                1.0,
                palette.specular_top.mul_alpha(alpha),
            );

            for (i, label) in labels.iter().enumerate() {
                let sr = out[i];
                let hovered = i != active_idx
                    && self
                        .cursor_pos
                        .map(|(cx, cy)| sr.contains(cx, cy))
                        .unwrap_or(false);
                let fg = if i == active_idx {
                    palette.text_primary
                } else if hovered {
                    palette.text_secondary.lerp(palette.text_primary, 0.72)
                } else {
                    palette.text_secondary
                };
                self.draw_text_centered(label, sr, TextStyle::BodyBold, fg.mul_alpha(alpha));
            }
            out
        }

        /// Draws a Fluent/Apple toggle switch with spring-driven thumb travel & track color morph.
        pub fn draw_toggle(
            &self,
            rect: RectF,
            palette: &LumaPalette,
            progress: f32,
            stretch: f32,
            hover: f32,
            alpha: f32,
        ) {
            let r = rect.h * 0.5;
            let clamped_p = progress.clamp(0.0, 1.0);
            let track = palette
                .toggle_off_track
                .lerp(palette.accent.lerp(palette.accent_hover, hover * 0.4), clamped_p)
                .mul_alpha(alpha);
            self.fill_rounded(rect, r, track);
            self.draw_proximity_reveal(rect, r, palette, alpha, false);

            let thumb = Self::toggle_thumb_rect(rect, progress, stretch);
            self.fill_rounded(thumb, thumb.h * 0.5, palette.toggle_thumb.mul_alpha(alpha));
        }

        fn toggle_thumb_rect(rect: RectF, progress: f32, stretch: f32) -> RectF {
            let pad = 3.;
            let thumb_d = (rect.h - pad * 2.).max(1.);
            let thumb_w = (thumb_d + stretch).clamp(thumb_d, (rect.w - pad * 2.).max(thumb_d));
            let travel = (rect.w - pad * 2. - thumb_w).max(0.);
            let tx = (rect.x + pad + travel * progress)
                .clamp(rect.x + 1.5, (rect.right() - thumb_w - 1.5).max(rect.x + 1.5));
            RectF::new(tx, rect.y + pad, thumb_w, thumb_d)
        }

        // 在移动的开关圆钮内绘制等待环，phase 为一周的比例。
        pub fn draw_pending_toggle(
            &self,
            rect: RectF,
            palette: &LumaPalette,
            progress: f32,
            stretch: f32,
            phase: f32,
            alpha: f32,
        ) {
            self.draw_toggle(rect, palette, progress, stretch, 0., alpha);
            let thumb = Self::toggle_thumb_rect(rect, progress, stretch);
            let angle = Self::pending_angle(phase, current_motion_budget().allows_physics_transform);
            let ink = if palette.is_dark { palette.window_bg } else { palette.text_primary };
            crate::icons::d2d::draw_arc(
                self, thumb.x + thumb.w * 0.5, thumb.y + thumb.h * 0.5, thumb.h * 0.28,
                angle, angle + std::f32::consts::TAU * 0.72, 1.65, ink.mul_alpha(0.86 * alpha),
            );
        }

        fn pending_angle(phase: f32, animate: bool) -> f32 {
            let turn = if animate && phase.is_finite() { phase.rem_euclid(1.) } else { 0. };
            std::f32::consts::TAU * (turn - 0.25)
        }

        /// Draws an Apple HIG Checkbox with animated check progress (`0.0..=1.0`) + proximity reveal.
        pub fn draw_checkbox(
            &self,
            rect: RectF,
            label: &str,
            progress: f32,
            indeterminate: bool,
            palette: &LumaPalette,
            hover: f32,
            alpha: f32,
        ) {
            let box_sz = 19.0;
            let box_r = RectF::new(rect.x, rect.y + (rect.h - box_sz) * 0.5, box_sz, box_sz);
            self.draw_checkbox_mark(box_r, progress, indeterminate, palette, hover, alpha);
            self.draw_text(
                label,
                RectF::new(box_r.right() + 10.0, rect.y + (rect.h - 18.0) * 0.5, (rect.w - box_sz - 12.0).max(0.0), 20.0),
                TextStyle::Body,
                palette.text_primary.mul_alpha(alpha),
            );
        }

        /// 固定外框几何，仅对填充色、边线和内部标记作动画。
        pub fn draw_checkbox_mark(&self, rect: RectF, progress: f32, indeterminate: bool,
            palette: &LumaPalette, hover: f32, alpha: f32) {
            let progress = progress.clamp(0., 1.);
            let (r, stroke) = super::checkbox_geometry(rect);
            let radius = r.w * 0.24;
            let fill = palette.card_bg.lerp(palette.accent, progress).mul_alpha(alpha);
            let border = palette.text_secondary.lerp(palette.accent, progress.max(hover * 0.7)).mul_alpha(alpha);
            self.fill_rounded(r, radius, fill);
            self.stroke_rounded(r, radius, stroke, border);
            self.draw_proximity_reveal(r, radius, palette, alpha, false);
            if progress <= 0.08 { return; }
            let fg = palette.text_on_accent.mul_alpha(alpha * progress);
            let k = r.w / 19.;
            let line = |x: f32, y: f32, u: f32, v: f32| self.draw_line(
                r.x + x*k, r.y + y*k, r.x + u*k, r.y + v*k, 2.1*k, fg);
            if indeterminate {
                line(4.5, 9.5, 14.5, 9.5);
            } else {
                line(4., 9.5, 8., 13.5);
                line(8., 13.5, 15., 5.5);
            }
        }

        /// Draws an Apple HIG Radio button with animated inner dot (`0.0..=1.0`) + proximity reveal.
        pub fn draw_radio(
            &self,
            rect: RectF,
            label: &str,
            progress: f32,
            palette: &LumaPalette,
            hover: f32,
            alpha: f32,
        ) {
            let sz = 19.0;
            let ring = RectF::new(rect.x, rect.y + (rect.h - sz) * 0.5, sz, sz);
            let border = palette.card_border.lerp(palette.accent, progress.max(hover * 0.7)).mul_alpha(alpha);
            self.fill_rounded(ring, sz * 0.5, palette.card_bg.mul_alpha(alpha));
            self.stroke_rounded(ring, sz * 0.5, 1.4, border);
            self.draw_proximity_reveal(ring, sz * 0.5, palette, alpha, false);
            if progress > 0.05 {
                let d = 9.0 * progress;
                let dot = RectF::new(ring.x + (sz - d) * 0.5, ring.y + (sz - d) * 0.5, d, d);
                self.fill_rounded(dot, d * 0.5, palette.accent.mul_alpha(alpha));
            }
            self.draw_text(
                label,
                RectF::new(ring.right() + 10.0, rect.y + (rect.h - 18.0) * 0.5, (rect.w - sz - 12.0).max(0.0), 20.0),
                TextStyle::Body,
                palette.text_primary.mul_alpha(alpha),
            );
        }

        /// Draws a macOS Stepper (`−` | value | `+`) and returns `(minus_rect, plus_rect)`.
        pub fn draw_stepper(
            &self,
            rect: RectF,
            radius: f32,
            value_text: &str,
            palette: &LumaPalette,
            hover_minus: f32,
            hover_plus: f32,
            alpha: f32,
        ) -> (RectF, RectF) {
            self.fill_rounded(rect, radius, palette.pill_bg.mul_alpha(alpha));
            self.stroke_rounded(rect, radius, 1.0, palette.card_border.mul_alpha(alpha));
            self.draw_proximity_reveal(rect, radius, palette, alpha, false);
            let btn_w = 34.0;
            let minus_r = RectF::new(rect.x + 2.0, rect.y + 2.0, btn_w, rect.h - 4.0);
            let plus_r = RectF::new(rect.right() - btn_w - 2.0, rect.y + 2.0, btn_w, rect.h - 4.0);
            let val_r = RectF::new(minus_r.right(), rect.y, (plus_r.x - minus_r.right()).max(20.0), rect.h);
            self.draw_button_rounded(minus_r, (radius - 2.0).max(3.0), "−", ButtonTone::Ghost, palette, hover_minus, 0.0, alpha);
            self.draw_text_centered(value_text, val_r, TextStyle::BodyBold, palette.text_primary.mul_alpha(alpha));
            self.draw_button_rounded(plus_r, (radius - 2.0).max(3.0), "+", ButtonTone::Ghost, palette, hover_plus, 0.0, alpha);
            (minus_r, plus_r)
        }

        /// Draws a macOS Search / Text Field with focus accent ring & proximity reveal border.
        pub fn draw_text_field(
            &self,
            rect: RectF,
            radius: f32,
            value: &str,
            placeholder: &str,
            focused: bool,
            palette: &LumaPalette,
            alpha: f32,
        ) {
            self.fill_rounded(rect, radius, palette.pill_bg.mul_alpha(alpha));
            let border = if focused { palette.accent } else { palette.card_border };
            self.stroke_rounded(rect, radius, if focused { 1.6 } else { 1.0 }, border.mul_alpha(alpha));
            if focused {
                self.stroke_rounded(rect.inset(-2.0, -2.0), radius + 2.0, 2.0, palette.accent_soft.mul_alpha(alpha));
            }
            self.draw_proximity_reveal(rect, radius, palette, alpha, false);
            let text_r = RectF::new(rect.x + 12.0, rect.y + (rect.h - 18.0) * 0.5, (rect.w - 24.0).max(0.0), 20.0);
            if value.is_empty() {
                self.draw_text(placeholder, text_r, TextStyle::Body, palette.text_muted.mul_alpha(alpha));
            } else {
                let shown = if focused { format!("{value}|") } else { value.to_string() };
                self.draw_text(&shown, text_r, TextStyle::Body, palette.text_primary.mul_alpha(alpha));
            }
        }

        /// Draws a full-featured native search/text field with vector magnifying glass,
        /// smooth `focus_spring` glow ring, selection highlight, and blinking caret.
        pub fn draw_text_field_state(
            &self,
            rect: RectF,
            radius: f32,
            state: &TextFieldState,
            placeholder: &str,
            show_search_icon: bool,
            palette: &LumaPalette,
            alpha: f32,
        ) {
            let f = state.focus_spring.value.clamp(0.0, 1.0);
            self.fill_rounded(rect, radius, palette.pill_bg.lerp(palette.card_bg, f * 0.45).mul_alpha(alpha));
            let border = palette.card_border.lerp(palette.accent, f);
            self.stroke_rounded(rect, radius, 1.0 + f * 0.6, border.mul_alpha(alpha));
            if f > 0.02 {
                self.stroke_rounded(
                    rect.inset(-2.0, -2.0),
                    radius + 2.0,
                    2.2,
                    palette.accent.with_alpha(0.24 * f * alpha),
                );
            }
            self.draw_proximity_reveal(rect, radius, palette, alpha, false);

            let mut text_x = rect.x + 12.0;
            if show_search_icon {
                let ic = palette.text_muted.lerp(palette.accent, f).mul_alpha(alpha);
                self.draw_search_icon(rect.x + 18.0, rect.y + rect.h * 0.5, 5.2, ic);
                text_x = rect.x + 34.0;
            }

            let text_w = (rect.right() - text_x - 12.0).max(16.0);
            let text_r = RectF::new(text_x, rect.y + (rect.h - 18.0) * 0.5, text_w, 20.0);
            let scroll = state.scroll_for_caret_with(text_w, |text, idx| self.measure_text_x(text, idx));
            let origin_x = text_x - scroll;
            self.push_clip(RectF::new(text_x - 2.0, rect.y + 2.0, text_w + 4.0, rect.h - 4.0));

            if let Some((a, b)) = state.selection_range() {
                let x0 = origin_x + self.measure_text_x(&state.text, a);
                let x1 = origin_x + self.measure_text_x(&state.text, b);
                let sel_r = RectF::new(x0, rect.y + 7.0, (x1 - x0).max(2.0), rect.h - 14.0);
                self.fill_rounded(sel_r, 3.0, palette.accent.with_alpha(0.32 * alpha));
            }

            if state.text.is_empty() {
                self.draw_text(placeholder, text_r, TextStyle::Body, palette.text_muted.mul_alpha(alpha));
            } else {
                self.draw_text(
                    &state.text,
                    RectF::new(origin_x, text_r.y, (text_r.right() - origin_x).max(text_r.w), text_r.h),
                    TextStyle::Body,
                    palette.text_primary.mul_alpha(alpha),
                );
            }

            let ca = state.caret_alpha() * alpha;
            if ca > 0.02 {
                let cx = origin_x + self.measure_text_x(&state.text, state.caret);
                self.draw_line(cx, rect.y + 8.0, cx, rect.bottom() - 8.0, 1.6, palette.accent.mul_alpha(ca));
            }
            self.pop_clip();
        }

        /// Draws an Apple HIG / Fluent Grouped List Row (exact proximity border glow around rows).
        pub fn draw_list_row(
            &self,
            rect: RectF,
            radius: f32,
            title: &str,
            badge: Option<&str>,
            has_chevron: bool,
            selected: bool,
            palette: &LumaPalette,
            hover: f32,
            alpha: f32,
        ) {
            let bg = if selected {
                palette.accent_soft
            } else {
                palette.card_hover.with_alpha(hover * 0.55)
            };
            self.fill_rounded(rect, radius, bg.mul_alpha(alpha));
            self.draw_proximity_reveal(rect, radius, palette, alpha, true);
            let fg = if selected { palette.accent } else { palette.text_primary };
            self.draw_text(
                title,
                RectF::new(rect.x + 12.0, rect.y + (rect.h - 18.0) * 0.5, (rect.w - 76.0).max(0.0), 20.0),
                if selected { TextStyle::BodyBold } else { TextStyle::Body },
                fg.mul_alpha(alpha),
            );
            if let Some(b) = badge {
                let br = RectF::new(rect.right() - if has_chevron { 64.0 } else { 44.0 }, rect.y + (rect.h - 20.0) * 0.5, 36.0, 20.0);
                self.draw_badge(br, b, palette.pill_bg, palette.text_secondary, alpha);
            }
            if has_chevron {
                self.draw_chevron(
                    rect.right() - 15.0,
                    rect.y + rect.h * 0.5,
                    7.5,
                    0.0,
                    1.6,
                    palette.text_muted.lerp(palette.text_primary, hover).mul_alpha(alpha),
                );
            }
        }

        /// Draws a macOS Pop-Up Button (`NSPopUpButton` with `▾` chevron & proximity reveal).
        pub fn draw_popup_button(
            &self,
            rect: RectF,
            radius: f32,
            label: &str,
            open: bool,
            palette: &LumaPalette,
            hover: f32,
            alpha: f32,
        ) {
            self.draw_popup_button_progress(rect,radius,label,if open {1.}else{0.},palette,hover,0.,alpha);
        }

        /// 按钮和选项浮层使用同一开合进度；按压只改变明度。
        #[allow(clippy::too_many_arguments)]
        pub fn draw_popup_button_progress(&self, rect:RectF, radius:f32, label:&str, progress:f32,
            p:&LumaPalette, hover:f32, press:f32, alpha:f32) {
            let t=progress.clamp(0.,1.);
            let h=hover.clamp(0.,1.);
            let radius=radius.min(rect.h*0.5);
            let bg=p.card_bg.lerp(p.card_hover,(h*0.68).max(t*0.9))
                .lerp(p.text_primary,press.clamp(0.,1.)*0.055);
            self.fill_rounded(rect,radius,bg.mul_alpha(alpha));
            self.stroke_rounded(rect.inset(0.5,0.5),radius,1.,
                p.card_border.lerp(p.card_border_hover,h).lerp(p.accent,0.50*t).mul_alpha(alpha));
            let rim=RectF::new(rect.x+radius,rect.y+1.,(rect.w-2.*radius).max(0.),1.);
            self.fill_rounded(rim,0.5,p.specular_top.mul_alpha(0.7*alpha));
            self.draw_proximity_reveal(rect,radius,p,alpha,true);
            let (cx,cy)=crate::menu::dropdown_arrow(rect);
            let inset=if rect.w<110.{7.}else{11.};
            let text=RectF::new(rect.x+inset,rect.y,(rect.w-inset-28.).max(0.),rect.h);
            let style=if self.measure_text_width(label,TextStyle::BodyBold)>text.w {TextStyle::Caption}else{TextStyle::BodyBold};
            self.draw_text_vcenter(&self.fit_label(label,text.w,style),text,style,p.text_primary.mul_alpha(alpha));
            self.draw_chevron(cx,cy,8.,crate::menu::dropdown_angle(t),1.55,
                p.text_secondary.lerp(p.text_primary,h.max(t)).mul_alpha(alpha));
        }

        /// Draws a macOS Token / Tag Pill with dot and `×` close affordance + proximity reveal.
        pub fn draw_token_pill(
            &self,
            rect: RectF,
            label: &str,
            dot_color: Rgba,
            palette: &LumaPalette,
            hover: f32,
            alpha: f32,
        ) {
            let r = rect.h * 0.5;
            self.fill_rounded(rect, r, palette.card_bg.lerp(palette.card_hover, hover).mul_alpha(alpha));
            self.stroke_rounded(rect, r, 1.0, palette.card_border.mul_alpha(alpha));
            self.draw_proximity_reveal(rect, r, palette, alpha, true);
            let dot = RectF::new(rect.x + 8.0, rect.y + (rect.h - 8.0) * 0.5, 8.0, 8.0);
            self.fill_rounded(dot, 4.0, dot_color.mul_alpha(alpha));
            self.draw_text(
                label,
                RectF::new(rect.x + 21.0, rect.y + (rect.h - 16.0) * 0.5, (rect.w - 40.0).max(0.0), 18.0),
                TextStyle::Caption,
                palette.text_primary.mul_alpha(alpha),
            );
            self.draw_text_centered(
                "×",
                RectF::new(rect.right() - 20.0, rect.y, 16.0, rect.h),
                TextStyle::Caption,
                palette.text_muted.lerp(palette.text_primary, hover).mul_alpha(alpha),
            );
        }

        /// Draws an Apple HIG circular Gauge / Activity Ring (smooth 48-segment antialiased ring).
        pub fn draw_gauge_ring(
            &self,
            cx: f32,
            cy: f32,
            radius: f32,
            thickness: f32,
            value: f32,
            label: &str,
            palette: &LumaPalette,
            alpha: f32,
        ) {
            let segs = 48;
            let tau = core::f32::consts::TAU;
            let start = -core::f32::consts::FRAC_PI_2;
            let track_col = palette.toggle_off_track.mul_alpha(alpha * 0.75);
            let fg_col = palette.accent.mul_alpha(alpha);
            let v = value.clamp(0.0, 1.0);
            for i in 0..segs {
                let t0 = i as f32 / segs as f32;
                let t1 = (i + 1) as f32 / segs as f32;
                let a0 = start + t0 * tau;
                let a1 = start + t1 * tau;
                let (x0, y0) = (cx + a0.cos() * radius, cy + a0.sin() * radius);
                let (x1, y1) = (cx + a1.cos() * radius, cy + a1.sin() * radius);
                self.draw_line(x0, y0, x1, y1, thickness, track_col);
                if t0 < v {
                    let end_a = start + t1.min(v) * tau;
                    self.draw_line(x0, y0, cx + end_a.cos() * radius, cy + end_a.sin() * radius, thickness, fg_col);
                }
            }
            let lr = RectF::new(cx - radius, cy - 12.0, radius * 2.0, 24.0);
            self.draw_text_centered(label, lr, TextStyle::BodyBold, palette.text_primary.mul_alpha(alpha));
        }

        /// Draws an inline Apple HIG Banner / Callout notice.
        pub fn draw_banner(
            &self,
            rect: RectF,
            radius: f32,
            title: &str,
            body: &str,
            tone: BannerTone,
            palette: &LumaPalette,
            alpha: f32,
        ) {
            let (bg, fg) = match tone {
                BannerTone::Info => (palette.accent_soft, palette.accent),
                BannerTone::Success => (palette.success_soft, palette.success),
                BannerTone::Warning => (palette.warning_soft, palette.warning),
                BannerTone::Danger => (palette.danger_soft, palette.danger),
            };
            self.fill_rounded(rect, radius, bg.mul_alpha(alpha));
            self.stroke_rounded(rect, radius, 1.0, fg.with_alpha(0.35 * alpha));
            self.fill_rounded(RectF::new(rect.x + 8.0, rect.y + 10.0, 3.5, rect.h - 20.0), 2.0, fg.mul_alpha(alpha));
            self.draw_text(title, RectF::new(rect.x + 20.0, rect.y + 9.0, rect.w - 30.0, 18.0), TextStyle::BodyBold, fg.mul_alpha(alpha));
            self.draw_text(body, RectF::new(rect.x + 20.0, rect.y + 30.0, rect.w - 30.0, 18.0), TextStyle::Caption, palette.text_primary.mul_alpha(alpha));
        }

        /// Draws a compact rounded status badge.
        pub fn draw_badge(
            &self,
            rect: RectF,
            label: &str,
            bg: Rgba,
            fg: Rgba,
            alpha: f32,
        ) {
            self.fill_rounded(rect, rect.h * 0.5, bg.mul_alpha(alpha));
            self.draw_text_centered(label, rect, TextStyle::Badge, fg.mul_alpha(alpha));
        }

        /// Draws a Fluent horizontal slider with smooth value fill and glowing thumb.
        pub fn draw_slider(
            &self,
            rect: RectF,
            value: f32,
            palette: &LumaPalette,
            hover: f32,
            dragging: bool,
            alpha: f32,
        ) {
            let v = value.clamp(0.0, 1.0);
            let track_h = 4.0;
            let track_y = rect.y + (rect.h - track_h) * 0.5;
            let track = RectF::new(rect.x, track_y, rect.w, track_h);
            self.fill_rounded(track, track_h * 0.5, palette.toggle_off_track.mul_alpha(alpha));

            let fill_w = (rect.w * v).max(track_h);
            let fill = RectF::new(rect.x, track_y, fill_w.min(rect.w), track_h);
            self.fill_rounded(fill, track_h * 0.5, palette.accent.mul_alpha(alpha));

            let thumb_r = if dragging { 7.2 } else { 6.0 + hover * 0.65 };
            let cx = rect.x + rect.w * v;
            let cy = rect.y + rect.h * 0.5;
            if hover > 0.02 || dragging {
                let halo = RectF::new(cx - thumb_r - 3.0, cy - thumb_r - 3.0, (thumb_r + 3.0) * 2.0, (thumb_r + 3.0) * 2.0);
                self.fill_rounded(halo, thumb_r + 3.0, palette.accent_soft.mul_alpha(alpha * 0.65 * if dragging { 1.0 } else { hover }));
            }
            let outer = RectF::new(cx - thumb_r, cy - thumb_r, thumb_r * 2.0, thumb_r * 2.0);
            self.fill_rounded(outer, thumb_r, palette.toggle_thumb.mul_alpha(alpha));
            self.stroke_rounded(outer, thumb_r, 1.25, palette.accent.mul_alpha(alpha * 0.9));
        }

        /// Draws a Fluent rounded progress bar.
        pub fn draw_progress(&self, rect: RectF, value: f32, palette: &LumaPalette, alpha: f32) {
            let v = value.clamp(0.0, 1.0);
            let r = rect.h * 0.5;
            self.fill_rounded(rect, r, palette.toggle_off_track.mul_alpha(alpha));
            let fill_w = rect.w * v;
            if fill_w > 1.0 {
                self.fill_rounded(RectF::new(rect.x, rect.y, fill_w, rect.h), r, palette.accent.mul_alpha(alpha));
            }
        }

        /// Draws an expanding radial click ripple wave.
        pub fn draw_ripple(&self, ripple: &ClickRipple, color: Rgba) {
            if !ripple.active {
                return;
            }
            let a = ripple.alpha();
            if a <= 0.002 {
                return;
            }
            unsafe {
                self.brush.SetColor(&color.with_alpha(a).to_d2d());
                let mut point = D2D1_ELLIPSE::default().point;
                point.X = ripple.origin_x;
                point.Y = ripple.origin_y;
                let ellipse = D2D1_ELLIPSE {
                    point,
                    radiusX: ripple.radius(),
                    radiusY: ripple.radius(),
                };
                self.target.FillEllipse(&ellipse, &self.brush);
            }
        }

        /// Draws a container-aware 3-phase liquid-light click ripple for the specified UI
        /// hierarchy layer (`Base` / `Mid` / `Top`):
        /// 1. **Expand (`0.00s → 0.52s`)**: Soft wave radiates from the click point to the
        ///    container's farthest corner, progressively lighting up each rounded border
        ///    segment the moment the wavefront arrives.
        /// 2. **Edge Hold (`0.52s → 1.52s`)**: Wave stops cleanly on the rounded perimeter
        ///    and holds a calm luminous rim glow + gentle interior wash still for 1.0s.
        /// 3. **Dissolve (`1.52s → 2.07s`)**: Perimeter rim and wash fade out smoothly.
        /// Draws a smooth, hold-to-white, area-adaptive liquid water-fill click ripple clipped cleanly
        /// inside the target rounded control/card/overlay.
        /// Small buttons stay clearly visible while large cards/panels automatically attenuate so they
        /// never wash out into a glaring white slab.
        pub fn draw_ripple_for_layer(
            &self,
            ripple: &ClickRipple,
            layer: RippleLayer,
            palette: &LumaPalette,
            strength_scale: f32,
        ) {
            if !ripple.active || ripple.layer != layer || ripple.clip_w <= 0.5 || ripple.clip_h <= 0.5 {
                return;
            }
            let fade = ripple.release_fade();
            let scale = strength_scale.clamp(0.0, 2.5);
            if scale <= 0.002 || fade <= 0.002 {
                return;
            }
            let p = ripple.progress.clamp(0.0, 1.0);
            let ease = 1.0 - (1.0 - p).powf(2.1);
            let clip = RectF::new(ripple.clip_x, ripple.clip_y, ripple.clip_w, ripple.clip_h);
            let rr = D2D1_ROUNDED_RECT {
                rect: clip.to_d2d(),
                radiusX: ripple.clip_radius,
                radiusY: ripple.clip_radius,
            };

            // Area-adaptive opacity: small controls (~3k px²) get 1.0x clarity; large cards (~160k px²)
            // smoothly attenuate down to ~0.24x so they stay refined and never wash out white.
            let area_mul = area_opacity_factor(ripple.clip_w, ripple.clip_h);
            let layer_mul = match layer {
                RippleLayer::Base => 0.35,
                RippleLayer::Mid => 0.88,
                RippleLayer::Top | RippleLayer::Overlay => 1.0,
            };

            // Calibrated so default 24% slider (scale = 1.0) hits the exact sweet spot:
            // small buttons ~13.5% white, large cards ~3.5% white!
            let base_alpha = if palette.is_dark { 0.135 } else { 0.22 };

            let (style_alpha_mul, target_radius, use_soft, rim_alpha) = match ripple.style {
                ClickEffectStyle::AdaptiveWater => (1.0, ripple.max_radius * 1.44, false, 0.0),
                ClickEffectStyle::LocalPool => {
                    // On small buttons fills completely; on large cards caps to a soft 115px local pool around click!
                    let cap_r = (ripple.max_radius * 1.44).min(118.0);
                    // Because the lit area is capped to a local pool, keep opacity gently visible on big cards too
                    let pool_boost = if ripple.max_radius > 110.0 { 1.45 } else { 1.0 };
                    (pool_boost, cap_r, true, 0.0)
                }
                ClickEffectStyle::WaterRim => (0.92, ripple.max_radius * 1.44, false, if palette.is_dark { 0.34 } else { 0.42 }),
                ClickEffectStyle::CenterInk => (1.12, ripple.max_radius * 1.15, true, 0.0),
            };

            let final_radius = if layer == RippleLayer::Base {
                target_radius.min(140.0)
            } else {
                target_radius
            };
            let op = (base_alpha * style_alpha_mul * area_mul * layer_mul * fade * scale).clamp(0.0, 0.65);
            if op <= 0.002 {
                return;
            }

            let rad = (10.0 + ease * final_radius).max(12.0);
            let mut center = D2D1_ELLIPSE::default().point;
            center.X = ripple.origin_x;
            center.Y = ripple.origin_y;

            let mut used_layer = false;
            unsafe {
                if ripple.clip_radius > 0.5
                    && let Some(layer_obj) = self.clip_layer.as_ref()
                {
                    if let Ok(geom) = self.factory.CreateRoundedRectangleGeometry(&rr) {
                        let mask: ID2D1Geometry = geom.into();
                        let mut identity = D2D1_LAYER_PARAMETERS::default().maskTransform;
                        identity.M11 = 1.0;
                        identity.M22 = 1.0;
                        let mut params = D2D1_LAYER_PARAMETERS {
                            contentBounds: clip.to_d2d(),
                            geometricMask: std::mem::ManuallyDrop::new(Some(mask)),
                            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                            maskTransform: identity,
                            opacity: 1.0,
                            opacityBrush: std::mem::ManuallyDrop::new(None),
                            layerOptions: D2D1_LAYER_OPTIONS_NONE,
                        };
                        self.target.PushLayer(&params, layer_obj);
                        std::mem::ManuallyDrop::drop(&mut params.geometricMask);
                        used_layer = true;
                    }
                }
                if !used_layer {
                    self.push_clip(clip);
                }

                let brush_opt = if use_soft {
                    self.water_soft_brush.as_ref()
                } else {
                    self.water_fill_brush.as_ref()
                };
                if let Some(wb) = brush_opt {
                    wb.SetCenter(center);
                    wb.SetRadiusX(rad);
                    wb.SetRadiusY(rad);
                    wb.SetOpacity(op);
                    self.target.FillRoundedRectangle(&rr, wb);
                } else if layer == RippleLayer::Overlay && ripple.clip_radius <= 0.5 && use_soft {
                    // 径向画笔不可用时用同心圆近似柔光，避免直接填满裁剪框。
                    for i in 1..=10 {
                        let radius = rad * (i as f32 / 10.);
                        let disc = D2D1_ELLIPSE { point: center, radiusX: radius, radiusY: radius };
                        self.brush.SetColor(&Rgba::new(1., 1., 1., op * 0.1).to_d2d());
                        self.target.FillEllipse(&disc, &self.brush);
                    }
                } else {
                    self.brush.SetColor(&Rgba::new(1.0, 1.0, 1.0, op).to_d2d());
                    self.target.FillRoundedRectangle(&rr, &self.brush);
                }

                // Style 4 (CenterInk): subtle extra inner droplet sheen right at the click point for depth
                if ripple.style == ClickEffectStyle::CenterInk && let Some(wb) = self.water_soft_brush.as_ref() {
                    let core_r = (rad * 0.42).clamp(16.0, 68.0);
                    let core_op = (op * 0.65).clamp(0.0, 0.35);
                    wb.SetCenter(center);
                    wb.SetRadiusX(core_r);
                    wb.SetRadiusY(core_r);
                    wb.SetOpacity(core_op);
                    self.target.FillRoundedRectangle(&rr, wb);
                }

                // Style 3 (WaterRim): crisp subtle white border bloom once the water touches the edge
                if rim_alpha > 0.01 && layer != RippleLayer::Base {
                    let edge_t = ((p - 0.30) / 0.70).clamp(0.0, 1.0);
                    let ra = (rim_alpha * (0.45 + 0.55 * area_mul) * edge_t * fade * scale).clamp(0.0, 0.65);
                    if ra > 0.005 {
                        self.brush.SetColor(&Rgba::new(1.0, 1.0, 1.0, ra).to_d2d());
                        self.target.DrawRoundedRectangle(&rr, &self.brush, 1.25, None);
                    }
                }

                if used_layer {
                    self.target.PopLayer();
                } else {
                    self.pop_clip();
                }
            }
        }

        /// Draws all active ripples in `pool` belonging to `layer`.
        pub fn draw_ripples_for_layer(
            &self,
            pool: &RipplePool,
            layer: RippleLayer,
            palette: &LumaPalette,
            strength_scale: f32,
        ) {
            for r in &pool.ripples {
                if r.layer == layer {
                    self.draw_ripple_for_layer(r, layer, palette, strength_scale);
                }
            }
        }

        /// Draws all active Mid-layer ripples that belong to `card`.
        pub fn draw_ripples_for_card(
            &self,
            pool: &RipplePool,
            card: RectF,
            palette: &LumaPalette,
            strength_scale: f32,
        ) {
            for r in &pool.ripples {
                if r.layer == RippleLayer::Mid
                    && (r.clip_x - card.x).abs() < 2.0
                    && (r.clip_y - card.y).abs() < 2.0
                {
                    self.draw_ripple_for_layer(r, RippleLayer::Mid, palette, strength_scale);
                }
            }
        }

        /// Draws floating micro-particles emitted when deleting tags or dismissing chips.
        pub fn draw_particles(&self, burst: &ParticleBurst) {
            for p in &burst.particles {
                let a = p.life.clamp(0.0, 1.0);
                if a <= 0.02 {
                    continue;
                }
                let r = RectF::new(p.x - p.size * 0.5, p.y - p.size * 0.5, p.size, p.size);
                self.fill_rounded(r, p.size * 0.5, Rgba::new(p.r, p.g, p.b, a * 0.9));
            }
        }

        /// Flagship Frosted Obsidian Glass Shell with layered dynamic ambient shadow,
        /// 3D perspective specular glass sweep during unfold/retract, ultra-subtle hairline border
        /// (zero white ring), top rim glint, and refined cursor-proximity reveal.
        pub fn draw_flyout_glass_shell(
            &self,
            rect: RectF,
            radius: f32,
            palette: &LumaPalette,
            alpha: f32,
        ) {
            if alpha <= 0.01 || rect.w <= 2.0 || rect.h <= 2.0 {
                return;
            }
            let tilt = (1.0 - alpha).clamp(0.0, 1.0);
            let depth_y = 3.0 + tilt * 8.0;
            let sh_outer = RectF::new(rect.x - 2.0, rect.y + depth_y, rect.w + 4.0, rect.h + 3.0);
            let sh_col = if palette.is_dark {
                Rgba::new(0.0, 0.0, 0.0, (0.36 + 0.14 * tilt) * alpha)
            } else {
                Rgba::new(0.04, 0.08, 0.16, (0.13 + 0.06 * tilt) * alpha)
            };
            self.fill_rounded(sh_outer, radius + 2.0, sh_col);

            // Unified luma-files surface (opaque crisp window_bg + card_border + subtle sheen)
            let bg = palette.window_bg.mul_alpha(alpha);
            self.fill_rounded(rect, radius, bg);

            let rim_border = palette.card_border.mul_alpha(alpha);
            self.stroke_rounded(rect, radius, 1.0, rim_border);

            let rim = RectF::new(rect.x + radius, rect.y + 0.75, (rect.w - radius * 2.0).max(8.0), 1.0);
            self.fill_rounded(rim, 0.5, palette.specular_top.mul_alpha(alpha));
            self.draw_proximity_reveal(rect, radius, palette, 0.14 * alpha, false);
        }

        /// Luminous Split-Extrude seam glow along the anchor edge while a flyout unfolds or retracts.
        pub fn draw_anchor_seam_glow(
            &self,
            rect: RectF,
            from_bottom: bool,
            palette: &LumaPalette,
            open_progress: f32,
        ) {
            let seam_glow = (open_progress.clamp(0.0, 1.0) * std::f32::consts::PI).sin().clamp(0.0, 1.0);
            if seam_glow > 0.02 && rect.w > 32.0 {
                let sy = if from_bottom { rect.bottom() - 2.5 } else { rect.y + 0.5 };
                self.fill_rounded(
                    RectF::new(rect.x + 22.0, sy, (rect.w - 44.0).max(16.0), 2.2),
                    1.1,
                    palette.accent.with_alpha(0.62 * seam_glow),
                );
            }
        }

        /// Nested low-contrast glass grouping card for visual hierarchy (sliders, telemetry, lists).
        pub fn draw_glass_group_card(
            &self,
            rect: RectF,
            radius: f32,
            palette: &LumaPalette,
            alpha: f32,
        ) {
            let bg = palette.sidebar_bg.mul_alpha(alpha);
            let bd = palette.card_border.mul_alpha(alpha);
            self.fill_rounded(rect, radius, bg);
            self.stroke_rounded(rect, radius, 1.0, bd);
            self.draw_line(rect.x+radius,rect.y+0.5,rect.right()-radius,rect.y+0.5,1.,palette.specular_top.mul_alpha(alpha));
        }

        /// Refined translucent glass tile with luminous accent glass active state, top inner sheen,
        /// press micro-scale feedback, and proximity reveal. Returns the pressed/inset drawn rect.
        #[allow(clippy::too_many_arguments)]
        pub fn draw_glass_tile(
            &self,
            rect: RectF,
            radius: f32,
            active: bool,
            hover: f32,
            press: f32,
            palette: &LumaPalette,
            alpha: f32,
        ) -> RectF {
            let r = rect;
            let alpha=alpha*(1.-0.13*press);
            let (bg, border) = if active {
                let fill = palette.accent_soft.lerp(palette.accent, 0.14 + hover * 0.08).mul_alpha(alpha);
                let bd = palette.accent.with_alpha((0.55 + hover * 0.25) * alpha);
                (fill, bd)
            } else {
                let fill = palette.card_bg.lerp(palette.card_hover, hover).mul_alpha(alpha);
                let bd = palette.card_border.lerp(palette.card_border_hover, hover * 0.7).mul_alpha(alpha);
                (fill, bd)
            };
            self.fill_rounded(r, radius, bg);
            self.stroke_rounded(r, radius, 1.0, border);
            self.draw_proximity_reveal(r, radius, palette, 0.18 * alpha, false);
            r
        }

        /// Sleek low-contrast translucent glass action pill (neutral, accent-tinted, or danger-tinted).
        #[allow(clippy::too_many_arguments)]
        pub fn draw_glass_pill(
            &self,
            rect: RectF,
            radius: f32,
            label: &str,
            accent_tint: bool,
            danger_tint: bool,
            hover: f32,
            press: f32,
            palette: &LumaPalette,
            alpha: f32,
        ) {
            let r = rect;
            let alpha=alpha*(1.-0.13*press);
            let (bg, bd, fg) = if danger_tint {
                (
                    palette.danger_soft.lerp(palette.danger, hover * 0.14).mul_alpha(alpha),
                    palette.danger.with_alpha((0.45 + hover * 0.25) * alpha),
                    palette.danger.with_alpha(alpha),
                )
            } else if accent_tint {
                (
                    palette.accent.lerp(palette.accent_hover, hover).mul_alpha(alpha),
                    palette.accent.mul_alpha(alpha),
                    palette.text_on_accent.with_alpha(alpha),
                )
            } else {
                (
                    palette.card_bg.lerp(palette.card_hover, hover).mul_alpha(alpha),
                    palette.card_border.lerp(palette.card_border_hover, hover * 0.65).mul_alpha(alpha),
                    palette.text_primary.with_alpha(alpha),
                )
            };
            self.fill_rounded(r, radius, bg);
            self.stroke_rounded(r, radius, 1.0, bd);
            self.draw_proximity_reveal(r, radius, palette, 0.20 * alpha, false);
            if !label.is_empty() {
                self.draw_text_centered(label, r, TextStyle::Body, fg);
            }
        }

        /// Recessed glass Segmented Control with a velocity-stretched elastic gliding indicator pill
        /// driven directly by continuous spring `tab_t` (`0.0 ..= (labels.len() - 1) as f32`).
        pub fn draw_elastic_segmented_bar(
            &self,
            rect: RectF,
            labels: &[&str],
            tab_t: f32,
            palette: &LumaPalette,
            alpha: f32,
        ) {
            if labels.is_empty() {
                return;
            }
            let n = labels.len();
            let max_t = (n.saturating_sub(1)) as f32;
            let tt = tab_t.clamp(0.0, max_t);
            self.fill_rounded(
                rect,
                11.0,
                if palette.is_dark {
                    Rgba::new(0.0, 0.0, 0.0, 0.28 * alpha)
                } else {
                    Rgba::new(0.06, 0.10, 0.20, 0.06 * alpha)
                },
            );
            self.stroke_rounded(rect, 11.0, 1.0, palette.card_border.mul_alpha(alpha));

            let pad = 3.0;
            let seg_w = ((rect.w - pad * 2.0) / n as f32).max(16.0);
            let frac = tt.fract();
            let stretch = (frac * std::f32::consts::PI).sin().clamp(0.0, 1.0) * 8.0;
            let ind_x = rect.x + pad + tt * seg_w - stretch * 0.5;
            let ind_r = RectF::new(ind_x, rect.y + pad, seg_w + stretch, (rect.h - pad * 2.0).max(12.0));
            self.fill_rounded(ind_r, 8.5, palette.accent.with_alpha(0.26 * alpha));
            self.stroke_rounded(ind_r, 8.5, 1.0, palette.accent.with_alpha(0.50 * alpha));

            for (i, &lbl) in labels.iter().enumerate() {
                let sr = RectF::new(rect.x + pad + (i as f32) * seg_w, rect.y + 1.0, seg_w, rect.h - 2.0);
                let act_w = (1.0 - (tt - i as f32).abs()).clamp(0.0, 1.0);
                let fg = palette.text_secondary.lerp(palette.text_primary, act_w).with_alpha(alpha);
                self.draw_text_centered(lbl, sr, TextStyle::BodyBold, fg);
            }
        }

        /// Real-time glowing Sparkline waveform chart inside a nested glass card (with peak readout & live endpoint dot).
        pub fn draw_sparkline_card(
            &self,
            rect: RectF,
            title: &str,
            values: &[u8],
            palette: &LumaPalette,
            alpha: f32,
        ) {
            self.draw_glass_group_card(rect, 11.0, palette, alpha);
            self.draw_proximity_reveal(rect, 11.0, palette, alpha, false);
            self.draw_text(
                title,
                RectF::new(rect.x + 12.0, rect.y + 6.0, 140.0, 16.0),
                TextStyle::Caption,
                palette.text_secondary.with_alpha(alpha),
            );
            let max_v = values.iter().copied().max().unwrap_or(0);
            self.draw_text(
                &format!("峰值 {}%", max_v),
                RectF::new(rect.right() - 74.0, rect.y + 6.0, 62.0, 16.0),
                TextStyle::Caption,
                palette.accent.with_alpha(0.92 * alpha),
            );
            if values.is_empty() {
                return;
            }
            let gx = rect.x + 12.0;
            let gy = rect.y + 24.0;
            let gw = (rect.w - 24.0).max(20.0);
            let gh = (rect.h - 32.0).max(12.0);
            self.draw_line(gx, gy + gh * 0.5, gx + gw, gy + gh * 0.5, 0.8, palette.divider.mul_alpha(alpha));
            let n = values.len();
            let step = gw / (n.saturating_sub(1).max(1) as f32);
            let mut prev: Option<(f32, f32)> = None;
            for (i, &val) in values.iter().enumerate() {
                let x = gx + (i as f32) * step;
                let frac = (val as f32 / 100.0).clamp(0.03, 1.0);
                let y = gy + gh * (1.0 - frac);
                self.fill_rounded(
                    RectF::new(x - 1.5, y, 3.0, (gy + gh - y).max(1.0)),
                    1.5,
                    palette.accent.with_alpha(0.14 * alpha),
                );
                if let Some((px, py)) = prev {
                    self.draw_line(px, py, x, y, 1.8, palette.accent.with_alpha(0.92 * alpha));
                }
                if i + 1 == n {
                    self.fill_rounded(RectF::new(x - 4.5, y - 4.5, 9.0, 9.0), 4.5, palette.accent.with_alpha(0.28 * alpha));
                    self.fill_rounded(RectF::new(x - 2.3, y - 2.3, 4.6, 4.6), 2.3, Rgba::new(1.0, 1.0, 1.0, alpha));
                }
                prev = Some((x, y));
            }
        }

        // 用实际可交互层的局部坐标更新文件界面光源。
        pub fn set_file_reveal(&mut self, cursor: (f32, f32), interactive: bool) {
            let live = Self::file_cursor(
                cursor,
                interactive && current_motion_budget().allows_reveal_highlight,
            );
            self.set_reveal(
                live,
                DEFAULT_REVEAL_RADIUS,
                if live.is_some() { DEFAULT_REVEAL_INTENSITY } else { 0.0 },
            );
        }

        fn file_cursor((x, y): (f32, f32), enabled: bool) -> Option<(f32, f32)> {
            (enabled && x.is_finite() && y.is_finite() && x >= 0. && y >= 0.).then_some((x, y))
        }

        // 将两道柔阴影收在圆角内，给相邻行和滚动视口留出抗锯齿余量。
        pub(crate) fn draw_file_shadow(&self, rect: RectF, radius: f32, p: &LumaPalette, hover: f32, alpha: f32) {
            if self.cursor_pos.is_none() || !current_motion_budget().allows_reveal_highlight
                || self.reveal_intensity <= 0.01 || rect.w < 5. || rect.h < 5. { return; }
            let a = (hover * alpha * self.reveal_intensity).clamp(0., 1.);
            if a < 0.005 { return; }
            let shade = Rgba::new(0., 0., 0., if p.is_dark { 0.36 * a } else { 0.18 * a });
            let edge = rect.inset(1.6, 1.6);
            let radius = (radius - 1.).max(1.);
            self.stroke_rounded(edge.translate(0., 0.4), radius, 2.2, shade.mul_alpha(0.38));
            self.stroke_rounded(edge.translate(0., 0.9), radius, 1., shade);
        }

        // 以完整行或图块的圆角形状承载光标附近的高光。
        pub fn draw_file_reveal(&self, rect: RectF, radius: f32, p: &LumaPalette, hover: f32, alpha: f32) {
            if rect.w < 5. || rect.h < 5. || self.cursor_pos.is_none() { return; }
            self.draw_file_shadow(rect, radius, p, hover, alpha);
            self.draw_row_reveal(rect.inset(1.4, 1.4), (radius - 1.).max(1.), p, alpha, true);
        }

        // 统一文件列表、侧栏与菜单行的选中、悬浮和按下反馈。
        pub fn draw_file_row(&self, rect: RectF, radius: f32, p: &LumaPalette,
            selected: bool, hover: f32, pressed: bool, alpha: f32,
        ) {
            let hot = if pressed { 1. } else { hover.clamp(0., 1.) };
            if selected || hot > 0.005 {
                let bg = if selected {
                    p.selection_ink().with_alpha(if p.selection_ink()==p.text_primary{0.10+0.04*hot}else{0.18+0.06*hot})
                } else if pressed {
                    p.text_primary.with_alpha(0.04)
                } else {
                    p.text_primary.with_alpha(0.095 * hot)
                };
                let rim = if selected {
                    p.selection_ink().with_alpha(if p.selection_ink()==p.text_primary{0.12}else{0.32})
                } else {
                    p.text_primary.with_alpha(0.16 * hot)
                };
                self.fill_rounded(rect, radius, bg.mul_alpha(alpha));
                self.stroke_rounded(rect.inset(0.5, 0.5), radius, 1., rim.mul_alpha(alpha));
            }
            self.draw_file_reveal(rect, radius, p, hot, alpha);
        }

        // 无框行在光标靠近边缘时渐显局部轮廓与柔光。
        pub fn draw_borderless_proximity_glow(
            &self,
            rect: RectF,
            corner_radius: f32,
            palette: &LumaPalette,
            hover_t: f32,
            alpha: f32,
        ) {
            let Some((cx, cy)) = self.cursor_pos else { return };
            let distance = rect.distance_to_point(cx, cy);
            let gain = Self::borderless_gain(distance, self.reveal_radius, hover_t);
            let opacity = alpha.clamp(0., 1.) * gain;
            if opacity > 0.005 {
                self.draw_proximity_reveal(rect, corner_radius, palette, opacity, true);
            }
        }

        fn borderless_gain(distance: f32, radius: f32, hover: f32) -> f32 {
            let proximity = (1. - distance / radius.max(1.)).clamp(0., 1.);
            let eased = proximity * proximity * (3. - 2. * proximity);
            eased * (BORDERLESS_HOVER_BASE + BORDERLESS_HOVER_GAIN * hover.clamp(0., 1.))
        }

        // 默认点击用整行水墨填充，其他用户选定样式继续使用通用涟漪。
        pub fn draw_row_ripples(
            &self,
            pool: &RipplePool,
            layer: RippleLayer,
            palette: &LumaPalette,
            strength: f32,
        ) {
            if strength <= 0.002 || !current_motion_budget().allows_reveal_highlight {
                return;
            }
            for ripple in pool.ripples.iter().filter(|r| r.layer == layer && r.active) {
                if ripple.style != ClickEffectStyle::AdaptiveWater {
                    self.draw_ripple_for_layer(ripple, layer, palette, strength);
                    continue;
                }
                let rect = RectF::new(ripple.clip_x, ripple.clip_y, ripple.clip_w, ripple.clip_h);
                let alpha = strength * ripple.release_fade() * area_opacity_factor(rect.w, rect.h).sqrt();
                self.draw_ink_fill_ripple(
                    rect, ripple.clip_radius,
                    Some(((ripple.origin_x, ripple.origin_y), ripple.progress.clamp(0., 1.) * 0.55)),
                    ripple.held, palette, alpha,
                );
            }
        }

        /// Clipped ink-wash click ripple that expands from the click point to flood the entire
        /// rounded `rect` area, giving unmistakable tactile pressed feedback.
        pub fn draw_ink_fill_ripple(
            &self,
            rect: RectF,
            corner_radius: f32,
            ripple: Option<((f32, f32), f32)>,
            pressed_in_rect: bool,
            palette: &LumaPalette,
            alpha: f32,
        ) {
            let Some(((rx, ry), t)) = ripple else {
                return;
            };
            if t <= 0.001 || t >= 0.995 || alpha <= 0.005 {
                return;
            }
            if rx < rect.x - 2.0 || rx > rect.x + rect.w + 2.0 || ry < rect.y - 2.0 || ry > rect.y + rect.h + 2.0 {
                return;
            }
            let dx = (rx - rect.x).abs().max((rect.x + rect.w - rx).abs());
            let dy = (ry - rect.y).abs().max((rect.y + rect.h - ry).abs());
            let max_r = (dx * dx + dy * dy).sqrt().max(24.0);

            // Fast ink expansion filling the entire rect by t ~= 0.55, then smooth dissolve
            let expand_t = (t / 0.55).clamp(0.0, 1.0);
            let ease = 1.0 - (1.0 - expand_t).powf(2.5);
            let rad = 12.0 + ease * (max_r * 1.28);

            let fade = if pressed_in_rect {
                1.0
            } else if t < 0.55 {
                1.0
            } else {
                let f = ((t - 0.55) / 0.45).clamp(0.0, 1.0);
                (1.0 - f).powf(1.6)
            };
            let base_op = if palette.is_dark { 0.24 } else { 0.16 };
            let op = (base_op * fade * alpha).clamp(0.0, 0.36);
            if op <= 0.003 {
                return;
            }

            let rr = D2D1_ROUNDED_RECT {
                rect: rect.to_d2d(),
                radiusX: corner_radius,
                radiusY: corner_radius,
            };
            let mut center = D2D1_ELLIPSE::default().point;
            center.X = rx;
            center.Y = ry;

            if palette.is_dark {
                unsafe {
                    if let Some(wb) = self.water_fill_brush.as_ref() {
                        wb.SetCenter(center);
                        wb.SetRadiusX(rad);
                        wb.SetRadiusY(rad);
                        wb.SetOpacity(op);
                        self.target.FillRoundedRectangle(&rr, wb);
                    } else {
                        self.brush.SetColor(&Rgba::new(1., 1., 1., op * ease).to_d2d());
                        self.target.FillRoundedRectangle(&rr, &self.brush);
                    }
                }
                return;
            }
            let mut used_layer = false;
            unsafe {
                if corner_radius > 0.5
                    && let Some(layer_obj) = self.clip_layer.as_ref()
                {
                    if let Ok(geom) = self.factory.CreateRoundedRectangleGeometry(&rr) {
                        let mask: ID2D1Geometry = geom.into();
                        let mut identity = D2D1_LAYER_PARAMETERS::default().maskTransform;
                        identity.M11 = 1.0;
                        identity.M22 = 1.0;
                        let mut params = D2D1_LAYER_PARAMETERS {
                            contentBounds: rect.to_d2d(),
                            geometricMask: std::mem::ManuallyDrop::new(Some(mask)),
                            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                            maskTransform: identity,
                            opacity: 1.0,
                            opacityBrush: std::mem::ManuallyDrop::new(None),
                            layerOptions: D2D1_LAYER_OPTIONS_NONE,
                        };
                        self.target.PushLayer(&params, layer_obj);
                        std::mem::ManuallyDrop::drop(&mut params.geometricMask);
                        used_layer = true;
                    }
                }
                if !used_layer {
                    self.push_clip(rect);
                }

                // 浅色主题用分层半透明圆盘柔化墨迹边缘。
                self.brush.SetColor(&Rgba::new(0.08, 0.11, 0.16, op / 8.).to_d2d());
                for n in 0..8 {
                    let radius = rad * (1. - 0.035 * n as f32);
                    let disc = D2D1_ELLIPSE { point: center, radiusX: radius, radiusY: radius };
                    self.target.FillEllipse(&disc, &self.brush);
                }
                if used_layer {
                    self.target.PopLayer();
                } else {
                    self.pop_clip();
                }
            }
        }

        /// Clipped radial click ripple highlight (for instant tactile click feedback on any glass container).
        pub fn draw_click_ripple_clipped(
            &self,
            ripple: Option<((f32, f32), f32)>,
            clip: RectF,
            palette: &LumaPalette,
            alpha: f32,
        ) {
            // Unified liquid water-fill click ripple matching luma-ui-studio
            self.draw_ink_fill_ripple(clip, 14.0, ripple, false, palette, alpha * 0.55);
        }

        /// Glowing accent drop-target placeholder slot for live drag-and-drop reordering.
        pub fn draw_drop_placeholder_slot(
            &self,
            rect: RectF,
            radius: f32,
            palette: &LumaPalette,
            alpha: f32,
        ) {
            self.fill_rounded(rect, radius, palette.accent.with_alpha(0.18 * alpha));
            self.stroke_rounded(rect, radius, 1.5, palette.accent.with_alpha(0.82 * alpha));
        }

        /// Elevated floating glass drag card tracking the pointer 1:1 with deep shadow & glowing accent rim.
        #[allow(clippy::too_many_arguments)]
        pub fn draw_floating_drag_card(
            &self,
            center_x: f32,
            center_y: f32,
            w: f32,
            h: f32,
            icon_id: Option<&str>,
            label: &str,
            palette: &LumaPalette,
            alpha: f32,
        ) {
            let dr = RectF::new(center_x - w * 0.5, center_y - h * 0.5, w, h);
            self.fill_rounded(
                RectF::new(dr.x - 5.0, dr.y + 8.0, dr.w + 10.0, dr.h + 6.0),
                14.0,
                Rgba::new(0.0, 0.0, 0.0, 0.48 * alpha),
            );
            self.fill_rounded(dr, 12.0, palette.accent.with_alpha(0.32 * alpha));
            self.stroke_rounded(dr, 12.0, 1.5, palette.accent.with_alpha(0.88 * alpha));
            if let Some(id) = icon_id {
                crate::icons::d2d::draw_shell_tile_icon(self, id, dr.x + 20.0, dr.y + dr.h * 0.5, 15.0, Rgba::new(1.0, 1.0, 1.0, alpha));
                self.draw_text(label, RectF::new(dr.x + 34.0, dr.y + (h - 18.0) * 0.5, (dr.w - 38.0).max(16.0), 18.0), TextStyle::BodyBold, Rgba::new(1.0, 1.0, 1.0, alpha));
            } else {
                self.draw_text_centered(label, dr, TextStyle::BodyBold, Rgba::new(1.0, 1.0, 1.0, alpha));
            }
        }

        pub fn to_wide(s: &str) -> Vec<u16> {
            s.encode_utf16().chain(std::iter::once(0)).collect()
        }

        #[allow(dead_code)]
        pub fn pcwstr(buf: &[u16]) -> PCWSTR {
            PCWSTR(buf.as_ptr())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rect_contains_inset_and_distance() {
        let r = RectF::new(10.0, 20.0, 100.0, 40.0);
        assert!(r.contains(50.0, 30.0));
        assert!(!r.contains(5.0, 30.0));
        assert!((r.distance_to_point(50.0, 30.0) - 0.0).abs() < 0.001);
        assert!((r.distance_to_point(7.0, 24.0) - 3.0).abs() < 0.001);
        let inner = r.inset(5.0, 4.0);
        assert!((inner.w - 90.0).abs() < 0.01);
        assert!((inner.h - 32.0).abs() < 0.01);
    }
}

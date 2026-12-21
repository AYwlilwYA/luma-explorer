//! 无底图标与开始菜单列表的共用反馈。

use crate::{HoverDeck, RectF, Rgba, RipplePool, click_feedback::ClickSurface};

#[derive(Default)]
pub struct Interaction {
    deck: HoverDeck<usize>,
    active: HoverDeck<usize>,
    slots: Vec<ClickSurface>,
    pub background: Option<ClickSurface>,
    pub ink: RipplePool,
}

impl Interaction {
    pub fn begin(&mut self, hovered: Option<usize>) {
        self.slots.clear();
        self.background = None;
        self.deck.set_hovered(hovered);
    }

    pub fn begin_dock(&mut self, hovered: Option<usize>, active: Option<usize>) {
        self.begin(hovered);
        self.active.set_hovered(active);
    }

    pub fn active(&self, key: usize) -> f32 {
        self.active.hover_amount(key)
    }

    pub fn register(&mut self, rect: RectF, radius: f32) {
        if rect.w > 1. && rect.h > 1. {
            self.slots.push(ClickSurface::new(rect, radius));
        }
    }

    pub fn surface_at(&self, x: f32, y: f32) -> Option<ClickSurface> {
        self.slots.iter().rev().find(|s| s.contains(x, y)).copied()
    }

    pub fn hover(&self, key: usize) -> f32 {
        self.deck.hover_amount(key)
    }

    pub fn tick(&mut self, dt: f32) -> bool {
        let moving = self.deck.is_animating() || self.active.is_animating();
        self.active.tick(dt);
        self.deck.tick(dt);
        self.ink.tick_ink(dt) || moving
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Feedback {
    pub glow: f32,
    pub dy: f32,
}

impl Feedback {
    pub fn new(hover: f32, press: f32) -> Self {
        let dy = press.clamp(0., 1.);
        Self { glow: hover.clamp(0., 1.) * 0.075 + dy * 0.055, dy }
    }

    pub fn pointer(hover: f32, pressed: bool) -> Self {
        Self::new(hover, if pressed { 1. } else { 0. })
    }
}

#[derive(Clone, Copy)]
pub struct StartButton {
    pub surface: ClickSurface,
}

impl StartButton {
    pub fn new(height: f32, bottom: bool) -> Self {
        let (x, side, min_y, radius) = if bottom {
            (14.5, (height - 10.).clamp(28., 36.), 4., 10.)
        } else {
            (8., (height - 6.).clamp(24., 34.), 3., 7.)
        };
        let y = ((height - side) * 0.5).max(min_y);
        Self { surface: ClickSurface::new(RectF::new(x, y, side, side), radius) }
    }

    // 沿屏幕边缘保留四个 DIP 的水平容差。
    pub fn hit_x(self, x: f32) -> bool {
        let r = self.surface.rect;
        x >= (r.x - 4.).max(0.) && x < r.right() + 4.
    }

    pub fn panes(self, dpi: f32, dy: f32) -> [RectF; 4] {
        let r = self.surface.rect;
        let scale = dpi.max(96.) / 96.;
        let size = (r.w * 0.56).clamp(14., 20.) * scale;
        let gap = (size / 14.).round().max(1.);
        let edge = ((size - gap) * 0.5).round().max(1.);
        let half = edge + gap * 0.5;
        let x = ((r.x + r.w * 0.5) * scale - half).round();
        let y = ((r.y + r.h * 0.5 + dy) * scale - half).round();
        std::array::from_fn(|i| RectF::new(
            (x + (i % 2) as f32 * (edge + gap)) / scale,
            (y + (i / 2) as f32 * (edge + gap)) / scale,
            edge / scale, edge / scale))
    }

    pub fn foreground(bg: Rgba) -> Rgba {
        let channel = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
        let luminance = 0.2126 * channel(bg.r) + 0.7152 * channel(bg.g) + 0.0722 * channel(bg.b);
        let v = if luminance > 0.179 { 0. } else { 1. };
        Rgba::new(v, v, v, 1.)
    }

    #[cfg(windows)]
    pub fn draw(self, c: &LumaCanvas, p: &LumaPalette, bg: Rgba, dpi: f32, fx: Feedback, alpha: f32) {
        c.draw_flat_feedback(self.surface.rect, self.surface.radius, p, fx, alpha);
        let color = Self::foreground(bg).mul_alpha(alpha);
        for pane in self.panes(dpi, fx.dy) {
            c.fill_rect(pane, color);
        }
    }
}

#[derive(Clone, Copy)]
pub enum Row<'a> {
    Header,
    Folder(bool),
    Application,
    Search { badge: &'a str, detail: &'a str },
}

impl Row<'_> {
    pub fn bounds(self, slot: RectF, indented: bool) -> RectF {
        if matches!(self, Self::Search { .. }) {
            return slot.inset(0., 2.);
        }
        let x = if indented { 18. } else { 2. };
        let y = if matches!(self, Self::Header) { 2. } else { 1.5 };
        RectF::new(slot.x + x, slot.y + y, (slot.w - x - 6.).max(0.), (slot.h - 2. * y).max(0.))
    }

    pub fn radius(self) -> f32 {
        match self {
            Self::Search { .. } => 8.,
            Self::Header => 6.,
            _ => 7.,
        }
    }
}

pub fn clipped(rect: RectF, viewport: RectF) -> Option<RectF> {
    let x = rect.x.max(viewport.x);
    let y = rect.y.max(viewport.y);
    let w = rect.right().min(viewport.right()) - x;
    let h = rect.bottom().min(viewport.bottom()) - y;
    (w > 0. && h > 0.).then_some(RectF::new(x, y, w, h))
}

#[cfg(windows)]
use crate::{LumaCanvas, LumaPalette, TextStyle, icons::{LumaIcon, d2d::draw_icon}};

#[cfg(windows)]
impl LumaCanvas {
    pub fn draw_flat_feedback(&self, rect: RectF, radius: f32, p: &LumaPalette, state: Feedback, alpha: f32) {
        let amount = state.glow * alpha.clamp(0., 1.);
        if amount > 0.0005 {
            self.fill_rounded(rect, radius, p.text_primary.with_alpha(amount));
        }
    }

    pub fn draw_flat_selection(&self, row: RectF, p: &LumaPalette, alpha: f32) {
        let cy = row.y + row.h * 0.5;
        self.fill_rounded(RectF::new(row.x + 1., cy - 8., 2.5, 16.), 1.25, p.accent.mul_alpha(alpha));
    }

    pub fn draw_flat_dock_panel(&self, r: RectF, p: &LumaPalette, alpha: f32) {
        self.fill_rounded(r, 16., p.pill_bg.mul_alpha(alpha));
        self.stroke_rounded(r, 16., 1., p.card_border_hover.mul_alpha(alpha));
        self.fill_rect(RectF::new(r.x + 16., r.y + 0.8, (r.w - 32.).max(0.), 1.), p.specular_top.mul_alpha(alpha));
    }

    pub fn draw_flat_indicator(&self, cx: f32, bottom: f32, active: bool, p: &LumaPalette, alpha: f32) {
        let w = if active { 12. } else { 5. };
        let color = if active { p.accent } else { p.text_secondary };
        self.fill_rounded(RectF::new(cx - w * 0.5, bottom - 4.5, w, 2.5), 1.25, color.mul_alpha(alpha));
    }

    pub fn draw_flat_symbol(&self, rect: RectF, symbol: LumaIcon, color: Rgba) {
        draw_icon(&self.target, &self.brush, symbol, rect.x + rect.w * 0.5,
            rect.y + rect.h * 0.5, rect.w.min(rect.h) * 0.86, color);
    }

    pub fn draw_unknown_app(&self, rect: RectF, p: &LumaPalette, alpha: f32) {
        self.draw_flat_symbol(rect, LumaIcon::ViewGrid, p.text_secondary.mul_alpha(alpha));
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_flat_row(&self, r: RectF, kind: Row<'_>, title: &str, selected: bool,
        p: &LumaPalette, state: Feedback, alpha: f32, icon: impl FnOnce(RectF) -> bool) {
        if r.w <= 0. || r.h <= 0. || alpha <= 0. { return; }
        self.push_clip(r);
        self.draw_flat_feedback(r, kind.radius(), p, state, alpha);
        self.draw_proximity_reveal(r.inset(0.6, 0.6), kind.radius(), p, alpha, false);
        let body = r.translate(0., state.dy);
        let cy = body.y + body.h * 0.5;
        let accent = p.accent.mul_alpha(alpha);
        let text = p.text_primary.mul_alpha(alpha);
        let muted = p.text_secondary.mul_alpha(alpha);
        if selected {
            self.draw_flat_selection(r, p, alpha);
        }
        let (start, end) = match kind {
            Row::Header => (8., 4.),
            Row::Search { badge, detail } => {
                let dst = RectF::new(body.x + 8., cy - 10., 20., 20.);
                if !icon(dst) {
                    let symbol = match badge {
                        "项目" => LumaIcon::Folder,
                        "计算" | "剪贴板" => LumaIcon::Copy,
                        "系统" => LumaIcon::Settings,
                        _ => LumaIcon::ViewGrid,
                    };
                    self.draw_flat_symbol(dst, symbol, muted);
                }
                self.draw_text_vcenter(badge, RectF::new(body.x + 36., body.y, 34., body.h),
                    TextStyle::Caption, accent);
                if body.w >= 320. {
                    self.draw_text_vcenter(detail, RectF::new(body.right() - 136., body.y, 126., body.h),
                        TextStyle::Caption, muted);
                    (72., 140.)
                } else {
                    (72., 6.)
                }
            }
            Row::Folder(expanded) => {
                self.draw_flat_symbol(RectF::new(body.x + 7., cy - 10., 20., 20.), LumaIcon::Folder, accent);
                let x = body.right() - 14.;
                let pts = if expanded {
                    [(x - 4., cy - 2.), (x, cy + 2.), (x + 4., cy - 2.)]
                } else {
                    [(x - 2., cy - 4.), (x + 2., cy), (x - 2., cy + 4.)]
                };
                for pair in pts.windows(2) {
                    self.draw_line(pair[0].0, pair[0].1, pair[1].0, pair[1].1, 1.4, muted);
                }
                (36., 26.)
            }
            Row::Application => {
                let dst = RectF::new(body.x + 8., cy - 10., 20., 20.);
                if !icon(dst) { self.draw_unknown_app(dst, p, alpha); }
                (36., 4.)
            }
        };
        if body.w > start + end {
            let header = matches!(kind, Row::Header);
            self.draw_text_vcenter(title, RectF::new(body.x + start, body.y, body.w - start - end, body.h),
                if header || selected { TextStyle::BodyBold } else { TextStyle::Body },
                if header { accent } else { text });
        }
        self.pop_clip();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_button_monochrome_panes_are_equal_centered_and_pixel_aligned() {
        assert_eq!(StartButton::foreground(Rgba::from_u8(23, 32, 47, 255)), Rgba::new(1., 1., 1., 1.));
        assert_eq!(StartButton::foreground(Rgba::from_u8(239, 245, 247, 255)), Rgba::new(0., 0., 0., 1.));
        for dpi in [96., 120., 144., 168., 192.] {
            for bottom in [false, true] {
                let b = StartButton::new(if bottom { 48. } else { 34. }, bottom);
                let scale = dpi / 96.;
                let panes = b.panes(dpi, 0.);
                let cell = panes[0];
                let last = panes[3];
                for r in panes {
                    assert_eq!(r.w, cell.h);
                    assert_eq!(r.w, r.h);
                    for edge in [r.x, r.y, r.right(), r.bottom()] {
                        assert!((edge * scale - (edge * scale).round()).abs() < 0.001);
                    }
                }
                let gap = last.x - cell.right();
                assert!(gap > 0. && (last.y - cell.bottom() - gap).abs() < 0.001);
                let r = b.surface.rect;
                assert!((cell.x + last.right() - r.x - r.right()).abs() * scale <= 1.001);
                assert!((cell.y + last.bottom() - r.y - r.bottom()).abs() * scale <= 1.001);
                assert!(!b.hit_x(80.));
            }
        }
    }

    #[test]
    fn flat_feedback_idle_has_no_chrome_and_press_sinks_once() {
        assert_eq!(Feedback::pointer(0., false), Feedback { glow: 0., dy: 0. });
        let mid = Feedback::new(0.5, 0.);
        assert!(mid.glow > 0. && mid.glow < Feedback::new(1., 0.).glow);
        let down = Feedback::pointer(1., true);
        assert_eq!(down.dy, 1.);
        assert!(down.glow > mid.glow && down.glow < 0.15);
    }

    #[test]
    fn flat_rows_share_start_geometry_and_clip_partial_entries() {
        let slot = RectF::new(12., 20., 208., 32.);
        let app = Row::Application.bounds(slot, false);
        assert_eq!(app, RectF::new(14., 21.5, 200., 29.));
        let nested = Row::Application.bounds(slot, true);
        assert_eq!(nested.x - app.x, 16.);
        assert_eq!(nested.right(), app.right());
        assert_eq!(clipped(app, RectF::new(0., 41., 500., 40.)).unwrap().h, 9.5);
        assert!(clipped(app, RectF::new(0., 51., 500., 10.)).is_none());
        assert_eq!(Row::Application.bounds(RectF::default(), true).h, 0.);
    }

    #[test]
    fn flat_hit_uses_last_drawn_slot_and_resets_on_new_frame() {
        let mut s = Interaction::default();
        s.begin(None);
        s.register(RectF::new(10., 1., 24., 24.), 6.);
        s.register(RectF::new(24., 3., 24., 24.), 9.);
        assert_eq!(s.surface_at(25., 8.).unwrap().radius, 9.);
        assert!(s.surface_at(4., 12.).is_none());
        s.begin(None);
        assert!(s.surface_at(25., 8.).is_none());
        assert!(!s.tick(0.016));
    }
}

#[cfg(all(test, windows))]
mod offscreen {
    use super::*;
    use crate::tray_drag::{TrayBitmaps, TrayIconVisual, draw_glyph};
    use windows::Win32::{
        Graphics::{
            Direct2D::Common::*, Direct2D::*, DirectWrite::*,
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM, Imaging::*,
        },
        System::Com::*,
    };

    #[test]
    fn start_wic_has_four_crisp_panes_and_no_ink_in_dock_corridor() -> windows::core::Result<()> {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            let result = start_frames();
            CoUninitialize();
            result
        }
    }

    fn start_frames() -> windows::core::Result<()> {
        unsafe {
            let wic: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            for (dpi, palette) in [(96., LumaPalette::dark()), (144., LumaPalette::light()), (192., LumaPalette::dark())] {
                let scale = dpi / 96.0_f32;
                let (w, h) = ((240. * scale) as u32, (48. * scale) as u32);
                let bitmap = wic.CreateBitmap(w, h, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)?;
                let props = D2D1_RENDER_TARGET_PROPERTIES {
                    r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: dpi, dpiY: dpi, ..Default::default()
                };
                let target = factory.CreateWicBitmapRenderTarget(&bitmap, &props)?;
                let canvas = LumaCanvas::from_render_target(factory.clone(), write.clone(), target.clone())?;
                let button = StartButton::new(48., true);
                let r = button.surface.rect;
                let sections = crate::edge_shelf::BarSections::new(240., (r.x, r.right()), 176., true);
                let mut pixels = vec![0u8; (4 * w * h) as usize];
                canvas.begin_draw(Rgba::new(0., 0., 0., 0.));
                button.draw(&canvas, &palette, palette.window_bg, dpi, Feedback::new(0., 0.), 1.);
                canvas.end_draw()?;
                bitmap.CopyPixels(std::ptr::null(), 4 * w, &mut pixels)?;
                let panes = button.panes(dpi, 0.);
                let side = (panes[0].w * scale).round() as usize;
                let color = if palette.is_dark { 255 } else { 0 };
                let mut opaque = 0;
                for px in pixels.chunks_exact(4).filter(|px| px[3] != 0) {
                    assert_eq!(px, &[color, color, color, 255]);
                    opaque += 1;
                }
                assert_eq!(opaque, 4 * side * side);
                let body = RectF::new(6., 2., 228., 44.);
                let slot = RectF::new(98., 4., 44., 40.);
                let sample = |active, hover| -> windows::core::Result<Vec<u8>> {
                    canvas.begin_draw(Rgba::new(0., 0., 0., 0.));
                    canvas.draw_dock_uplight(body, 14., slot, palette.accent, active, hover, 1.);
                    canvas.end_draw()?;
                    let mut data = vec![0u8; (4 * w * h) as usize];
                    bitmap.CopyPixels(std::ptr::null(), 4 * w, &mut data)?;
                    Ok(data)
                };
                let idle = sample(0., 0.)?;
                let hover = sample(0., 1.)?;
                let active = sample(1., 0.)?;
                let both = sample(1., 1.)?;
                let at = |img: &[u8], x: f32, y: f32| {
                    img[((y * scale) as usize * w as usize + (x * scale) as usize) * 4 + 3]
                };
                assert!(idle.iter().all(|&v| v == 0));
                assert!(at(&hover, 120., 44.) > at(&hover, 120., 22.));
                assert!(at(&active, 120., 44.) > at(&hover, 120., 44.));
                assert!(at(&both, 120., 44.) > at(&active, 120., 44.));
                assert_eq!(at(&both, 120., 47.), 0);
                assert_eq!(at(&both, 54., 44.), 0);
                canvas.begin_draw(Rgba::new(0., 0., 0., 0.));
                canvas.draw_shelf_frame(body, &palette, dpi, false);
                canvas.end_draw()?;
                let mut frame = vec![0u8; (4 * w * h) as usize];
                bitmap.CopyPixels(std::ptr::null(), 4 * w, &mut frame)?;
                for (x, y) in [(6., 2.), (233., 2.), (6., 45.), (233., 45.)] {
                    assert_eq!(at(&frame, x, y), 0);
                }
                assert!(at(&frame, 120., 22.) > 240);
                if crate::current_motion_budget().level >= 2 {
                    use crate::RippleLayer;
                    let card = ClickSurface::new(RectF::new(8., 2., 220., 44.), 12.);
                    let control = ClickSurface::new(RectF::new(140., 8., 78., 32.), 14.);
                    for (surface, point, layer) in [
                        (control, (145., 16.), RippleLayer::Top),
                        (control, (210., 23.), RippleLayer::Overlay),
                        (card, (105., 10.), RippleLayer::Mid),
                        (ClickSurface::new(RectF::new(0., 0., 240., 48.), 0.), (5., 20.), RippleLayer::Base),
                    ] {
                        let mut actual = RipplePool::default();
                        let mut studio = RipplePool::default();
                        actual.hold_ink_layer(point, surface, layer);
                        let rect = surface.rect;
                        studio.trigger_layered(point.0, point.1, 160., layer, rect.x, rect.y, rect.w, rect.h, surface.radius);
                        assert_eq!(actual.ripples.len(), 1);
                        for frame in 0..28 {
                            if frame == 9 { studio.release_all(); actual.release_all(); }
                            studio.tick(0.04);
                            actual.tick_ink(0.04);
                            if ![1, 8, 15, 27].contains(&frame) { continue; }
                            let render = |reference: bool| -> windows::core::Result<Vec<u8>> {
                                canvas.begin_draw(Rgba::new(0., 0., 0., 0.));
                                if reference { canvas.draw_ripples_for_layer(&studio, layer, &palette, 1.); }
                                else { canvas.draw_ink(&actual, &palette, 1.); }
                                canvas.end_draw()?;
                                let mut bytes = vec![0u8; (4 * w * h) as usize];
                                bitmap.CopyPixels(std::ptr::null(), 4 * w, &mut bytes)?;
                                Ok(bytes)
                            };
                            let pixels = render(false)?;
                            assert!(pixels == render(true)?, "dpi={dpi} layer={layer:?} frame={frame}");
                            let mut painted = 0;
                            for (idx, px) in pixels.chunks_exact(4).enumerate().filter(|(_, p)| p[3] > 0) {
                                let x = ((idx % w as usize) as f32 + 0.5) / scale;
                                let y = ((idx / w as usize) as f32 + 0.5) / scale;
                                assert!(rect.inset(surface.radius, surface.radius).distance_to_point(x, y) <= surface.radius + 1. / scale,
                                    "outside {layer:?} at {x} {y} alpha={}", px[3]);
                                painted += 1;
                            }
                            if frame == 8 { assert!(painted > 0); }
                            if frame == 27 { assert_eq!(painted, 0); }
                        }
                    }
                }
                for point in [(54., 0.), (49., 23.)] {
                    let mut pool = RipplePool::default();
                    pool.press_bar_ink(point, Some(button.surface));
                    for _ in 0..5 { pool.tick_ink(0.04); }
                    canvas.begin_draw(Rgba::new(0., 0., 0., 0.));
                    for ((l, right), radius) in [(sections.start, 14.), (sections.status, 16.)] {
                        let clip = ClickSurface::new(RectF::new(l, 0.5, right - l, 47.), radius);
                        canvas.draw_bar_ink(&pool, &palette, clip);
                    }
                    canvas.end_draw()?;
                    bitmap.CopyPixels(std::ptr::null(), 4 * w, &mut pixels)?;
                    let mut visible = 0;
                    for (index, pixel) in pixels.chunks_exact(4).enumerate() {
                        if pixel[3] == 0 { continue; }
                        visible += 1;
                        let x = (index % w as usize) as f32;
                        assert!(x >= (r.x * scale).floor() && x < (r.right() * scale).ceil());
                    }
                    if crate::current_motion_budget().level > 0 { assert!(visible > 0); }
                }
            }
            Ok(())
        }
    }

    #[test]
    fn flat_wic_idle_is_transparent_and_fallback_is_label_independent() -> windows::core::Result<()> {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            let result = frames();
            CoUninitialize();
            result
        }
    }

    fn frames() -> windows::core::Result<()> {
        unsafe {
            let wic: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            for (dpi, p) in [(96., LumaPalette::dark()), (144., LumaPalette::light()), (192., LumaPalette::dark())] {
                let side = (48.0_f32 * dpi / 96.).round() as u32;
                let bitmap = wic.CreateBitmap(side, side, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)?;
                let props = D2D1_RENDER_TARGET_PROPERTIES {
                    r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: dpi,
                    dpiY: dpi,
                    ..Default::default()
                };
                let target = factory.CreateWicBitmapRenderTarget(&bitmap, &props)?;
                let c = LumaCanvas::from_render_target(factory.clone(), write.clone(), target.clone())?;
                let frame = |h: f32, down: bool, label: Option<&str>| -> windows::core::Result<Vec<u8>> {
                    target.BeginDraw();
                    target.Clear(Some(&D2D1_COLOR_F::default()));
                    let fx = Feedback::pointer(h, down);
                    c.draw_flat_feedback(RectF::new(4., 4., 40., 40.), 9., &p, fx, 1.);
                    if let Some(name) = label {
                        let app = TrayIconVisual {
                            id: 1, label: name.into(), icon_key: None,
                            hovered: false, system: None, module: None,
                        };
                        draw_glyph(&c, &p, &TrayBitmaps::new(), &app, RectF::new(14., 14., 20., 20.), 1.);
                    }
                    target.EndDraw(None, None)?;
                    let mut pixels = vec![0u8; (4 * side * side) as usize];
                    bitmap.CopyPixels(std::ptr::null(), side * 4, &mut pixels)?;
                    Ok(pixels)
                };
                let opacity = |v: &[u8]| v.chunks_exact(4).map(|px| u64::from(px[3])).sum::<u64>();
                assert_eq!(opacity(&frame(0., false, None)?), 0);
                let half = opacity(&frame(0.5, false, None)?);
                let full = opacity(&frame(1., false, None)?);
                let down = opacity(&frame(1., true, None)?);
                assert!(half > 0 && half < full && full < down);
                let missing = frame(0., false, Some("Missing"))?;
                assert!(opacity(&missing) > 0);
                assert!(missing == frame(0., false, Some("未知应用"))?);
                assert_eq!(opacity(&frame(0., false, None)?), 0);
            }
            Ok(())
        }
    }
}

//! 窗口切换器的分页、投影布局和无快照身份卡。
use crate::RectF;

pub fn page(w: f32, h: f32, count: usize, selected: usize) -> std::ops::Range<usize> {
    let cols = ((w.max(640.) * 0.485 - 32.) / 72.).floor() as usize;
    let rows = ((h.max(420.) - 144.) / 116.).floor() as usize;
    let capacity = cols.saturating_mul(rows).clamp(1, shell_core::alt_tab::MAX_PAGE_PREVIEWS);
    let start = selected.min(count.saturating_sub(1)) / capacity * capacity;
    start..(start + capacity).min(count)
}

pub const TILT: f32 = 0.98;
pub const CAMERA: f32 = 960.;

pub fn shelf(w: f32, h: f32, count: usize) -> Vec<(RectF, usize)> {
    if count == 0 { return Vec::new(); }
    let width = w * 0.485 - 32.;
    let height = h - 160.;
    let max_cols = ((width / 72.).floor() as usize).max(1);
    let rows = count.div_ceil(max_cols).max(if count > 7 { 2 } else { 1 });
    let cols = count.div_ceil(rows);
    let pitch_y = ((height + 16.) / rows as f32).min(if rows == 1 { 496. } else { 356. });
    let card_h = (pitch_y - 16.).max(1.);
    let face_w = (width / cols as f32 - 8.).max(1.);
    // 根据投影宽度反推卡片宽度，避免邻卡遮住身份信息。
    let card_w = (face_w / (TILT.cos() - face_w * TILT.sin() / CAMERA).max(0.01))
        .min(card_h * 1.6).min(540.);
    let visible = card_w * TILT.cos() / (1. + card_w * TILT.sin() / CAMERA);
    let pitch_x = (width / cols as f32).min(visible + 24.);
    (0..count).map(|i| {
        let (row, col) = (i / cols, i % cols);
        let n = (count - row * cols).min(cols);
        let cx = 24. + width * 0.5 + (col as f32 - (n - 1) as f32 * 0.5) * pitch_x;
        let cy = h * 0.5 + (row as f32 - (rows - 1) as f32 * 0.5) * pitch_y;
        (RectF::new(cx + visible * 0.5 - card_w, cy - card_h * 0.5, card_w, card_h), col)
    }).collect()
}

pub fn group_rect(w: f32, count: usize, i: usize) -> RectF {
    let n = count.clamp(1, 8) as f32;
    let pitch = ((w - 24.) / n).min(132.);
    RectF::new((w - pitch * n) * 0.5 + i as f32 * pitch + 4., 28., pitch - 8., 36.)
}

#[derive(Clone, Copy, Debug)]
pub struct IdentityLayout {
    pub badge: RectF,
    pub icon: RectF,
    pub title: RectF,
    pub app: Option<RectF>,
}

pub fn identity_layout(face: RectF, show_app: bool) -> IdentityLayout {
    let show_app = show_app && face.h >= 156. && face.w >= 150.;
    let labels = if show_app { 46. } else { 26. };
    let side = (face.w - 10.).min(face.h - labels - 8.).clamp(12., 76.);
    let x = face.x + (face.w - side) * 0.5;
    let y = face.y + (face.h - side - labels) * 0.5;
    let badge = RectF::new(x, y, side, side);
    let title = RectF::new(face.x + 3., badge.bottom() + 4., face.w - 6., 22.);
    IdentityLayout {
        badge,
        icon: badge.inset(side * 0.13, side * 0.13),
        title,
        app: show_app.then(|| title.translate(0., 20.)),
    }
}

#[cfg(windows)]
impl crate::LumaCanvas {
    pub fn draw_switcher_identity(
        &self, face: RectF, app: &str, title: &str, palette: &crate::LumaPalette, alpha: f32,
        draw_icon: impl FnOnce(RectF) -> bool,
    ) {
        use crate::TextStyle;
        let title = if title.trim().is_empty() { app } else { title };
        let layout = identity_layout(face, !app.is_empty() && title != app);
        let radius = (layout.badge.w * 0.22).min(14.);
        self.fill_rounded(layout.badge, radius, palette.card_hover.mul_alpha(alpha));
        self.stroke_rounded(layout.badge, radius, 1., palette.card_border_hover.mul_alpha(alpha));
        if !draw_icon(layout.icon) {
            let initial = app.chars().chain(title.chars()).find(|c| c.is_alphanumeric())
                .unwrap_or('□').to_uppercase().to_string();
            self.draw_text_centered(&initial, layout.icon, TextStyle::BodyBold, palette.text_primary.mul_alpha(alpha));
        }
        self.draw_text_vcenter(title, layout.title, TextStyle::BodyBold, palette.text_primary.mul_alpha(alpha));
        if let Some(r) = layout.app {
            self.draw_text_vcenter(app, r, TextStyle::Caption, palette.text_secondary.mul_alpha(alpha));
        }
    }

    pub fn draw_switcher_group(
        &self, bounds: RectF, label: &str, hovered: bool, palette: &crate::LumaPalette,
        draw_icon: impl FnOnce(RectF) -> bool,
    ) {
        let bg = if hovered { palette.card_hover } else { palette.card_bg };
        self.fill_rounded(bounds, 10., bg.with_alpha(0.94));
        self.stroke_rounded(bounds, 10., 1., if hovered { palette.card_border_hover } else { palette.card_border });
        let has_icon = draw_icon(RectF::new(bounds.x + 9., bounds.y + 9., 18., 18.));
        let start = if has_icon { 32. } else { 9. };
        self.draw_text_vcenter(label, RectF::new(bounds.x + start, bounds.y, bounds.w - start - 8., bounds.h),
            crate::TextStyle::Caption, palette.text_primary);
    }

    pub fn draw_switcher_status(&self, w: f32, h: f32, label: &str, palette: &crate::LumaPalette) {
        let width = (w * 0.68).clamp(480., 1100.).min(w - 24.);
        let r = RectF::new((w - width) * 0.5, h - 68., width, 42.);
        self.fill_rounded(r, 12., palette.card_bg.with_alpha(0.94));
        self.stroke_rounded(r, 12., 1., palette.card_border);
        self.draw_text_vcenter(label, r.inset(16., 0.), crate::TextStyle::Body, palette.text_primary);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alttab_projected_identities_fit_every_page_without_overlap() {
        for (w, h) in [(640.,420.), (1024.,576.), (1280.,720.), (1366.,768.), (1920.,1080.), (2560.,1440.)] {
            for n in (1..=50).chain([84, 152, 288]) {
                let range = page(w, h, n, n - 1);
                assert!(range.contains(&(n - 1)));
                if w == 2560. && n <= 84 { assert_eq!(range, 0..n); }
                let mut edge = 0.;
                for (rect, col) in shelf(w, h, range.len()) {
                    let scale = 1. / (1. + rect.w * TILT.sin() / CAMERA);
                    let fw = rect.w * TILT.cos() * scale;
                    let fh = rect.h * scale;
                    let face = RectF::new(rect.right() - fw, rect.y + (rect.h - fh) * 0.5, fw, fh);
                    let layout = identity_layout(face, true);
                    assert!(col == 0 || face.x > edge);
                    assert!(face.x > 0. && face.right() < w / 2.);
                    assert!(face.y > 64. && face.bottom() < h - 68.);
                    assert!(layout.icon.w >= 20. && layout.badge.y >= face.y);
                    assert!(layout.title.w >= 42. && layout.title.bottom() <= face.bottom() + 0.01);
                    edge = face.right();
                }
            }
        }
    }
}

#[cfg(all(test, windows))]
mod offscreen {
    use super::*;
    use crate::{LumaCanvas, LumaPalette};
    use windows::Win32::{
        Graphics::{
            Direct2D::Common::*, Direct2D::*, DirectWrite::*,
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM, Imaging::*,
        },
        System::Com::*,
    };

    #[test]
    fn alttab_wic_first_frame_identity_pixels() -> windows::core::Result<()> {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            let result = frames();
            CoUninitialize();
            result
        }
    }

    fn frames() -> windows::core::Result<()> {
        unsafe {
            let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            for (w, h, dpi, n, palette) in [
                (2560., 1440., 96., 84, LumaPalette::dark()),
                (1280., 720., 144., 24, LumaPalette::light()),
            ] {
                let scale: f32 = dpi / 96.;
                let px = (w * scale * 0.5) as u32;
                let py = (h * scale) as u32;
                let bitmap = wic.CreateBitmap(px, py, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)?;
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
                let mut regions = Vec::new();
                target.BeginDraw();
                target.Clear(Some(&palette.window_bg.to_d2d()));
                for (i, (r, _)) in shelf(w, h, n).into_iter().enumerate() {
                    let z = 1. / (1. + r.w * TILT.sin() / CAMERA);
                    let fw = r.w * TILT.cos() * z;
                    let face = RectF::new(r.right() - fw, r.y + r.h * (1. - z) * 0.5, fw, r.h * z);
                    canvas.fill_rounded(face, 8., palette.card_bg);
                    let app = ["Luma", "Studio", "Terminal"][i % 3];
                    let title = format!("{:02} 窗口", i + 1);
                    canvas.draw_switcher_identity(face, app, &title, &palette, 1., |_| false);
                    regions.push(identity_layout(face, true));
                }
                target.EndDraw(None, None)?;
                let mut pixels = vec![0u8; (4 * px * py) as usize];
                bitmap.CopyPixels(std::ptr::null(), 4 * px, &mut pixels)?;
                let ink = |r: RectF| {
                    let mut count = 0;
                    for y in (r.y * scale).ceil() as u32..(r.bottom() * scale) as u32 {
                        for x in (r.x * scale).ceil() as u32..(r.right() * scale) as u32 {
                            let b = pixels[((y * px + x) * 4) as usize];
                            if (palette.is_dark && b > 130) || (!palette.is_dark && b < 130) { count += 1; }
                        }
                    }
                    count
                };
                let icons = regions.iter().filter(|r| ink(r.icon) > 5).count();
                let titles = regions.iter().filter(|r| ink(r.title) > 8).count();
                println!("alttab_wic dpi={dpi} cards={n} icons={icons} titles={titles}");
                if let Some(dir) = std::env::var_os("LUMA_WIC_DIR").filter(|d| !d.is_empty()) {
                    let dir = std::path::PathBuf::from(dir);
                    std::fs::create_dir_all(&dir).unwrap();
                    std::fs::write(dir.join(format!("alttab-{dpi}-identity-{px}x{py}.bgra")), pixels).unwrap();
                }
                assert_eq!((icons, titles), (n, n));
            }
        }
        Ok(())
    }
}

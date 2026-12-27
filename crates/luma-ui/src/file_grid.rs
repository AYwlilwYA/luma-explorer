//! 文件图标网格的布局、可见区域、键盘步进和缩略图。
use crate::RectF;

/// 文件行与列头共用同一份可见高度，窗格工具条已由调用方扣除。
pub const DETAILS_HEADER: f32 = 28.;
pub const ROW_INSET: f32 = 2.;

#[derive(Clone, Copy)]
pub struct FileRows {
    height: f32,
    row: f32,
    limit: f32,
}

impl FileRows {
    pub fn new(pane: f32, header: bool, row: f32, content: f32) -> Self {
        let height = (pane - if header { DETAILS_HEADER } else { 0. }).max(40.);
        Self { height, row, limit: (content + 12. - height).max(0.) }
    }

    pub fn page_rows(self) -> isize {
        (((self.height - ROW_INSET) / self.row).floor() as isize - 1).max(1)
    }

    pub fn reveal(self, y: f32, scroll: f32) -> f32 {
        let pad = ((self.height - self.row) * 0.5).clamp(0., 8.);
        let top = y + ROW_INSET;
        let lower = (top + self.row + pad - self.height).min(top);
        scroll.clamp(lower, (top - pad).max(lower)).clamp(0., self.limit)
    }

    /// 长距离跳转只动画最后两行，短距离从当前位置反向。
    pub fn start(self, current: f32, target: f32, motion: bool) -> f32 {
        if !motion { return target; }
        let span = (self.row * 2.).min(self.height * 0.35);
        current.clamp(target - span, target + span).clamp(0., self.limit)
    }
}

#[test]
fn keyboard_reveal_clears_footer_and_header() {
    for row in [28., 34., 44.] {
        for height in [90., 306., 771.] {
            for header in [false, true] {
                let view = FileRows::new(height, header, row, row * 500.);
                let end = view.reveal(row * 499., 0.);
                assert!(row * 500. + ROW_INSET - end <= view.height);
                assert_eq!(view.reveal(0., end), 0.);
                assert!(view.page_rows() >= 1);
                assert_eq!(view.start(0., end, false), end);
                assert!(end - view.start(0., end, true) <= row * 2.);
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GridKind {
    ExtraLarge,
    Large,
    Medium,
    Small,
    Tiles,
    Columns,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GridKey {
    Left,
    Right,
    Up,
    Down,
    PageUp,
    PageDown,
}

#[derive(Debug, Clone, Copy)]
pub struct FileGrid {
    pub columns: usize,
    pub cell_w: f32,
    pub cell_h: f32,
    pub image: f32,
}

impl FileGrid {
    pub fn new(kind: GridKind, width: f32) -> Self {
        let (preferred, side, row_h): (f32, f32, f32) = match kind {
            GridKind::ExtraLarge => (280., 256., 0.),
            GridKind::Large => (128., 96., 0.),
            GridKind::Medium => (96., 48., 0.),
            GridKind::Small => (150., 0., 30.),
            GridKind::Tiles => (196., 0., 56.),
            GridKind::Columns => (206., 0., 28.),
        };
        let available = (width - if side > 0. { 24. } else { 20. }).max(1.);
        let columns = (available / preferred).floor().max(1.) as usize;
        let cell_w = if side > 0. {
            (available / columns as f32).min(preferred + 24.)
        } else {
            preferred
        };
        let image = side.min((cell_w - 20.).max(1.));
        let cell_h = if side > 0. { image + 56. } else { row_h };
        Self {
            columns,
            cell_w,
            cell_h,
            image,
        }
    }

    pub fn cell(self, index: usize, left: f32, top: f32) -> RectF {
        RectF::new(
            left + 8. + (index % self.columns) as f32 * self.cell_w,
            top + 6. + (index / self.columns) as f32 * self.cell_h,
            (self.cell_w - 6.).max(1.),
            (self.cell_h - 4.).max(1.),
        )
    }

    pub fn image_rect(self, cell: RectF) -> RectF {
        if self.image == 0. {
            let size = if self.cell_h > 50. { 24. } else { 16. };
            return RectF::new(cell.x + 8., cell.y + (cell.h - size) * 0.5, size, size);
        }
        RectF::new(
            cell.x + (cell.w - self.image) * 0.5,
            cell.y + 6.,
            self.image,
            self.image,
        )
    }

    pub fn height(self, count: usize) -> f32 {
        count.div_ceil(self.columns) as f32 * self.cell_h + 16.
    }

    pub fn next(
        self,
        current: Option<usize>,
        count: usize,
        height: f32,
        key: GridKey,
    ) -> Option<usize> {
        if count == 0 {
            return None;
        }
        let Some(i) = current.filter(|&i| i < count) else {
            return Some(0);
        };
        let page = (height / self.cell_h).floor().max(1.) as usize;
        let jump = self.columns.saturating_mul(page);
        Some(match key {
            GridKey::Left => i.saturating_sub(1),
            GridKey::Right => (i + 1).min(count - 1),
            GridKey::Up => i.checked_sub(self.columns).unwrap_or(i),
            GridKey::Down if i / self.columns + 1 < count.div_ceil(self.columns) => {
                (i + self.columns).min(count - 1)
            }
            GridKey::Down => i,
            GridKey::PageUp => i.saturating_sub(jump),
            GridKey::PageDown => i.saturating_add(jump).min(count - 1),
        })
    }

    pub fn reveal(self, i: usize, count: usize, scroll: f32, height: f32) -> f32 {
        let top = (i / self.columns) as f32 * self.cell_h;
        let bottom = top + self.cell_h + 6.;
        let y = if height < self.cell_h || top < scroll {
            top
        } else if bottom > scroll + height {
            bottom - height
        } else {
            scroll
        };
        y.clamp(0., (self.height(count) - height).max(0.))
    }

    pub fn thumbnail_px(self, scale: f32) -> i32 {
        let pixels = self.image * scale.max(1.);
        [64, 128, 256, 512]
            .into_iter()
            .find(|&v| v as f32 >= pixels)
            .unwrap_or(512)
    }
}

pub fn contain(bounds: RectF, w: u32, h: u32) -> Option<RectF> {
    if w == 0 || h == 0 || bounds.w <= 0. || bounds.h <= 0. {
        return None;
    }
    let ratio = (bounds.w / w as f32).min(bounds.h / h as f32);
    let width = w as f32 * ratio;
    let height = h as f32 * ratio;
    Some(RectF::new(
        bounds.x + (bounds.w - width) * 0.5,
        bounds.y + (bounds.h - height) * 0.5,
        width,
        height,
    ))
}

// 系统图标按原生像素居中，真实缩略图使用完整槽位。
fn fit_bitmap(bounds: RectF, w: u32, h: u32, icon_scale: Option<f32>) -> Option<RectF> {
    let fitted = contain(bounds, w, h)?;
    let Some(scale) = icon_scale else { return Some(fitted); };
    let scale = scale.max(1.);
    let width = fitted.w.min(w as f32 / scale);
    let height = fitted.h.min(h as f32 / scale);
    let snap = |v: f32| (v * scale).round() / scale;
    Some(RectF::new(
        snap(bounds.x + (bounds.w - width) * 0.5),
        snap(bounds.y + (bounds.h - height) * 0.5),
        width,
        height,
    ))
}

#[cfg(windows)]
pub struct FileTile<'a> {
    pub label: &'a str,
    pub fallback: crate::icons::LumaIcon,
    pub icon_scale: Option<f32>,
    pub bitmap: Option<(&'a windows::Win32::Graphics::Direct2D::ID2D1Bitmap, f32)>,
    pub selected: bool,
    pub primary: bool,
    pub hover: f32,
    pub press: f32,
}

#[cfg(windows)]
impl FileGrid {
    pub fn draw(
        self,
        c: &crate::LumaCanvas,
        p: &crate::LumaPalette,
        cell: RectF,
        tile: FileTile<'_>,
    ) -> [RectF; 2] {
        use crate::icons::d2d::draw_icon;
        use windows::Win32::Graphics::{
            Direct2D::{D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE},
            DirectWrite::{DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_WORD_WRAPPING_WRAP},
        };
        let pressed = tile.press.clamp(0., 1.);
        let a = if tile.selected {
            0.21 + 0.07 * tile.hover
        } else {
            0.10 * tile.hover
        };
        if a > 0. || tile.primary || pressed > 0. {
            c.fill_rounded(cell, 7., p.accent.with_alpha(a + 0.08 * pressed));
            c.stroke_rounded(
                cell,
                7.,
                if tile.primary { 1.5 } else { 1. },
                p.accent
                    .with_alpha(if tile.primary { 0.94 } else { a * 1.8 }),
            );
        }
        c.draw_file_reveal(cell, 7., p, tile.hover, 1.);
        let mut picture = self.image_rect(cell);
        // 照片和视频保持构图及命中区稳定，按压反馈由卡片底色、边框与微光承担。
        let thumbnail = tile.bitmap.is_some() && tile.icon_scale.is_none();
        if !thumbnail && crate::current_motion_budget().allows_physics_transform {
            picture.y += pressed - tile.hover * 1.5 * (1. - pressed);
        }
        let mut image_hit = picture;
        if let Some((bmp, alpha)) = tile.bitmap {
            let sz = unsafe { bmp.GetPixelSize() };
            if let Some(dst) = fit_bitmap(picture, sz.width, sz.height, tile.icon_scale) {
                image_hit = dst;
                c.draw_bitmap(bmp, dst, alpha);
            }
        } else {
            let size = picture.w.min(88.);
            image_hit = RectF::new(picture.x + (picture.w - size) / 2.,
                picture.y + (picture.h - size) / 2., size, size);
            draw_icon(
                &c.target,
                &c.brush,
                tile.fallback,
                picture.x + picture.w * 0.5,
                picture.y + picture.h * 0.5,
                picture.w.min(88.),
                p.text_secondary,
            );
        }
        if self.image == 0. {
            let start = picture.right() + 6.;
            c.draw_text_vcenter(
                tile.label,
                RectF::new(start, cell.y, (cell.right() - start - 8.).max(1.), cell.h),
                crate::TextStyle::Caption,
                p.text_primary,
            );
            let width = c.measure_text_width(tile.label, crate::TextStyle::Caption)
                .min((cell.right() - start - 8.).max(1.));
            return [image_hit, RectF::new(start, cell.y, width, cell.h)];
        }
        let label = RectF::new(
            cell.x + 5.,
            cell.y + 10. + self.image,
            (cell.w - 10.).max(1.),
            39.,
        );
        let text: Vec<_> = tile.label.encode_utf16().collect();
        unsafe {
            if let Ok(layout) = c
                .dwrite
                .CreateTextLayout(&text, &c.fmt_body, label.w, label.h)
            {
                let _ = layout.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
                let _ = layout.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
                let mut origin = D2D1_ELLIPSE::default().point;
                origin.X = label.x;
                origin.Y = label.y;
                c.brush.SetColor(&p.text_primary.to_d2d());
                c.target
                    .DrawTextLayout(origin, &layout, &c.brush, D2D1_DRAW_TEXT_OPTIONS_CLIP);
                let mut m = windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_METRICS::default();
                if layout.GetMetrics(&mut m).is_ok() {
                    return [image_hit, RectF::new(label.x + m.left, label.y + m.top,
                        m.width.min(label.w), m.height.min(label.h))];
                }
            }
        }
        [image_hit, label]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn file_grid_limits_icon_upscaling_but_keeps_full_photos() {
        let cell = RectF::new(0., 0., 256., 256.);
        let icon = fit_bitmap(cell, 32, 32, Some(1.)).unwrap();
        assert_eq!((icon.x, icon.y, icon.w, icon.h), (112., 112., 32., 32.));
        let hidpi = fit_bitmap(cell, 48, 48, Some(1.5)).unwrap();
        assert_eq!((hidpi.w, hidpi.h), (32., 32.));
        let photo = fit_bitmap(cell, 32, 16, None).unwrap();
        assert_eq!((photo.w, photo.h), (256., 128.));
    }

    #[test]
    fn file_grid_wide_tall_and_square_fit() {
        let cell = RectF::new(0., 0., 256., 256.);
        assert_eq!(
            contain(cell, 400, 100),
            Some(RectF::new(0., 96., 256., 64.))
        );
        assert_eq!(
            contain(cell, 100, 400),
            Some(RectF::new(96., 0., 64., 256.))
        );
        assert_eq!(contain(cell, 7, 7), Some(cell));
        assert_eq!(contain(cell, 0, 10), None);
    }
    #[test]
    fn file_grid_grid_keys_and_last_partial_row() {
        let g = FileGrid::new(GridKind::Large, 408.);
        assert_eq!(g.columns, 3);
        assert_eq!(g.next(Some(5), 8, 400., GridKey::Down), Some(7));
        assert_eq!(g.next(Some(7), 8, 400., GridKey::Down), Some(7));
        assert_eq!(g.next(Some(7), 8, 400., GridKey::Up), Some(4));
        assert_eq!(g.next(None, 8, 400., GridKey::Right), Some(0));
        assert_eq!(g.next(Some(0), 8, 400., GridKey::PageDown), Some(6));
        assert_eq!(g.next(None, 0, 400., GridKey::Up), None);
        let y = g.reveal(7, 8, 0., 240.);
        let r = g.cell(7, 0., -y);
        assert!(r.y >= 0. && r.bottom() <= 240.);
    }
    #[test]
    fn file_grid_limits_narrow_panes_and_requests_separate_sizes() {
        let small = FileGrid::new(GridKind::ExtraLarge, 180.);
        assert_eq!(small.columns, 1);
        assert!(small.cell(0, 0., 0.).right() <= 164.);
        let xl = FileGrid::new(GridKind::ExtraLarge, 900.);
        let large = FileGrid::new(GridKind::Large, 900.);
        assert_eq!(large.thumbnail_px(1.), 128);
        assert_eq!(xl.thumbnail_px(1.), 256);
        assert_eq!(xl.thumbnail_px(2.), 512);
    }
}

//! 顶栏托盘和隐藏图标抽屉的共享布局与拖放反馈。
use crate::RectF;

pub const TRAY_OVERFLOW_COLS: usize = 5;
pub const TRAY_OVERFLOW_CELL_DIP: f32 = 40.0;
pub const TRAY_OVERFLOW_GAP_DIP: f32 = 6.0;
pub const TRAY_OVERFLOW_PAD_DIP: f32 = 10.0;
pub const TRAY_OVERFLOW_MAX_ITEMS: usize = 40;
pub const TRAY_OVERFLOW_FOOTER_H_DIP: f32 = 28.;
pub const STRIDE: f32 = TRAY_OVERFLOW_CELL_DIP + TRAY_OVERFLOW_GAP_DIP;
pub const TRAY_OVERFLOW_WIDTH_DIP: f32 =
    2.0 * TRAY_OVERFLOW_PAD_DIP + TRAY_OVERFLOW_COLS as f32 * STRIDE - TRAY_OVERFLOW_GAP_DIP;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SystemIcon {
    Printer { problem: bool },
    Battery { percent: u8, charging: bool },
    Vpn,
    Update,
}

#[derive(Debug, Clone)]
pub struct TrayIconVisual {
    pub id: u64,
    pub label: String,
    pub icon_key: Option<u64>,
    pub hovered: bool,
    pub system: Option<SystemIcon>,
    pub module: Option<ModuleGlyph>,
}

fn drawer_label(value: &str) -> String {
    let mut label = String::new();
    let mut units = 0;
    for ch in value.trim().chars() {
        let width = if ch.is_ascii() && !matches!(ch, 'W' | 'M' | '@') { 1 } else { 2 };
        if units + width > 26 {
            label.push('…');
            break;
        }
        label.push(if ch.is_control() { ' ' } else { ch });
        units += width;
    }
    label
}

#[derive(Debug, Clone)]
pub struct ModuleGlyph {
    pub id: String,
    pub active: bool,
    pub badge: bool,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    #[default]
    Outside,
    Fold,
    Pin(usize),
}

#[derive(Debug, Default, Clone, Copy)]
pub struct Feedback {
    pub source: Option<u64>,
    pub target: Target,
    pub vacancy: Option<usize>,
    pub module_source: Option<usize>,
}

#[derive(Debug, Clone, Copy)]
pub struct Grab {
    start: (i32, i32),
    offset: (i32, i32),
    threshold: i32,
    pub icon_px: i32,
    pub active: bool,
}

impl Grab {
    pub fn new(start: (i32, i32), window: (i32, i32), icon: RectF, scale: f32) -> Self {
        let left = window.0 + (icon.x * scale).round() as i32;
        let top = window.1 + (icon.y * scale).round() as i32;
        Self {
            start,
            offset: (start.0 - left, start.1 - top),
            threshold: (4.0 * scale).round().max(1.0) as i32,
            icon_px: (icon.w * scale).round().max(1.0) as i32,
            active: false,
        }
    }
    pub fn track(&mut self, pt: (i32, i32)) -> bool {
        self.active |=
            (pt.0 - self.start.0).abs().max((pt.1 - self.start.1).abs()) >= self.threshold;
        self.active
    }
    pub fn release_target(self, commit: bool, target: Target) -> Target {
        if self.active && commit {
            target
        } else {
            Target::Outside
        }
    }

    pub fn overlay_origin(self, pt: (i32, i32), surface_px: i32) -> (i32, i32) {
        let pad = ((surface_px - self.icon_px) as f32 * 0.5).round() as i32;
        (pt.0 - self.offset.0 - pad, pt.1 - self.offset.1 - pad)
    }
}

pub type Slot = (f32, f32, f32, f32);
pub fn inset_icon(cell: RectF, size: f32) -> RectF {
    RectF::new(
        cell.x + (cell.w - size) * 0.5,
        cell.y + (cell.h - size) * 0.5,
        size,
        size,
    )
}
pub fn slot_rect((l, t, r, b): Slot) -> RectF {
    RectF::new(l, t, r - l, b - t)
}
pub fn bar_icon(slot: Slot) -> RectF {
    inset_icon(slot_rect(slot), 16.0)
}

pub fn bar_target(
    pt: (f32, f32),
    slots: &[Slot],
    arrow: Option<Slot>,
    from_drawer: bool,
) -> Target {
    if arrow.is_some_and(|s| slot_rect(s).contains(pt.0, pt.1)) {
        return if from_drawer {
            Target::Pin(0)
        } else {
            Target::Fold
        };
    }
    let mut cells = slots.iter().filter(|s| s.2 > s.0);
    let Some(first) = cells.next() else { return Target::Outside };
    let last = cells.next_back().unwrap_or(first);
    if !(first.0 - 5.0..=last.2 + 5.0).contains(&pt.0)
        || !(first.1 - 12.0..=first.3 + 12.0).contains(&pt.1)
    {
        return Target::Outside;
    }
    Target::Pin(slots.iter().filter(|s| s.2 > s.0 && pt.0 >= (s.0 + s.2) * 0.5).count())
}

pub fn insertion_line(slots: &[Slot], boundary: usize) -> Option<RectF> {
    let cells = slots.iter().copied().filter(|s| s.2 > s.0);
    let (x, t, b) = if let Some((l, t, _, b)) = cells.clone().nth(boundary) {
        (l - 2., t, b)
    } else {
        let (_, t, r, b) = cells.last()?;
        (r + 2., t, b)
    };
    Some(RectF::new(x - 1.25, t + 1., 2.5, (b - t - 2.).max(1.)))
}

pub fn content_height(count: usize) -> f32 {
    TRAY_OVERFLOW_FOOTER_H_DIP
        + 2.0 * TRAY_OVERFLOW_PAD_DIP
        + count.max(1).div_ceil(TRAY_OVERFLOW_COLS) as f32 * STRIDE
        - TRAY_OVERFLOW_GAP_DIP
}

#[derive(Clone, Copy)]
pub struct Drawer {
    pub rect: RectF,
    pub progress: f32,
    pub bottom: bool,
    pub scroll: f32,
}
impl Drawer {
    pub fn visible(self) -> RectF {
        let h = self.rect.h * self.progress.clamp(0., 1.);
        RectF::new(
            self.rect.x,
            if self.bottom {
                self.rect.bottom() - h
            } else {
                self.rect.y
            },
            self.rect.w,
            h,
        )
    }
    pub fn cell(self, index: usize) -> RectF {
        RectF::new(
            self.rect.x + TRAY_OVERFLOW_PAD_DIP + (index % TRAY_OVERFLOW_COLS) as f32 * STRIDE,
            self.visible().y + TRAY_OVERFLOW_PAD_DIP + (index / TRAY_OVERFLOW_COLS) as f32 * STRIDE
                - self.scroll,
            TRAY_OVERFLOW_CELL_DIP,
            TRAY_OVERFLOW_CELL_DIP,
        )
    }
    pub fn hit(self, x: f32, y: f32, count: usize) -> Option<usize> {
        if self.progress < 0.2 || !self.visible().contains(x, y) {
            return None;
        }
        let col = ((x - self.rect.x - TRAY_OVERFLOW_PAD_DIP) / STRIDE).floor() as usize;
        let row = ((y - self.visible().y + self.scroll - TRAY_OVERFLOW_PAD_DIP) / STRIDE).floor()
            as usize;
        let i = row.saturating_mul(TRAY_OVERFLOW_COLS).saturating_add(col);
        (col < TRAY_OVERFLOW_COLS && i < count && self.cell(i).contains(x, y)).then_some(i)
    }
    pub fn edge_scroll(self, x: f32, y: f32, count: usize, dt: f32) -> Option<f32> {
        let max = (content_height(count) - self.rect.h).max(0.);
        if self.progress < 0.95 || max <= 0. || !self.rect.contains(x, y) { return None; }
        let speed = if y < self.rect.y + 14. { -1. } else if y > self.rect.bottom() - 18. { 1. } else { return None };
        let next = (self.scroll + speed * 260. * dt.clamp(0., 0.04)).clamp(0., max);
        ((next - self.scroll).abs() > 0.01).then_some(next)
    }

    pub fn insertion(self, x: f32, y: f32, count: usize) -> Option<usize> {
        if self.progress < 0.2 || !self.visible().contains(x, y) { return None; }
        let dx = x - self.rect.x - TRAY_OVERFLOW_PAD_DIP;
        let dy = y - self.visible().y + self.scroll - TRAY_OVERFLOW_PAD_DIP;
        let col = (((dx + TRAY_OVERFLOW_GAP_DIP * 0.5) / STRIDE).floor() as usize)
            .min(TRAY_OVERFLOW_COLS - 1);
        let row = ((dy + TRAY_OVERFLOW_GAP_DIP * 0.5) / STRIDE).floor() as usize;
        Some((row.saturating_mul(TRAY_OVERFLOW_COLS).saturating_add(col)).min(count))
    }
}

#[cfg(windows)]
pub use view::*;
#[cfg(windows)]
mod view {
    use super::*;
    use crate::{
        LumaCanvas, LumaPalette, TextStyle,
        control_center::view::smooth_hover,
        icons::{LumaIcon, d2d::draw_icon},
    };
    use std::collections::HashMap;
    use windows::Win32::Graphics::Direct2D::{ID2D1Bitmap, ID2D1Bitmap1};
    use windows::core::Interface;
    pub type TrayBitmaps = HashMap<u64, ID2D1Bitmap1>;

    pub fn draw_glyph(
        c: &LumaCanvas,
        p: &LumaPalette,
        icons: &TrayBitmaps,
        item: &TrayIconVisual,
        rect: RectF,
        alpha: f32,
    ) {
        if let Some(module) = &item.module {
            use crate::icons::d2d::{bars_from_percent, draw_shell_tile_icon, draw_volume_level, draw_wifi_signal};
            let x = rect.x + rect.w * 0.5;
            let y = rect.y + rect.h * 0.5;
            let size = rect.w.min(20.);
            let ink = (if module.active { p.accent } else { p.text_primary }).with_alpha(alpha);
            let pct = item.label.chars().filter(char::is_ascii_digit).collect::<String>().parse::<u8>().unwrap_or(0).min(100);
            match module.id.as_str() {
                "wifi" => draw_wifi_signal(&c.target, &c.brush, x, y, size, ink, bars_from_percent(pct)),
                "network_dual" => {
                    draw_icon(&c.target, &c.brush, LumaIcon::Ethernet, x - 8., y, 14., ink);
                    draw_wifi_signal(&c.target, &c.brush, x + 8., y, 14., ink, bars_from_percent(pct));
                }
                "volume" => draw_volume_level(&c.target, &c.brush, x, y, size, ink, item.label.starts_with('🔇'), bars_from_percent(pct)),
                "pen" => draw_icon(&c.target, &c.brush, LumaIcon::Rename, x, y, size, ink),
                "snip" => draw_icon(&c.target, &c.brush, LumaIcon::Cut, x, y, size, ink),
                "control_center" => draw_icon(&c.target, &c.brush, LumaIcon::ControlCenter, x, y, size, ink),
                "show_desktop" => draw_icon(&c.target, &c.brush, LumaIcon::ShowDesktop, x, y, size, ink),
                "touch_kb" => {
                    c.stroke_rounded(RectF::new(x - 8., y - 5.5, 16., 11.), 2., 1.3, ink);
                    for i in -2..=2 {
                        c.fill_rounded(RectF::new(x + 2.5 * i as f32 - 0.7, y - 2.7, 1.4, 1.4), 0.35, ink);
                    }
                    c.draw_line(x - 4., y + 2., x + 4., y + 2., 1.5, ink);
                }
                "live_activity" => {
                    c.stroke_rounded(RectF::new(x - 6., y - 6., 12., 12.), 6., 1.3, ink);
                    c.fill_rounded(RectF::new(x - 2.6, y - 2.6, 5.2, 5.2), 2.6, p.warning.with_alpha(alpha));
                }
                "ime" | "ime_mode" => c.draw_text_centered(&item.label, inset_icon(rect, 30.), TextStyle::Caption, ink),
                "clock" => {
                    c.stroke_rounded(RectF::new(x - 7., y - 7., 14., 14.), 7., 1.5, ink);
                    c.draw_line(x, y, x, y - 4., 1.4, ink);
                    c.draw_line(x, y, x + 3., y + 2., 1.4, ink);
                }
                id => draw_shell_tile_icon(c, id, x, y, size, ink),
            }
            if module.badge { c.fill_rounded(RectF::new(x + 4., y - 10., 6., 6.), 3., p.accent.with_alpha(alpha)); }
        } else if let Some(system) = item.system {
            let x = rect.x + rect.w * 0.5;
            let y = rect.y + rect.h * 0.5;
            let r = rect.w * 0.5;
            let ink = p.text_primary.with_alpha(alpha);
            match system {
                SystemIcon::Printer { problem } => {
                    draw_icon(
                        &c.target,
                        &c.brush,
                        LumaIcon::Printer,
                        x,
                        y,
                        rect.w,
                        ink,
                    );
                    if problem {
                        let d = (rect.w * 0.29).clamp(4., 7.);
                        let dot = RectF::new(rect.right() - d, rect.y, d, d);
                        c.fill_rounded(dot, d * 0.5, p.danger.with_alpha(alpha));
                    }
                }
                SystemIcon::Battery { percent, charging } => {
                    let fill = if charging {
                        p.success
                    } else if percent <= 15 {
                        p.warning
                    } else {
                        p.text_primary
                    };
                    c.stroke_rounded(
                        RectF::new(x - 0.92 * r, y - 0.5 * r, 1.54 * r, r),
                        1.8,
                        1.2,
                        ink,
                    );
                    c.fill_rounded(
                        RectF::new(x + 0.77 * r, y - 0.2 * r, 0.18 * r, 0.4 * r),
                        0.7,
                        ink,
                    );
                    if percent > 0 {
                        c.fill_rounded(
                            RectF::new(
                                x - 0.75 * r,
                                y - 0.32 * r,
                                1.2 * r * percent.min(100) as f32 / 100.,
                                0.64 * r,
                            ),
                            0.7,
                            fill.with_alpha(alpha),
                        );
                    }
                    if charging {
                        for (width, color) in [(3., p.window_bg.with_alpha(alpha)), (1.4, ink)] {
                            c.draw_line(x, y - 0.81 * r, x - 0.42 * r, y, width, color);
                            c.draw_line(x - 0.42 * r, y, x + 0.1 * r, y, width, color);
                            c.draw_line(x + 0.1 * r, y, x - 0.31 * r, y + 0.81 * r, width, color);
                        }
                    }
                }
                SystemIcon::Vpn => {
                    crate::icons::d2d::draw_arc(
                        c,
                        x,
                        y - r * 0.26,
                        r * 0.46,
                        std::f32::consts::PI,
                        std::f32::consts::TAU,
                        1.55,
                        ink,
                    );
                    c.stroke_rounded(
                        RectF::new(x - 0.69 * r, y - 0.26 * r, 1.38 * r, 1.06 * r),
                        1.9,
                        1.5,
                        ink,
                    );
                    c.draw_line(
                        x,
                        y + r * 0.1,
                        x,
                        y + r * 0.48,
                        1.8,
                        p.accent.with_alpha(alpha),
                    );
                }
                SystemIcon::Update => {
                    draw_icon(&c.target, &c.brush, LumaIcon::Refresh, x, y, rect.w, ink);
                    c.fill_rounded(
                        RectF::new(x + r * 0.32, y + r * 0.32, r * 0.59, r * 0.59),
                        r * 0.295,
                        p.warning.with_alpha(alpha),
                    );
                }
            }
        } else if let Some(key) = item.icon_key
            && let Some(icon) = icons.get(&key)
            && let Ok(bmp) = icon.cast::<ID2D1Bitmap>()
        {
            c.draw_bitmap(&bmp, rect, alpha);
        } else {
            c.draw_unknown_app(rect, p, alpha);
        }
    }

    fn mark(c: &LumaCanvas, p: &LumaPalette, r: RectF, alpha: f32) {
        c.fill_rounded(r, 6., p.accent.with_alpha(0.19 * alpha));
        c.stroke_rounded(r, 6., 1.3, p.accent.with_alpha(0.92 * alpha));
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_bar(
        c: &LumaCanvas,
        p: &LumaPalette,
        icons: &TrayBitmaps,
        items: &[TrayIconVisual],
        slots: &[Slot],
        mixed: &[Slot],
        arrow: Option<Slot>,
        state: Feedback,
        pressed: bool,
    ) {
        for (i, (item, &slot)) in items.iter().zip(slots).enumerate() {
            let cell = slot_rect(slot);
            if cell.w <= 0. {
                continue;
            }
            let hover = smooth_hover(7, 100 + i as u32, item.hovered);
            if Some(item.id) != state.source {
                let fx = crate::flat_app::Feedback::pointer(hover, pressed && item.hovered);
                c.draw_flat_feedback(cell, 6., p, fx, 1.);
                draw_glyph(c, p, icons, item, bar_icon(slot).translate(0., fx.dy), 1.);
            }
        }
        if let Target::Fold = state.target
            && let Some(s) = arrow
        {
            mark(c, p, slot_rect(s), 1.);
        }
        if let Target::Pin(i) = state.target {
            if let Some(line) = insertion_line(mixed, i) {
                c.fill_rounded(RectF::new(line.x - 1.5, line.y - 1., line.w + 3., line.h + 2.),
                    2.75, p.accent.with_alpha(0.24));
                c.fill_rounded(line, 1.25, p.accent);
            } else if let Some(s) = arrow {
                mark(c, p, slot_rect(s), 1.);
            }
        }
    }

    pub fn draw_drawer(
        c: &LumaCanvas,
        p: &LumaPalette,
        icons: &TrayBitmaps,
        items: &[TrayIconVisual],
        drawer: Drawer,
        state: Feedback,
        pressed: bool,
        ink: Option<&crate::RipplePool>,
    ) {
        let a = drawer.progress.clamp(0., 1.);
        if a <= 0.001 {
            return;
        }
        let v = drawer.visible();
        let shell = RectF::new(v.x + 1., v.y + 1., (v.w - 2.).max(1.), (v.h - 2.).max(1.));
        c.draw_flyout_glass_shell(shell, 14., p, a);
        if let Some(pool) = ink {
            c.draw_ink_layer(pool, p, a, crate::RippleLayer::Base);
        }
        c.draw_anchor_seam_glow(shell, drawer.bottom, p, a);
        if state.target == Target::Fold {
            c.stroke_rounded(shell, 14., 1.7, p.accent.with_alpha(a));
        }
        if a < 0.2 {
            return;
        }
        c.push_clip(shell);
        let gap = state.vacancy.map(|v| v.min(items.len()));
        for (i, item) in items.iter().enumerate() {
            let cell = drawer.cell(i + usize::from(gap.is_some_and(|g| i >= g)));
            if cell.bottom() < shell.y || cell.y > shell.bottom() {
                continue;
            }
            let hov = smooth_hover(1, (101u32 << 10) | (i as u32 & 0x3ff), item.hovered);
            let fx = crate::flat_app::Feedback::pointer(hov, pressed && item.hovered);
            c.draw_flat_feedback(cell, 9., p, fx, a);
            let alpha = if Some(item.id) == state.source {
                0.22 * a
            } else {
                a
            };
            draw_glyph(c, p, icons, item, inset_icon(cell, 20.).translate(0., fx.dy), alpha);
        }
        if let Some(i) = gap {
            let cell = drawer.cell(i);
            let alpha = if state.target == Target::Fold {
                a
            } else {
                0.48 * a
            };
            mark(c, p, cell, alpha);
            draw_icon(
                &c.target,
                &c.brush,
                LumaIcon::Plus,
                cell.x + 20.,
                cell.y + 20.,
                17.,
                p.accent.with_alpha(alpha),
            );
        }
        let row_count = items.len() + usize::from(gap.is_some());
        let caption_y =
            v.y + content_height(row_count) - TRAY_OVERFLOW_FOOTER_H_DIP - drawer.scroll;
        let label = items.iter().find(|i| i.hovered).map(|i| drawer_label(&i.label)).unwrap_or_default();
        let tip = if state.target == Target::Fold {
            "松开放置图标"
        } else if matches!(state.target, Target::Pin(_)) {
            "松开放到状态栏"
        } else if gap.is_some() {
            "拖动到目标位置"
        } else if !label.is_empty() {
            label.as_str()
        } else {
            "拖到状态栏可固定图标"
        };
        c.draw_text_centered(
            tip,
            RectF::new(v.x, caption_y, v.w, 19.),
            TextStyle::Caption,
            p.text_secondary.with_alpha(a),
        );
        c.pop_clip();
    }

    pub fn draw_tray_demo(c: &LumaCanvas, p: &LumaPalette, bounds: RectF, progress: f32,
        cursor: Option<(f32, f32)>, pressed: bool) -> Drawer {
        let x = bounds.x + (bounds.w - TRAY_OVERFLOW_WIDTH_DIP) * 0.5;
        let y = bounds.y + (bounds.h - 138.) * 0.5;
        let interactive = cursor.is_some_and(|(x, y)| bounds.contains(x, y));
        let t = if interactive { 1. } else { progress.clamp(0., 1.) };
        let icons = TrayBitmaps::new();
        let printer = TrayIconVisual {
            id: 1,
            label: "打印机".into(),
            icon_key: None,
            hovered: false,
            module: None,
            system: Some(SystemIcon::Printer { problem: false }),
        };
        let slot = (x + 110., y + 1., x + 134., y + 25.);
        let d = Drawer {
            rect: RectF::new(x, y + 32., TRAY_OVERFLOW_WIDTH_DIP, content_height(5)),
            bottom: false,
            progress: (t * 4.).min(1.),
            scroll: 0.,
        };
        let state = if interactive { Feedback::default() } else { Feedback {
            source: Some(1),
            target: if t > 0.43 {
                Target::Fold
            } else {
                Target::Outside
            },
            vacancy: Some(2),
            module_source: None,
        } };
        c.push_clip(bounds);
        draw_bar(
            c,
            p,
            &icons,
            std::slice::from_ref(&printer),
            &[slot],
            &[slot],
            None,
            state,
            false,
        );
        let mut items: Vec<_> = [
            ("VPN", SystemIcon::Vpn),
            (
                "充电",
                SystemIcon::Battery {
                    percent: 67,
                    charging: true,
                },
            ),
            ("系统更新", SystemIcon::Update),
        ]
        .into_iter()
        .enumerate()
        .map(|(i, (label, icon))| TrayIconVisual {
            id: i as u64 + 2,
            label: label.into(),
            icon_key: None,
            hovered: false,
            module: None,
            system: Some(icon),
        })
        .collect();
        if interactive {
            items.insert(2, printer.clone());
            items.push(TrayIconVisual { id: 8, label: "Missing icon · 无图标示例应用".into(),
                hovered: false, module: None, system: None, icon_key: None });
            if let Some(i) = cursor.and_then(|(x, y)| d.hit(x, y, items.len())) {
                items[i].hovered = true;
            }
        }
        draw_drawer(c, p, &icons, &items, d, state, pressed, None);
        if !interactive {
            let start = bar_icon(slot);
            draw_glyph(c, p, &icons, &printer, RectF::new(start.x, start.y + 49. * t, 16., 16.), 1.);
        }
        c.pop_clip();
        d
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tray_drawer_footer_keeps_short_labels_and_ellipsizes_long_names() {
        assert_eq!(drawer_label("  QQ.exe  "), "QQ.exe");
        assert_eq!(drawer_label("a\nb"), "a b");
        assert_eq!(drawer_label("微软应用程序测试图标名称超长文字不会越界"), "微软应用程序测试图标名称超…");
        assert!(drawer_label("abc123".repeat(8).as_str()).ends_with('…'));
    }
    #[test]
    fn tray_drag_grab_offset_high_dpi_and_jitter() {
        let mut g = Grab::new((-920, 50), (-960, 20), RectF::new(20., 12., 16., 16.), 1.5);
        assert!(!g.track((-915, 55)));
        assert_eq!(g.release_target(true, Target::Fold), Target::Outside);
        assert!(g.track((-914, 50)));
        assert_eq!(g.release_target(false, Target::Fold), Target::Outside);
        assert_eq!(g.release_target(true, Target::Fold), Target::Fold);
        assert!(g.track((-920, 50)));
        assert_eq!(g.icon_px, 24);
        assert_eq!(g.overlay_origin((-920, 50), 48), (-942, 26));
        assert_eq!(g.overlay_origin((80, 100), 48), (58, 76));
    }

    #[test]
    fn tray_drag_drawer_scrolled_positions_and_gaps() {
        let mut d = Drawer {
            rect: RectF::new(0., 0., 244., content_height(5)),
            bottom: false,
            progress: 1.,
            scroll: STRIDE * 8.,
        };
        assert_eq!(d.hit(20., 20., 64), Some(40));
        assert_eq!(d.insertion(20., 20., 64), Some(40));
        assert!(d.edge_scroll(30., 2., 64, 0.02).unwrap() < d.scroll);
        assert!(d.edge_scroll(30., d.rect.h - 3., 64, 0.02).unwrap() > d.scroll);
        assert_eq!(d.edge_scroll(-1., 2., 64, 0.02), None);
        assert_eq!(d.hit(52., 20., 64), None);
        assert_eq!(d.hit(20., 20., 40), None);
        d.progress = 0.5;
        d.bottom = true;
        assert_eq!(d.hit(20., 20., 64), None);
        assert_eq!(d.hit(20., 64., 64), Some(40));
        d.progress = 0.;
        assert!(d.hit(20., 64., 64).is_none());
    }

    #[test]
    fn tray_drag_outside_never_switches_tiers() {
        let arrow = Some((60., 2., 84., 28.));
        let slots = [(90., 2., 112., 28.)];
        assert_eq!(bar_target((70., 8.), &[], arrow, true), Target::Pin(0));
        assert_eq!(bar_target((70., 8.), &slots, arrow, false), Target::Fold);
        assert_eq!(bar_target((102., 8.), &slots, arrow, true), Target::Pin(1));
        assert_eq!(
            bar_target((102., 8.), &slots, arrow, false),
            Target::Pin(1)
        );
        assert_eq!(
            bar_target((102., 80.), &slots, arrow, true),
            Target::Outside
        );
        let d = Drawer {
            rect: RectF::new(0., 0., 244., 90.),
            bottom: false,
            progress: 1.,
            scroll: 0.,
        };
        assert_eq!(d.insertion(10., 30., 3), Some(0));
        assert_eq!(d.insertion(111., 30., 3), Some(2));
        assert_eq!(d.insertion(230., 30., 3), Some(3));
        assert_eq!(d.insertion(-1., 30., 3), None);
    }

    #[test]
    fn tray_mixed_insertions_include_both_ends_and_system_widths() {
        let slots = [(60., 2., 84., 26.), (87., 2., 131., 26.), (135., 2., 159., 26.)];
        for (x, boundary) in [(61., 0), (86., 1), (115., 2), (158., 3)] {
            for from_drawer in [true, false] {
                assert_eq!(bar_target((x, 0.), &slots, None, from_drawer), Target::Pin(boundary));
                assert!(insertion_line(&slots, boundary).is_some());
            }
        }
        assert_eq!(bar_target((10., 8.), &slots, None, false), Target::Outside);
        assert!(insertion_line(&[], 0).is_none());
        let mut empty_tray = slots.to_vec();
        empty_tray.push((0., 0., 0., 0.));
        assert!(insertion_line(&empty_tray, 3).unwrap().x > 159.);
    }
}

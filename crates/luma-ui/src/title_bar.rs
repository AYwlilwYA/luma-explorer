//! Unified Borderless Window Chrome (`luma-ui::title_bar`) —
//! Shared title bar for `luma-files`, `luma-settings`, `luma-taskmgr`, `luma-terminal`,
//! and `luma-ui-studio`: app icon badge, title, optional center slot (TabBar/Search),
//! and Windows-standard Minimize / Maximize-Restore / Close caption buttons.

#[cfg(windows)]
use crate::theme::{LumaPalette, Rgba};
use crate::widgets::RectF;
#[cfg(windows)]
use crate::widgets::TextStyle;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TitleBarButton {
    Minimize,
    MaximizeRestore,
    Close,
}

#[derive(Debug, Clone, Copy)]
pub struct TitleBarLayout {
    pub bar_rect: RectF,
    pub center_slot: RectF,
    pub minimize_rect: RectF,
    pub maximize_rect: RectF,
    pub close_rect: RectF,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TitleBarEmblem {
    #[default]
    Badge,
    Terminal,
}

pub struct LumaTitleBar {
    pub title: String,
    pub subtitle: Option<String>,
    pub maximized: bool,
    pub accent_badge_text: String,
    pub emblem: TitleBarEmblem,
}

impl LumaTitleBar {
    pub fn new(title: impl Into<String>, badge: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            subtitle: None,
            maximized: false,
            accent_badge_text: badge.into(),
            emblem: TitleBarEmblem::Badge,
        }
    }

    pub fn with_terminal_emblem(mut self) -> Self {
        self.emblem = TitleBarEmblem::Terminal;
        self
    }

    pub fn with_subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    pub fn layout(&self, bar_rect: RectF) -> TitleBarLayout {
        let btn_w = 40.0;
        let btn_h = bar_rect.h;
        let close_rect = RectF::new(bar_rect.right() - btn_w, bar_rect.y, btn_w, btn_h);
        let maximize_rect = RectF::new(close_rect.x - btn_w, bar_rect.y, btn_w, btn_h);
        let minimize_rect = RectF::new(maximize_rect.x - btn_w, bar_rect.y, btn_w, btn_h);

        let left_reserve = 176.0_f32.min(bar_rect.w * 0.36);
        let center_w = (minimize_rect.x - (bar_rect.x + left_reserve) - 16.0).max(0.0);
        let center_slot = RectF::new(
            bar_rect.x + left_reserve,
            bar_rect.y + 4.0,
            center_w,
            (bar_rect.h - 8.0).max(20.0),
        );

        TitleBarLayout {
            bar_rect,
            center_slot,
            minimize_rect,
            maximize_rect,
            close_rect,
        }
    }

    pub fn hit_test(&self, bar_rect: RectF, px: f32, py: f32) -> Option<TitleBarButton> {
        let lay = self.layout(bar_rect);
        if lay.close_rect.contains(px, py) {
            return Some(TitleBarButton::Close);
        }
        if lay.maximize_rect.contains(px, py) {
            return Some(TitleBarButton::MaximizeRestore);
        }
        if lay.minimize_rect.contains(px, py) {
            return Some(TitleBarButton::Minimize);
        }
        None
    }
}

#[cfg(windows)]
impl crate::widgets::d2d::LumaCanvas {
    /// Draws a unified borderless `LumaTitleBar` with app emblem, title, optional subtitle pill,
    /// and standard `- / □ / ×` caption buttons (with red hover highlight on Close).
    pub fn draw_title_bar(
        &self,
        bar_rect: RectF,
        bar: &LumaTitleBar,
        cursor: Option<(f32, f32)>,
        palette: &LumaPalette,
        alpha: f32,
    ) -> TitleBarLayout {
        let lay = bar.layout(bar_rect);

        self.fill_rounded(bar_rect, 10.0, palette.card_bg.mul_alpha(0.92 * alpha));
        self.stroke_rounded(bar_rect, 10.0, 1.0, palette.card_border.mul_alpha(0.8 * alpha));

        // Left app icon emblem
        let badge = RectF::new(bar_rect.x + 10.0, bar_rect.y + (bar_rect.h - 22.0) * 0.5, 22.0, 22.0);
        match bar.emblem {
            TitleBarEmblem::Badge => {
                self.fill_rounded(badge, 6.0, palette.accent.mul_alpha(0.22 * alpha));
                self.stroke_rounded(badge, 6.0, 1.0, palette.accent.mul_alpha(0.5 * alpha));
                self.draw_text_centered(
                    &bar.accent_badge_text,
                    badge,
                    TextStyle::Caption,
                    palette.accent.mul_alpha(alpha),
                );
            }
            TitleBarEmblem::Terminal => {
                // 与 exe 图标共用 terminal_emblem 的几何与配色：白色笔画加深色描边，浅色背景也清晰。
                use crate::terminal_emblem as te;
                let unit = badge.w / te::VIEWBOX;
                let at = |x: f32, y: f32| (badge.x + x * unit, badge.y + y * unit);
                let frame = RectF::new(
                    badge.x + te::FRAME.x * unit,
                    badge.y + te::FRAME.y * unit,
                    te::FRAME.w * unit,
                    te::FRAME.h * unit,
                );
                let edge = Rgba::new(
                    te::EDGE[0] as f32 / 255.0,
                    te::EDGE[1] as f32 / 255.0,
                    te::EDGE[2] as f32 / 255.0,
                    te::EDGE[3] as f32 / 255.0 * alpha,
                );
                let ink = Rgba::new(
                    te::INK[0] as f32 / 255.0,
                    te::INK[1] as f32 / 255.0,
                    te::INK[2] as f32 / 255.0,
                    alpha,
                );
                let accent = Rgba::new(
                    te::ACCENT[0] as f32 / 255.0,
                    te::ACCENT[1] as f32 / 255.0,
                    te::ACCENT[2] as f32 / 255.0,
                    alpha,
                );
                let pad = te::EDGE_EXTRA * 2.0 * unit;
                let draw_marks = |frame_w: f32, glyph_w: f32, frame_c: Rgba, glyph_c: Rgba, accent_c: Rgba| {
                    self.stroke_rounded(frame, te::FRAME.radius * unit, frame_w, frame_c);
                    for seg in te::CHEVRON.windows(2) {
                        let (x0, y0) = at(seg[0].0, seg[0].1);
                        let (x1, y1) = at(seg[1].0, seg[1].1);
                        self.draw_line(x0, y0, x1, y1, glyph_w, glyph_c);
                    }
                    for seg in te::UNDERSCORE.windows(2) {
                        let (x0, y0) = at(seg[0].0, seg[0].1);
                        let (x1, y1) = at(seg[1].0, seg[1].1);
                        self.draw_line(x0, y0, x1, y1, glyph_w, accent_c);
                    }
                };
                draw_marks(
                    te::FRAME.stroke * unit + pad,
                    te::GLYPH_STROKE * unit + pad,
                    edge,
                    edge,
                    edge,
                );
                draw_marks(
                    te::FRAME.stroke * unit,
                    te::GLYPH_STROKE * unit,
                    ink,
                    ink,
                    accent,
                );
            }
        }

        // Title
        self.draw_text(
            &bar.title,
            RectF::new(badge.right() + 8.0, bar_rect.y + (bar_rect.h - 18.0) * 0.5, 132.0, 18.0),
            TextStyle::BodyBold,
            palette.text_primary.mul_alpha(alpha),
        );

        // Optional center slot preview pill (search/breadcrumb hint) if subtitle is present
        if let Some(sub) = &bar.subtitle {
            if lay.center_slot.w > 90.0 {
                let pill_w = lay.center_slot.w.min(260.0);
                let pill = RectF::new(
                    lay.center_slot.x + (lay.center_slot.w - pill_w) * 0.5,
                    lay.center_slot.y + 1.0,
                    pill_w,
                    lay.center_slot.h - 2.0,
                );
                self.fill_rounded(pill, 7.0, palette.sidebar_bg.mul_alpha(0.72 * alpha));
                self.stroke_rounded(pill, 7.0, 1.0, palette.card_border.mul_alpha(0.5 * alpha));
                self.draw_search_icon(
                    pill.x + 14.0,
                    pill.y + pill.h * 0.5,
                    4.2,
                    palette.text_muted.mul_alpha(alpha),
                );
                self.draw_text(
                    sub,
                    RectF::new(pill.x + 26.0, pill.y + 3.0, pill.w - 34.0, pill.h - 6.0),
                    TextStyle::Caption,
                    palette.text_secondary.mul_alpha(alpha),
                );
            }
        }

        // Caption buttons: Minimize, Maximize/Restore, Close
        let min_hov = cursor.map(|(x, y)| lay.minimize_rect.contains(x, y)).unwrap_or(false);
        let max_hov = cursor.map(|(x, y)| lay.maximize_rect.contains(x, y)).unwrap_or(false);
        let cls_hov = cursor.map(|(x, y)| lay.close_rect.contains(x, y)).unwrap_or(false);

        if min_hov {
            self.fill_rounded(lay.minimize_rect.inset(3.0, 3.0), 6.0, palette.card_hover.mul_alpha(0.85 * alpha));
        }
        let min_cx = lay.minimize_rect.x + lay.minimize_rect.w * 0.5;
        let min_cy = lay.minimize_rect.y + lay.minimize_rect.h * 0.5;
        self.draw_line(min_cx - 5.0, min_cy, min_cx + 5.0, min_cy, 1.4, palette.text_primary.mul_alpha(0.85 * alpha));

        if max_hov {
            self.fill_rounded(lay.maximize_rect.inset(3.0, 3.0), 6.0, palette.card_hover.mul_alpha(0.85 * alpha));
        }
        let max_cx = lay.maximize_rect.x + lay.maximize_rect.w * 0.5;
        let max_cy = lay.maximize_rect.y + lay.maximize_rect.h * 0.5;
        if bar.maximized {
            // Restore double-square glyph
            self.stroke_rounded(RectF::new(max_cx - 3.0, max_cy - 5.0, 7.5, 7.5), 1.5, 1.2, palette.text_secondary.mul_alpha(0.85 * alpha));
            self.fill_rounded(RectF::new(max_cx - 5.0, max_cy - 3.0, 7.5, 7.5), 1.5, palette.card_bg.mul_alpha(alpha));
            self.stroke_rounded(RectF::new(max_cx - 5.0, max_cy - 3.0, 7.5, 7.5), 1.5, 1.3, palette.text_primary.mul_alpha(0.88 * alpha));
        } else {
            self.stroke_rounded(RectF::new(max_cx - 4.5, max_cy - 4.5, 9.0, 9.0), 1.8, 1.3, palette.text_primary.mul_alpha(0.88 * alpha));
        }

        if cls_hov {
            self.fill_rounded(lay.close_rect.inset(3.0, 3.0), 6.0, palette.danger.mul_alpha(0.92 * alpha));
        }
        let cls_col = if cls_hov {
            Rgba::new(1.0, 1.0, 1.0, alpha)
        } else {
            palette.text_primary.mul_alpha(0.88 * alpha)
        };
        self.draw_close_icon(
            lay.close_rect.x + lay.close_rect.w * 0.5,
            lay.close_rect.y + lay.close_rect.h * 0.5,
            4.5,
            cls_col,
        );

        lay
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_bar_hit_test_identifies_caption_buttons() {
        let tb = LumaTitleBar::new("Luma Files", "F");
        let rect = RectF::new(0.0, 0.0, 600.0, 36.0);
        assert_eq!(tb.hit_test(rect, 580.0, 18.0), Some(TitleBarButton::Close));
        assert_eq!(tb.hit_test(rect, 540.0, 18.0), Some(TitleBarButton::MaximizeRestore));
        assert_eq!(tb.hit_test(rect, 500.0, 18.0), Some(TitleBarButton::Minimize));
        assert_eq!(tb.hit_test(rect, 100.0, 18.0), None);
    }
}

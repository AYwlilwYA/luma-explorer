//! Draggable SplitPane (`luma-ui::split_pane`) —
//! Shared resizable two-pane container for `luma-files` (sidebar + file list / preview pane),
//! `luma-settings` (navigation + content), `luma-terminal` (multi-pane split), and `luma-ui-studio`.

#[cfg(windows)]
use crate::theme::LumaPalette;
use crate::widgets::RectF;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplitOrientation {
    Horizontal,
    Vertical,
}

#[derive(Debug, Clone, Copy)]
pub struct SplitPaneLayout {
    pub first: RectF,
    pub divider: RectF,
    pub second: RectF,
}

pub struct LumaSplitPane {
    pub orientation: SplitOrientation,
    pub ratio: f32,
    pub target_ratio: f32,
    pub min_ratio: f32,
    pub max_ratio: f32,
    pub divider_thickness: f32,
    pub dragging: bool,
    pub collapsed: bool,
    saved_ratio: f32,
    pub hover_t: f32,
}

impl LumaSplitPane {
    pub fn horizontal(initial_ratio: f32, min_ratio: f32, max_ratio: f32) -> Self {
        let r = initial_ratio.clamp(min_ratio, max_ratio);
        Self {
            orientation: SplitOrientation::Horizontal,
            ratio: r,
            target_ratio: r,
            min_ratio,
            max_ratio,
            divider_thickness: 10.0,
            dragging: false,
            collapsed: false,
            saved_ratio: r,
            hover_t: 0.0,
        }
    }

    pub fn vertical(initial_ratio: f32, min_ratio: f32, max_ratio: f32) -> Self {
        let mut s = Self::horizontal(initial_ratio, min_ratio, max_ratio);
        s.orientation = SplitOrientation::Vertical;
        s
    }

    pub fn layout(&self, bounds: RectF) -> SplitPaneLayout {
        let div = self.divider_thickness;
        match self.orientation {
            SplitOrientation::Horizontal => {
                let usable = (bounds.w - div).max(0.0);
                let w1 = (usable * self.ratio.clamp(0.0, 1.0)).round();
                let first = RectF::new(bounds.x, bounds.y, w1, bounds.h);
                let divider = RectF::new(bounds.x + w1, bounds.y, div, bounds.h);
                let second = RectF::new(
                    bounds.x + w1 + div,
                    bounds.y,
                    (bounds.w - w1 - div).max(0.0),
                    bounds.h,
                );
                SplitPaneLayout {
                    first,
                    divider,
                    second,
                }
            }
            SplitOrientation::Vertical => {
                let usable = (bounds.h - div).max(0.0);
                let h1 = (usable * self.ratio.clamp(0.0, 1.0)).round();
                let first = RectF::new(bounds.x, bounds.y, bounds.w, h1);
                let divider = RectF::new(bounds.x, bounds.y + h1, bounds.w, div);
                let second = RectF::new(
                    bounds.x,
                    bounds.y + h1 + div,
                    bounds.w,
                    (bounds.h - h1 - div).max(0.0),
                );
                SplitPaneLayout {
                    first,
                    divider,
                    second,
                }
            }
        }
    }

    pub fn begin_drag(&mut self, bounds: RectF, px: f32, py: f32) -> bool {
        let lay = self.layout(bounds);
        // Slightly generous hit target around divider
        let hit = lay.divider.inset(-3.0, -3.0);
        if hit.contains(px, py) {
            self.dragging = true;
            self.collapsed = false;
            return true;
        }
        false
    }

    pub fn update_drag(&mut self, bounds: RectF, px: f32, py: f32) -> bool {
        if !self.dragging {
            return false;
        }
        let raw = match self.orientation {
            SplitOrientation::Horizontal => {
                let usable = (bounds.w - self.divider_thickness).max(1.0);
                (px - bounds.x - self.divider_thickness * 0.5) / usable
            }
            SplitOrientation::Vertical => {
                let usable = (bounds.h - self.divider_thickness).max(1.0);
                (py - bounds.y - self.divider_thickness * 0.5) / usable
            }
        };
        let clamped = raw.clamp(self.min_ratio, self.max_ratio);
        self.ratio = clamped;
        self.target_ratio = clamped;
        self.saved_ratio = clamped;
        true
    }

    pub fn end_drag(&mut self) -> bool {
        if self.dragging {
            self.dragging = false;
            return true;
        }
        false
    }

    pub fn toggle_collapse(&mut self) {
        if self.collapsed {
            self.collapsed = false;
            self.target_ratio = self.saved_ratio.clamp(self.min_ratio, self.max_ratio);
        } else {
            self.collapsed = true;
            self.saved_ratio = self.ratio.clamp(self.min_ratio, self.max_ratio);
            self.target_ratio = 0.0;
        }
    }

    pub fn step(&mut self, dt: f32, is_hovered: bool) -> bool {
        let dt = dt.clamp(0.001, 0.05);
        let mut active = false;
        let target_h = if self.dragging || is_hovered { 1.0 } else { 0.0 };
        let dh = target_h - self.hover_t;
        if dh.abs() > 0.005 {
            self.hover_t += dh * (1.0 - (-16.0 * dt).exp());
            active = true;
        } else {
            self.hover_t = target_h;
        }

        if !self.dragging {
            let dr = self.target_ratio - self.ratio;
            if dr.abs() > 0.001 {
                self.ratio += dr * (1.0 - (-18.0 * dt).exp());
                active = true;
            } else {
                self.ratio = self.target_ratio;
            }
        }
        active
    }
}

#[cfg(windows)]
impl crate::widgets::d2d::LumaCanvas {
    /// Renders the draggable split divider with an interactive center grip pill.
    pub fn draw_split_divider(
        &self,
        divider: RectF,
        orientation: SplitOrientation,
        dragging: bool,
        hover_t: f32,
        palette: &LumaPalette,
        alpha: f32,
    ) {
        let highlight = if dragging { 1.0 } else { hover_t };
        let line_col = if dragging {
            palette.accent.mul_alpha(0.75 * alpha)
        } else {
            palette
                .card_border
                .mul_alpha((0.45 + 0.35 * highlight) * alpha)
        };
        let pill_col = if dragging {
            palette.accent.mul_alpha(alpha)
        } else {
            palette
                .text_secondary
                .mul_alpha((0.42 + 0.45 * highlight) * alpha)
        };

        match orientation {
            SplitOrientation::Horizontal => {
                let cx = divider.x + divider.w * 0.5;
                self.draw_line(cx, divider.y + 8.0, cx, divider.bottom() - 8.0, 1.0, line_col);
                let pill_h = 26.0 + 10.0 * highlight;
                let pill_w = 3.5 + 1.0 * highlight;
                let pill = RectF::new(
                    cx - pill_w * 0.5,
                    divider.y + (divider.h - pill_h) * 0.5,
                    pill_w,
                    pill_h,
                );
                self.fill_rounded(pill, pill_w * 0.5, pill_col);
            }
            SplitOrientation::Vertical => {
                let cy = divider.y + divider.h * 0.5;
                self.draw_line(divider.x + 8.0, cy, divider.right() - 8.0, cy, 1.0, line_col);
                let pill_w = 26.0 + 10.0 * highlight;
                let pill_h = 3.5 + 1.0 * highlight;
                let pill = RectF::new(
                    divider.x + (divider.w - pill_w) * 0.5,
                    cy - pill_h * 0.5,
                    pill_w,
                    pill_h,
                );
                self.fill_rounded(pill, pill_h * 0.5, pill_col);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_pane_drag_and_collapse_respects_bounds() {
        let mut sp = LumaSplitPane::horizontal(0.35, 0.2, 0.75);
        let bounds = RectF::new(0.0, 0.0, 510.0, 200.0);
        let lay = sp.layout(bounds);
        assert!(sp.begin_drag(bounds, lay.divider.x + 4.0, 100.0));
        assert!(sp.update_drag(bounds, 480.0, 100.0));
        assert!((sp.ratio - 0.75).abs() < 1e-4);
        assert!(sp.end_drag());
        sp.toggle_collapse();
        assert!(sp.collapsed);
        assert_eq!(sp.target_ratio, 0.0);
        sp.toggle_collapse();
        assert!(!sp.collapsed);
        assert!((sp.target_ratio - 0.75).abs() < 1e-4);
    }
}

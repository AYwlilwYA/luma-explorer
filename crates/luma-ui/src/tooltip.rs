//! Shared Delayed Hover Tooltip (`luma-ui::tooltip`) —
//! Viewport-clamped floating tooltip with optional shortcut keycap badge,
//! shared by `LumaToolbar`, Dock icons, status bar pills, and all Luma apps.

use crate::motion::SpringValue;
#[cfg(windows)]
use crate::theme::{LumaPalette, Rgba};
use crate::widgets::RectF;
#[cfg(windows)]
use crate::widgets::TextStyle;

pub struct LumaTooltip {
    pub text: String,
    pub shortcut: Option<String>,
    pub anchor_rect: RectF,
    pub active_key: String,
    pub hover_delay_sec: f32,
    pub elapsed_sec: f32,
    pub opacity: SpringValue,
}

impl Default for LumaTooltip {
    fn default() -> Self {
        Self {
            text: String::new(),
            shortcut: None,
            anchor_rect: RectF::new(0.0, 0.0, 0.0, 0.0),
            active_key: String::new(),
            hover_delay_sec: 0.32,
            elapsed_sec: 0.0,
            opacity: SpringValue::snappy(0.0),
        }
    }
}

impl LumaTooltip {
    pub fn set_target(
        &mut self,
        key: &str,
        anchor_rect: RectF,
        text: impl Into<String>,
        shortcut: Option<&str>,
    ) {
        if self.active_key != key {
            self.active_key.clear();
            self.active_key.push_str(key);
            self.text = text.into();
            self.shortcut = shortcut.map(|s| s.to_string());
            self.anchor_rect = anchor_rect;
            // If a tooltip was already visible, allow rapid sibling switching without full delay
            if self.opacity.value > 0.35 {
                self.elapsed_sec = self.hover_delay_sec;
            } else {
                self.elapsed_sec = 0.0;
            }
        } else {
            self.anchor_rect = anchor_rect;
        }
    }

    pub fn clear(&mut self) {
        self.active_key.clear();
        self.elapsed_sec = 0.0;
        self.opacity.set_target(0.0);
    }

    pub fn step(&mut self, dt: f32) -> bool {
        let dt = dt.clamp(0.001, 0.05);
        let mut active = false;
        if !self.active_key.is_empty() {
            if self.elapsed_sec < self.hover_delay_sec {
                self.elapsed_sec += dt;
                active = true;
            }
            if self.elapsed_sec >= self.hover_delay_sec {
                self.opacity.set_target(1.0);
            }
        } else {
            self.opacity.set_target(0.0);
        }
        if self.opacity.step(dt) {
            active = true;
        }
        active
    }

    pub fn is_visible(&self) -> bool {
        !self.text.is_empty() && self.opacity.value > 0.02
    }

    pub fn compute_rect(&self, viewport: RectF) -> RectF {
        let text_w = (self.text.chars().count() as f32 * 11.5).max(36.0);
        let sc_w = self
            .shortcut
            .as_ref()
            .map(|s| s.chars().count() as f32 * 7.2 + 16.0)
            .unwrap_or(0.0);
        let w = (text_w + sc_w + 22.0).min(viewport.w - 16.0);
        let h = 28.0;
        let t = self.opacity.value.clamp(0.0, 1.0);

        let mut x = self.anchor_rect.x + (self.anchor_rect.w - w) * 0.5;
        x = x.clamp(viewport.x + 8.0, (viewport.right() - w - 8.0).max(viewport.x + 8.0));

        // Prefer placing above anchor; flip below if near top edge
        let above_y = self.anchor_rect.y - h - 8.0 + (1.0 - t) * 4.0;
        let y = if above_y >= viewport.y + 8.0 {
            above_y
        } else {
            self.anchor_rect.bottom() + 8.0 - (1.0 - t) * 4.0
        };
        RectF::new(x, y, w, h)
    }
}

#[cfg(windows)]
impl crate::widgets::d2d::LumaCanvas {
    /// Renders a viewport-clamped floating `LumaTooltip` with optional shortcut keycap badge.
    pub fn draw_tooltip(&self, viewport: RectF, tooltip: &LumaTooltip, palette: &LumaPalette) {
        if !tooltip.is_visible() {
            return;
        }
        let t = tooltip.opacity.value.clamp(0.0, 1.0);
        let r = tooltip.compute_rect(viewport);
        self.fill_rounded(
            RectF::new(r.x + 1.0, r.y + 4.0, r.w, r.h),
            8.0,
            Rgba::new(0.0, 0.0, 0.0, 0.28 * t),
        );
        self.fill_rounded(r, 8.0, palette.card_bg.mul_alpha(0.96 * t));
        self.stroke_rounded(r, 8.0, 1.0, palette.card_border.mul_alpha(0.95 * t));

        let sc_w = tooltip
            .shortcut
            .as_ref()
            .map(|s| s.chars().count() as f32 * 7.2 + 12.0)
            .unwrap_or(0.0);

        self.draw_text(
            &tooltip.text,
            RectF::new(r.x + 10.0, r.y + 5.0, (r.w - sc_w - 16.0).max(20.0), r.h - 10.0),
            TextStyle::Caption,
            palette.text_primary.mul_alpha(t),
        );

        if let Some(sc) = &tooltip.shortcut {
            let badge = RectF::new(r.right() - sc_w - 6.0, r.y + 4.5, sc_w, r.h - 9.0);
            self.fill_rounded(badge, 5.0, palette.sidebar_bg.mul_alpha(0.85 * t));
            self.stroke_rounded(badge, 5.0, 1.0, palette.card_border.mul_alpha(0.6 * t));
            self.draw_text_centered(
                sc,
                badge,
                TextStyle::Caption,
                palette.text_secondary.mul_alpha(t),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tooltip_clamps_to_viewport_and_fades_in_after_delay() {
        let mut tip = LumaTooltip::default();
        tip.set_target("copy", RectF::new(4.0, 6.0, 28.0, 28.0), "复制选中项", Some("Ctrl+C"));
        for _ in 0..30 {
            tip.step(0.02);
        }
        assert!(tip.is_visible());
        let vp = RectF::new(0.0, 0.0, 800.0, 600.0);
        let r = tip.compute_rect(vp);
        assert!(r.x >= 8.0);
        assert!(r.y >= 34.0); // flipped below because anchor is at y=6
    }
}

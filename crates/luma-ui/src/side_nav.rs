//! Shared left sidebar navigation row (`luma-ui::side_nav`).
//!
//! One reusable row for icon + label navigation in Luma app sidebars: owns the
//! row geometry, viewport clipping, hit rect, hover spring and pressed offset.

use crate::click_feedback::ClickSurface;
use crate::icons::LumaIcon;
use crate::motion::{SpringValue, effective_motion_level};
use crate::widgets::RectF;

pub const SIDE_NAV_ROW_RADIUS: f32 = 6.0;
pub const SIDE_NAV_ROW_HEIGHT: f32 = 24.0;
pub const SIDE_NAV_ROW_STRIDE: f32 = 26.0;
const ICON_CENTER_X: f32 = 14.0;
const ICON_SIZE: f32 = 16.0;
const LABEL_OFFSET_X: f32 = 28.0;
const LABEL_RIGHT_INSET: f32 = 2.0;

#[derive(Debug, Clone, Copy)]
pub struct SideNavRowSpec<'a> {
    pub label: &'a str,
    pub icon: LumaIcon,
    pub selected: bool,
}

#[derive(Debug, Clone)]
pub struct SideNavRow {
    hover: SpringValue,
    hover_target: bool,
    pressed: bool,
}

impl Default for SideNavRow {
    fn default() -> Self {
        Self::new()
    }
}

impl SideNavRow {
    pub fn new() -> Self {
        Self {
            hover: SpringValue::snappy(0.0),
            hover_target: false,
            pressed: false,
        }
    }

    pub fn set_hover(&mut self, hovered: bool) -> bool {
        if self.hover_target == hovered {
            return false;
        }
        self.hover_target = hovered;
        let target = if hovered { 1.0 } else { 0.0 };
        if effective_motion_level() == 0 {
            self.hover.snap(target);
        } else {
            self.hover.set_target(target);
        }
        true
    }

    pub fn set_pressed(&mut self, pressed: bool) {
        self.pressed = pressed;
    }

    pub fn pressed(&self) -> bool {
        self.pressed
    }

    pub fn hover_t(&self) -> f32 {
        self.hover.value.clamp(0.0, 1.0)
    }

    pub fn is_animating(&self) -> bool {
        !self.hover.is_settled()
    }

    pub fn tick(&mut self, dt: f32) -> bool {
        if effective_motion_level() == 0 {
            let target = if self.hover_target { 1.0 } else { 0.0 };
            let changed = (self.hover.value - target).abs() > f32::EPSILON || self.hover.velocity != 0.0;
            self.hover.snap(target);
            return changed;
        }
        self.hover.step(dt)
    }

    /// Intersects the row bounds with the sidebar viewport; `None` when fully clipped.
    pub fn visible_rect(bounds: RectF, viewport: RectF) -> Option<RectF> {
        let left = bounds.x.max(viewport.x);
        let top = bounds.y.max(viewport.y);
        let right = bounds.right().min(viewport.right());
        let bottom = bounds.bottom().min(viewport.bottom());
        if right - left < 0.5 || bottom - top < 0.5 {
            None
        } else {
            Some(RectF::new(left, top, right - left, bottom - top))
        }
    }

    /// Click feedback surface for the currently visible part of the row.
    pub fn click_surface(bounds: RectF, viewport: RectF) -> Option<ClickSurface> {
        Self::visible_rect(bounds, viewport).map(|r| ClickSurface::new(r, SIDE_NAV_ROW_RADIUS))
    }
}

#[cfg(windows)]
pub mod d2d {
    use super::{
        ICON_CENTER_X, ICON_SIZE, LABEL_OFFSET_X, LABEL_RIGHT_INSET, SIDE_NAV_ROW_RADIUS,
        SideNavRow, SideNavRowSpec,
    };
    use crate::theme::LumaPalette;
    use crate::widgets::{RectF, TextStyle, d2d::LumaCanvas};

    impl LumaCanvas {
        /// Draws one sidebar navigation row clipped to `viewport` and returns the hit rect
        /// (the visible intersection), or `None` when the row is fully outside the viewport.
        pub fn draw_side_nav_row(
            &self,
            bounds: RectF,
            viewport: RectF,
            spec: &SideNavRowSpec<'_>,
            state: &SideNavRow,
            palette: &LumaPalette,
            alpha: f32,
        ) -> Option<RectF> {
            let visible = SideNavRow::visible_rect(bounds, viewport)?;
            let pressed = state.pressed();
            self.push_clip(visible);
            let bg = RectF::new(bounds.x, bounds.y + if pressed { 1.0 } else { 0.0 }, bounds.w, bounds.h);
            self.draw_file_row(bg, SIDE_NAV_ROW_RADIUS, palette, spec.selected, state.hover_t(), pressed, alpha);
            let icon_color = palette.accent.mul_alpha(alpha);
            self.draw_luma_icon(
                spec.icon,
                bounds.x + ICON_CENTER_X,
                bounds.y + bounds.h * 0.5,
                ICON_SIZE,
                icon_color,
            );
            let label_rect = RectF::new(
                bounds.x + LABEL_OFFSET_X,
                bounds.y,
                (bounds.w - LABEL_OFFSET_X - LABEL_RIGHT_INSET).max(0.0),
                bounds.h,
            );
            let label_color = if spec.selected {
                palette.accent
            } else {
                palette.text_primary
            };
            self.draw_text_vcenter(spec.label, label_rect, TextStyle::Body, label_color.mul_alpha(alpha));
            self.pop_clip();
            Some(visible)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visible_rect_clips_to_viewport_and_rejects_offscreen() {
        let viewport = RectF::new(0.0, 118.0, 196.0, 400.0);
        let inside = RectF::new(8.0, 130.0, 180.0, 24.0);
        assert_eq!(SideNavRow::visible_rect(inside, viewport), Some(inside));
        let partial = RectF::new(8.0, 108.0, 180.0, 24.0);
        assert_eq!(SideNavRow::visible_rect(partial, viewport), Some(RectF::new(8.0, 118.0, 180.0, 14.0)));
        let above = RectF::new(8.0, 80.0, 180.0, 24.0);
        assert_eq!(SideNavRow::visible_rect(above, viewport), None);
        let below = RectF::new(8.0, 530.0, 180.0, 24.0);
        assert_eq!(SideNavRow::visible_rect(below, viewport), None);
        assert!(SideNavRow::click_surface(above, viewport).is_none());
        let clipped = SideNavRow::click_surface(partial, viewport).unwrap();
        assert_eq!(clipped.rect, RectF::new(8.0, 118.0, 180.0, 14.0));
    }

    #[test]
    fn hover_spring_targets_and_settles() {
        let mut row = SideNavRow::new();
        assert!(!row.is_animating());
        assert_eq!(row.hover_t(), 0.0);
        assert!(row.set_hover(true));
        assert!(!row.set_hover(true));
        let mut steps = 0;
        while row.tick(1.0 / 60.0) && steps < 600 {
            steps += 1;
        }
        assert!(row.hover_t() > 0.98, "hover={}", row.hover_t());
        assert!(!row.is_animating());
        assert!(row.set_hover(false));
        let mut back = 0;
        while row.tick(1.0 / 60.0) && back < 600 {
            back += 1;
        }
        assert!(row.hover_t() < 0.02, "hover={}", row.hover_t());
        assert!(steps > 0 && back > 0);
    }

    #[test]
    fn pressed_and_selected_are_independent_of_hover() {
        let mut row = SideNavRow::new();
        row.set_pressed(true);
        assert!(row.pressed());
        assert_eq!(row.hover_t(), 0.0);
        let spec = SideNavRowSpec { label: "打印机", icon: LumaIcon::Printer, selected: true };
        assert_eq!(spec.label, "打印机");
        assert!(spec.selected);
        row.set_pressed(false);
        assert!(!row.pressed());
    }
}

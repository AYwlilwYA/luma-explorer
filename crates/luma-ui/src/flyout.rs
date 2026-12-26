//! Unified adaptive Flyout / Status-Bar Popup container (`luma-ui::flyout`).
//!
//! Features:
//! - **Icon Split-Extrude + 3D Perspective Hinge**: Instead of popping out of thin air, the
//!   container splits open at the anchor edge with a luminous seam, squeezes/extrudes out from
//!   the anchor bounds, and swings forward with 3D perspective foreshortening & specular sheen.
//! - **Adaptive Size Morphing**: Switching content while open smoothly morphs width & height.
//! - **Viewport-Aware Auto-Flip**: Automatically flips `Up`/`Down`/`Left`/`Right` near edges.

use crate::motion::{SpringValue, effective_motion_level};
use crate::widgets::RectF;

/// Preferred expansion direction from the anchor control.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlyoutDirection {
    /// Expands upward from the anchor (e.g., bottom taskbar / Dock).
    Up,
    /// Expands downward from the anchor (e.g., top status bar).
    Down,
    /// Expands to the left of the anchor.
    Left,
    /// Expands to the right of the anchor.
    Right,
}

impl FlyoutDirection {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Up => "向上展开",
            Self::Down => "向下展开",
            Self::Left => "向左展开",
            Self::Right => "向右展开",
        }
    }
}

/// Reusable adaptive flyout container with icon split-extrude, 3D perspective hinge,
/// spring size morphing, and viewport-aware auto-flip + edge clamping.
#[derive(Debug, Clone)]
pub struct FlyoutContainer {
    pub open: bool,
    pub direction: FlyoutDirection,
    pub anchor: RectF,
    pub open_spring: SpringValue,
    pub width_spring: SpringValue,
    pub height_spring: SpringValue,
    pub gap: f32,
}

impl Default for FlyoutContainer {
    fn default() -> Self {
        Self::new(FlyoutDirection::Up, 300.0, 200.0)
    }
}

impl FlyoutContainer {
    pub fn new(direction: FlyoutDirection, initial_w: f32, initial_h: f32) -> Self {
        Self {
            open: false,
            direction,
            anchor: RectF::default(),
            open_spring: SpringValue::entrance(0.0),
            width_spring: SpringValue::snappy(initial_w),
            height_spring: SpringValue::snappy(initial_h),
            gap: 8.0,
        }
    }

    pub fn set_spring_params(&mut self, stiffness: f32, damping: f32) {
        let d = (damping * 1.15).max(16.0);
        self.open_spring.stiffness = stiffness;
        self.open_spring.damping = d;
        self.width_spring.stiffness = stiffness;
        self.width_spring.damping = d;
        self.height_spring.stiffness = stiffness;
        self.height_spring.damping = d;
    }

    pub fn open_at(&mut self, anchor: RectF, content_w: f32, content_h: f32, direction: FlyoutDirection) {
        self.anchor = anchor;
        self.direction = direction;
        self.open = true;
        if effective_motion_level() == 0 {
            self.width_spring.snap(content_w);
            self.height_spring.snap(content_h);
            self.open_spring.snap(1.0);
        } else {
            if self.open_spring.value <= 0.02 {
                self.width_spring.snap(content_w);
                self.height_spring.snap(content_h);
            } else {
                self.width_spring.set_target(content_w);
                self.height_spring.set_target(content_h);
            }
            self.open_spring.set_target(1.0);
        }
    }

    /// Smoothly morphs the flyout to a new adaptive content size while staying open.
    pub fn resize_content(&mut self, content_w: f32, content_h: f32) {
        if effective_motion_level() == 0 {
            self.width_spring.snap(content_w);
            self.height_spring.snap(content_h);
        } else {
            self.width_spring.set_target(content_w);
            self.height_spring.set_target(content_h);
        }
    }

    pub fn close(&mut self) {
        self.open = false;
        if effective_motion_level() == 0 {
            self.open_spring.snap(0.0);
        } else {
            self.open_spring.set_target(0.0);
        }
    }

    pub fn tick(&mut self, dt: f32) -> bool {
        let a = self.open_spring.step(dt);
        let b = self.width_spring.step(dt);
        let c = self.height_spring.step(dt);
        a || b || c
    }

    pub fn is_animating(&self) -> bool {
        !self.open_spring.is_settled()
            || !self.width_spring.is_settled()
            || !self.height_spring.is_settled()
    }

    pub fn is_visible(&self) -> bool {
        self.open_spring.value > 0.02
    }

    /// Computes the live split-extruded + 3D-foreshortened `(container_rect, effective_direction, alpha)`
    /// clamped inside `viewport`. Automatically flips to the opposite side if the preferred side overflows.
    pub fn compute_layout(&self, viewport: RectF) -> (RectF, FlyoutDirection, f32) {
        let t = self.open_spring.value.clamp(0.0, 1.0);
        let w = self.width_spring.value.max(80.0);
        let h = self.height_spring.value.max(48.0);
        let pad = 10.0;

        let dir = match self.direction {
            FlyoutDirection::Up => {
                if self.anchor.y - self.gap - h < viewport.y + pad
                    && self.anchor.bottom() + self.gap + h <= viewport.bottom() - pad
                {
                    FlyoutDirection::Down
                } else {
                    FlyoutDirection::Up
                }
            }
            FlyoutDirection::Down => {
                if self.anchor.bottom() + self.gap + h > viewport.bottom() - pad
                    && self.anchor.y - self.gap - h >= viewport.y + pad
                {
                    FlyoutDirection::Up
                } else {
                    FlyoutDirection::Down
                }
            }
            FlyoutDirection::Left => {
                if self.anchor.x - self.gap - w < viewport.x + pad
                    && self.anchor.right() + self.gap + w <= viewport.right() - pad
                {
                    FlyoutDirection::Right
                } else {
                    FlyoutDirection::Left
                }
            }
            FlyoutDirection::Right => {
                if self.anchor.right() + self.gap + w > viewport.right() - pad
                    && self.anchor.x - self.gap - w >= viewport.x + pad
                {
                    FlyoutDirection::Left
                } else {
                    FlyoutDirection::Right
                }
            }
        };

        let acx = self.anchor.x + self.anchor.w * 0.5;
        let acy = self.anchor.y + self.anchor.h * 0.5;

        let (raw_x, raw_y) = match dir {
            FlyoutDirection::Up => (acx - w * 0.5, self.anchor.y - self.gap - h),
            FlyoutDirection::Down => (acx - w * 0.5, self.anchor.bottom() + self.gap),
            FlyoutDirection::Left => (self.anchor.x - self.gap - w, acy - h * 0.5),
            FlyoutDirection::Right => (self.anchor.right() + self.gap, acy - h * 0.5),
        };

        let min_x = viewport.x + pad;
        let max_x = (viewport.right() - w - pad).max(min_x);
        let min_y = viewport.y + pad;
        let max_y = (viewport.bottom() - h - pad).max(min_y);
        let target_r = RectF::new(raw_x.clamp(min_x, max_x), raw_y.clamp(min_y, max_y), w, h);

        // Split-extrude origin slice right at the anchor's exit mouth
        let origin_r = match dir {
            FlyoutDirection::Up => RectF::new(
                self.anchor.x.clamp(min_x, max_x),
                (self.anchor.y - 6.0).max(min_y),
                self.anchor.w.clamp(36.0, w),
                10.0,
            ),
            FlyoutDirection::Down => RectF::new(
                self.anchor.x.clamp(min_x, max_x),
                self.anchor.bottom() - 4.0,
                self.anchor.w.clamp(36.0, w),
                10.0,
            ),
            FlyoutDirection::Left => RectF::new(
                (self.anchor.x - 6.0).max(min_x),
                self.anchor.y.clamp(min_y, max_y),
                10.0,
                self.anchor.h.clamp(28.0, h),
            ),
            FlyoutDirection::Right => RectF::new(
                self.anchor.right() - 4.0,
                self.anchor.y.clamp(min_y, max_y),
                10.0,
                self.anchor.h.clamp(28.0, h),
            ),
        };

        // 3D perspective hinge foreshortening: unfolds from ~46 deg at t=0 to 0 deg at t=1
        let theta = (1.0 - t).powf(1.25) * 0.80;
        let foreshorten = theta.cos().clamp(0.45, 1.0);
        let extrude_t = (t * foreshorten + t * (1.0 - foreshorten) * t).clamp(0.0, 1.0);
        let cur_r = origin_r.lerp(target_r, extrude_t);

        (cur_r, dir, t)
    }
}

#[cfg(windows)]
pub mod d2d {
    use super::{FlyoutContainer, FlyoutDirection};
    use crate::theme::{LumaPalette, Rgba};
    use crate::widgets::RectF;
    use crate::widgets::d2d::LumaCanvas;
    use windows::Win32::Graphics::Direct2D::D2D1_LAYER_PARAMETERS;

    impl LumaCanvas {
        /// Paints the unified Luma glass Flyout shell with **Icon Split-Extrude + 3D Perspective Hinge**
        /// (luminous anchor split seam, 3D tilted depth shadow, perspective foreshortened glass body,
        /// and dynamic specular light sweep) and returns `(outer_rect, effective_dir, alpha)`.
        pub fn draw_flyout_shell(
            &self,
            flyout: &FlyoutContainer,
            viewport: RectF,
            corner_radius: f32,
            palette: &LumaPalette,
        ) -> Option<(RectF, FlyoutDirection, f32)> {
            if !flyout.is_visible() {
                return None;
            }
            let (rect, dir, alpha) = flyout.compute_layout(viewport);
            let tilt = (1.0 - alpha).clamp(0.0, 1.0);

            // 1) Luminous split-seam mouth on the anchor edge while the window is extruding out!
            let seam_glow = (alpha * std::f32::consts::PI).sin().clamp(0.0, 1.0);
            if seam_glow > 0.02 && flyout.anchor.w > 1.0 && flyout.anchor.h > 1.0 {
                let seam_col = palette.accent.with_alpha(0.65 * seam_glow);
                let seam_r = match dir {
                    FlyoutDirection::Up => RectF::new(flyout.anchor.x + 6.0, flyout.anchor.y - 2.0, (flyout.anchor.w - 12.0).max(8.0), 3.0),
                    FlyoutDirection::Down => RectF::new(flyout.anchor.x + 6.0, flyout.anchor.bottom() - 1.0, (flyout.anchor.w - 12.0).max(8.0), 3.0),
                    FlyoutDirection::Left => RectF::new(flyout.anchor.x - 2.0, flyout.anchor.y + 4.0, 3.0, (flyout.anchor.h - 8.0).max(8.0)),
                    FlyoutDirection::Right => RectF::new(flyout.anchor.right() - 1.0, flyout.anchor.y + 4.0, 3.0, (flyout.anchor.h - 8.0).max(8.0)),
                };
                self.fill_rounded(seam_r, 1.5, seam_col);
            }

            // 2) Subtle 3D perspective hinge transform around the anchor mouth during unfold/fold
            let mut identity = D2D1_LAYER_PARAMETERS::default().maskTransform;
            identity.M11 = 1.0;
            identity.M22 = 1.0;
            let use_3d = tilt > 0.01;
            if use_3d {
                let (px, py) = match dir {
                    FlyoutDirection::Up => (rect.x + rect.w * 0.5, rect.bottom()),
                    FlyoutDirection::Down => (rect.x + rect.w * 0.5, rect.y),
                    FlyoutDirection::Left => (rect.right(), rect.y + rect.h * 0.5),
                    FlyoutDirection::Right => (rect.x, rect.y + rect.h * 0.5),
                };
                let (sx, sy, skew_x, skew_y) = match dir {
                    FlyoutDirection::Up => (1.0 - tilt * 0.08, 1.0 - tilt * 0.14, -tilt * 0.075, 0.0),
                    FlyoutDirection::Down => (1.0 - tilt * 0.08, 1.0 - tilt * 0.14, tilt * 0.075, 0.0),
                    FlyoutDirection::Left => (1.0 - tilt * 0.14, 1.0 - tilt * 0.08, 0.0, -tilt * 0.075),
                    FlyoutDirection::Right => (1.0 - tilt * 0.14, 1.0 - tilt * 0.08, 0.0, tilt * 0.075),
                };
                let mut m = identity;
                m.M11 = sx;
                m.M12 = skew_y;
                m.M21 = skew_x;
                m.M22 = sy;
                m.M31 = px - (px * sx + py * skew_x);
                m.M32 = py - (px * skew_y + py * sy);
                unsafe {
                    self.target.SetTransform(&m);
                }
            }

            // 3) Dynamic 3D depth shadow (deeper when angled forward in 3D)
            let depth_y = 4.0 + tilt * 10.0;
            let shadow = RectF::new(rect.x - 4.0, rect.y + depth_y, rect.w + 8.0, rect.h + 6.0);
            self.fill_rounded(
                shadow,
                corner_radius + 3.0,
                Rgba::new(0.0, 0.0, 0.0, (0.34 + 0.14 * tilt) * alpha),
            );

            // 4) Main frosted obsidian glass surface (subtle hairline rim — zero bright ring)
            let glass_bg = if palette.is_dark {
                Rgba::from_u8(20, 23, 30, 240).mul_alpha(alpha)
            } else {
                Rgba::from_u8(248, 250, 254, 246).mul_alpha(alpha)
            };
            self.fill_rounded(rect, corner_radius, glass_bg);
            self.stroke_rounded(rect, corner_radius, 1.0, palette.card_border.mul_alpha(alpha));

            // 5) 3D perspective specular glass sweep (glints as the surface rotates into 2D)
            if tilt > 0.02 {
                let sweep_h = (rect.h * 0.45).max(16.0);
                let sweep_y = rect.y + (1.0 - tilt) * (rect.h - sweep_h).max(0.0) * 0.35;
                self.fill_rounded(
                    RectF::new(rect.x + 2.0, sweep_y, (rect.w - 4.0).max(0.0), sweep_h),
                    corner_radius,
                    Rgba::new(1.0, 1.0, 1.0, 0.11 * tilt * alpha),
                );
            }

            // Specular top rim
            let pad = (corner_radius + 2.0).min(rect.w * 0.4);
            self.fill_rect(
                RectF::new(rect.x + pad, rect.y + 0.8, (rect.w - pad * 2.0).max(0.0), 1.0),
                palette.specular_top.mul_alpha(alpha),
            );
            self.draw_proximity_reveal(rect, corner_radius, palette, alpha, false);

            if use_3d {
                unsafe {
                    self.target.SetTransform(&identity);
                }
            }
            Some((rect, dir, alpha))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::motion::set_global_motion_level;

    #[test]
    fn flyout_auto_flips_and_morphs_size() {
        set_global_motion_level(2);
        let vp = RectF::new(0.0, 0.0, 800.0, 600.0);
        let mut f = FlyoutContainer::new(FlyoutDirection::Up, 300.0, 220.0);
        // Anchor near top edge -> Up cannot fit -> must auto-flip to Down!
        f.open_at(RectF::new(350.0, 20.0, 80.0, 28.0), 300.0, 220.0, FlyoutDirection::Up);
        for _ in 0..45 {
            f.tick(1.0 / 60.0);
        }
        let (r1, dir1, alpha1) = f.compute_layout(vp);
        assert_eq!(dir1, FlyoutDirection::Down);
        assert!(alpha1 > 0.95);
        assert!(r1.y >= 48.0);

        // Adaptive size morph while open
        f.resize_content(380.0, 260.0);
        for _ in 0..45 {
            f.tick(1.0 / 60.0);
        }
        let (r2, _, _) = f.compute_layout(vp);
        assert!((r2.w - 380.0).abs() < 3.0);
        assert!((r2.h - 260.0).abs() < 3.0);
    }
}

/// 居中面板只改变透明度，输入坐标始终匹配布局。
#[cfg(windows)]
pub fn draw_modal_transition(target:&windows::Win32::Graphics::Direct2D::ID2D1RenderTarget, progress:f32, paint:impl FnOnce()) {
    use windows::Win32::Graphics::Direct2D::*;
    let opacity=progress.clamp(0.,1.);
    if opacity>=0.999 { paint(); return; }
    unsafe {
        let Ok(layer)=target.CreateLayer(None) else {paint();return;};
        let mut params=D2D1_LAYER_PARAMETERS::default();
        params.contentBounds=RectF::new(0.,0.,target.GetSize().width,target.GetSize().height).to_d2d();
        params.opacity=opacity;
        params.maskTransform.M11=1.;
        params.maskTransform.M22=1.;
        target.PushLayer(&params,&layer);
        paint();
        target.PopLayer();
    }
}

use crate::{ClickEffectStyle, RectF, RippleLayer, RipplePool, current_motion_budget};

pub const DEFAULT_STRENGTH: f32 = 0.24;
pub const DEFAULT_HALO_RADIUS: f32 = 46.0;

pub fn strength_scale(value: f32) -> f32 {
    if !value.is_finite() {
        return 0.;
    }
    value.clamp(0., 0.45) / DEFAULT_STRENGTH
}

/// Spawns a localized circular click halo at `(x, y)` on `RippleLayer::Overlay`.
/// The halo immediately transitions into its smooth expand-and-dissolve curve so
/// standalone apps can invoke it directly in `WM_LBUTTONDOWN` without requiring a
/// matching release call.
pub fn spawn_click_halo(pool: &mut RipplePool, x: f32, y: f32, radius: f32) {
    if !current_motion_budget().allows_reveal_highlight || !x.is_finite() || !y.is_finite() {
        return;
    }
    let r = if radius.is_finite() && radius > 0.0 {
        radius.clamp(16.0, 140.0)
    } else {
        DEFAULT_HALO_RADIUS
    };
    // Pure borderless circular click ripple matching UI Studio's background wave:
    // use LocalPool (soft radial gradient, rim_alpha = 0, no CenterInk inner dot)
    // and a generous clip box so no outer stroke ring or hard circular cut-off ever appears.
    let clip_half = (r * 1.44).min(118.0) + 12.0;
    let prev_len = pool.ripples.len();
    pool.trigger_layered(
        x,
        y,
        r,
        RippleLayer::Overlay,
        x - clip_half,
        y - clip_half,
        clip_half * 2.0,
        clip_half * 2.0,
        0.0,
    );
    if pool.ripples.len() > prev_len || prev_len >= 8 {
        if let Some(last) = pool.ripples.last_mut() {
            // 背景光斑使用请求半径，避免按包围盒远角重新放大后被方形裁切。
            last.max_radius = r;
            last.style = ClickEffectStyle::LocalPool;
            last.release();
        }
    }
}

/// Renders all active click halos (`RippleLayer::Overlay`) from `pool` onto `canvas`.
#[cfg(windows)]
pub fn draw_click_halos(
    canvas: &crate::LumaCanvas,
    pool: &RipplePool,
    palette: &crate::LumaPalette,
    strength_scale: f32,
) {
    if pool.ripples.is_empty() {
        return;
    }
    canvas.draw_ripples_for_layer(pool, RippleLayer::Overlay, palette, strength_scale);
}

impl RipplePool {
    /// Convenience method delegating to [`spawn_click_halo`].
    pub fn spawn_click_halo(&mut self, x: f32, y: f32, radius: f32) {
        spawn_click_halo(self, x, y, radius);
    }
}

#[cfg(windows)]
impl crate::LumaCanvas {
    /// Convenience method delegating to [`draw_click_halos`].
    pub fn draw_click_halos(
        &self,
        pool: &RipplePool,
        palette: &crate::LumaPalette,
        strength_scale: f32,
    ) {
        draw_click_halos(self, pool, palette, strength_scale);
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ClickSurface {
    pub rect: RectF,
    pub radius: f32,
}

impl ClickSurface {
    pub fn new(rect: RectF, radius: f32) -> Self {
        Self {
            rect,
            radius: radius.max(0.).min(rect.w.min(rect.h).max(0.) * 0.5),
        }
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        self.rect.contains(x, y) && self.rect.inset(self.radius, self.radius).distance_to_point(x, y) <= self.radius
    }

    pub fn press(
        self,
        pool: &mut RipplePool,
        point: (f32, f32),
        layer: RippleLayer,
        strength: f32,
    ) {
        let r = self.rect;
        if strength_scale(strength) <= 0.002
            || r.w <= 0.5
            || r.h <= 0.5
            || !r.contains(point.0, point.1)
        {
            return;
        }
        pool.trigger_layered(
            point.0,
            point.1,
            r.w.hypot(r.h),
            layer,
            r.x,
            r.y,
            r.w,
            r.h,
            self.radius,
        );
    }
}

pub fn tick(pool: &mut RipplePool, dt: f32) -> bool {
    if !current_motion_budget().allows_reveal_highlight {
        pool.ripples.clear();
        return false;
    }
    pool.tick(dt)
}

impl RipplePool {
    // 每次点击只在命中的最内层表面生成一条波纹。
    pub fn press_ink(&mut self, point: (f32, f32), surface: Option<ClickSurface>) {
        self.press_ink_level(point, surface, current_motion_budget().level);
    }

    pub fn press_ink_layer(&mut self, point: (f32, f32), surface: ClickSurface, layer: RippleLayer) {
        self.start_ink(point, surface, layer, current_motion_budget().level, false);
    }

    pub fn hold_ink_layer(&mut self, point: (f32, f32), surface: ClickSurface, layer: RippleLayer) {
        self.start_ink(point, surface, layer, current_motion_budget().level, true);
    }

    pub fn press_bar_ink(&mut self, point: (f32, f32), surface: Option<ClickSurface>) {
        self.press_bar_level(point, surface, current_motion_budget().level);
    }

    fn press_bar_level(&mut self, (x, y): (f32, f32), surface: Option<ClickSurface>, level: u8) {
        if let Some(s) = surface {
            if !x.is_finite() || !y.is_finite() || s.rect.w <= 1. || s.rect.h <= 1. { return; }
            let r = s.rect.inset(0.5, 0.5);
            let point = (x.clamp(r.x, r.right()), y.clamp(r.y, r.bottom()));
            self.start_ink(point, s, RippleLayer::Top, level, true);
        } else {
            self.start_ink((x, y), Self::blank_surface(x, y), RippleLayer::Base, level, true);
        }
    }

    fn blank_surface(x: f32, y: f32) -> ClickSurface {
        ClickSurface::new(RectF::new(x - 160., y - 160., 320., 320.), 0.)
    }

    fn press_ink_level(&mut self, (x, y): (f32, f32), surface: Option<ClickSurface>, level: u8) {
        match surface {
            Some(s) => self.start_ink((x, y), s, RippleLayer::Top, level, false),
            None => self.start_ink((x, y), Self::blank_surface(x, y), RippleLayer::Base, level, false),
        }
    }

    fn start_ink(&mut self, (x, y): (f32, f32), s: ClickSurface, layer: RippleLayer, level: u8, hold: bool) {
        let r = s.rect;
        if level == 0 || ![x, y, r.x, r.y, r.w, r.h].iter().all(|v| v.is_finite())
            || r.w <= 1. || r.h <= 1. || !r.contains(x, y) { return; }
        self.release_all();
        let mut wave = crate::ClickRipple { style: self.style, ..Default::default() };
        wave.begin_wave((x, y), 160., layer, (r.x, r.y, r.w, r.h, s.radius));
        wave.progress = if level == 1 { 1. } else { 0.022 };
        if !hold || level == 1 { wave.release(); }
        while self.ripples.len() >= 8 { self.ripples.remove(0); }
        self.ripples.push(wave);
    }

    // 结束帧也通知宿主清除最后一次绘制。
    pub fn tick_ink(&mut self, dt: f32) -> bool {
        self.tick_ink_level(dt, current_motion_budget().level)
    }

    fn tick_ink_level(&mut self, dt: f32, level: u8) -> bool {
        if self.ripples.is_empty() { return false; }
        let dt = if dt.is_finite() { dt.clamp(0., 0.040) } else { 0.016 };
        match level {
            0 => self.ripples.clear(),
            1 => self.ripples.retain_mut(|r| {
                r.release();
                r.progress = 1.;
                r.release_elapsed += dt * r.style.fade_sec() / 0.18;
                r.release_elapsed < r.style.fade_sec()
            }),
            _ => { self.tick(dt); }
        }
        true
    }

    pub fn shift_ink_y(&mut self, dy: f32) {
        if !dy.is_finite() { return; }
        for ripple in &mut self.ripples {
            ripple.origin_y += dy;
            ripple.clip_y += dy;
        }
    }
}

#[cfg(windows)]
impl crate::LumaCanvas {
    pub fn draw_ink(&self, pool: &RipplePool, palette: &crate::LumaPalette, strength: f32) {
        for layer in [RippleLayer::Base, RippleLayer::Mid, RippleLayer::Top, RippleLayer::Overlay] {
            self.draw_ink_layer(pool, palette, strength, layer);
        }
    }

    pub fn draw_ink_layer(&self, pool: &RipplePool, palette: &crate::LumaPalette, strength: f32, layer: RippleLayer) {
        if !strength.is_finite() || strength <= 0.002 || pool.ripples.is_empty() { return; }
        let scale = match current_motion_budget().level {
            0 => return,
            1 => strength * 0.65,
            _ => strength,
        };
        self.draw_ripples_for_layer(pool, layer, palette, scale);
    }

    pub fn draw_bar_ink(&self, pool: &RipplePool, palette: &crate::LumaPalette, clip: ClickSurface) {
        self.draw_bar_layer(pool, palette, clip, RippleLayer::Base);
        self.draw_bar_layer(pool, palette, clip, RippleLayer::Top);
    }

    pub fn draw_bar_layer(&self, pool: &RipplePool, palette: &crate::LumaPalette, clip: ClickSurface, layer: RippleLayer) {
        if clip.rect.w <= 0. || clip.rect.h <= 0. || pool.ripples.is_empty() { return; }
        let scale = match current_motion_budget().level { 0 => return, 1 => 0.65, _ => 1. };
        self.push_clip(clip.rect);
        for wave in &pool.ripples {
            if wave.layer != layer || wave.origin_x < clip.rect.x || wave.origin_x >= clip.rect.right() { continue; }
            let mut wave = *wave;
            if wave.layer == RippleLayer::Base {
                wave.clip_x = clip.rect.x;
                wave.clip_y = clip.rect.y;
                wave.clip_w = clip.rect.w;
                wave.clip_h = clip.rect.h;
                wave.clip_radius = clip.radius;
            }
            self.draw_ripple_for_layer(&wave, wave.layer, palette, scale);
        }
        self.pop_clip();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bar_press_is_one_local_ripple_including_screen_edge_hits() {
        let mut pool = RipplePool::default();
        let b = crate::flat_app::StartButton::new(48., true);
        for (x, y) in [(10.5, 0.), (54., 48.), (32.5, 24.)] {
            pool.press_bar_level((x, y), Some(b.surface), 2);
        }
        assert_eq!(pool.ripples.len(), 3);
        for r in &pool.ripples {
            assert_eq!(r.layer, RippleLayer::Top);
            assert_eq!((r.clip_x, r.clip_w, r.clip_radius), (14.5, 36., 10.));
            assert!(b.surface.rect.contains(r.origin_x, r.origin_y));
        }
        pool.press_bar_level((190., 20.), None, 2);
        assert_eq!(pool.ripples.last().unwrap().layer, RippleLayer::Base);
        pool.press_bar_level((190., 20.), None, 0);
        assert_eq!(pool.ripples.len(), 4);
        pool.press_bar_level((11., 4.), Some(b.surface), 1);
        assert_eq!(pool.ripples.last().unwrap().progress, 1.);
        for _ in 0..30 { pool.tick_ink_level(0.04, 2); }
        assert!(pool.ripples.is_empty());
    }

    #[test]
    fn ink_control_and_blank_first_frame_fade_and_final_clear() {
        let rect = ClickSurface::new(RectF::new(8., 4., 316., 42.), 9.);
        for surface in [Some(rect), None] {
            let mut pool = RipplePool::default();
            pool.press_ink_level((12., 15.), surface, 2);
            assert_eq!(pool.ripples.len(), 1);
            assert!(pool.ripples.iter().all(|r| r.progress > 0. && !r.held));
            let wave = pool.ripples[0];
            if surface.is_some() {
                assert_eq!(wave.layer, RippleLayer::Top);
                assert_eq!((wave.clip_x, wave.clip_y, wave.clip_radius), (8., 4., 9.));
                assert_eq!(wave.max_radius, 312_f32.hypot(31.) + 4.);
            } else {
                assert_eq!(wave.layer, RippleLayer::Base);
                assert_eq!(wave.max_radius, 160.);
            }
            pool.shift_ink_y(-5.);
            assert!(pool.ripples.iter().all(|r| r.origin_y == 10.));
            let mut frames = 0;
            let mut opacity = 1.;
            while pool.tick_ink_level(1. / 60., 2) {
                frames += 1;
                if let Some(r) = pool.ripples.first() {
                    assert!(r.release_fade() <= opacity + 0.0001);
                    opacity = r.release_fade();
                }
                assert!(frames < 60);
            }
            assert!(frames >= 32 && pool.ripples.is_empty() && !pool.is_animating());
        }
    }

    #[test]
    fn ink_reduced_fades_without_growing_and_off_clears_once() {
        let mut pool = RipplePool::default();
        pool.press_ink_level((16., 16.), None, 0);
        assert!(!pool.is_animating());
        pool.press_ink_level((16., 16.), None, 1);
        assert!(pool.tick_ink_level(0.05, 1));
        assert_eq!(pool.ripples[0].progress, 1.);
        assert!(pool.ripples[0].release_fade() < 1.);
        assert!(pool.tick_ink_level(0.05, 0));
        assert!(!pool.tick_ink_level(0.05, 0));
        for _ in 0..16 { pool.press_ink_level((16., 16.), None, 2); }
        assert_eq!(pool.ripples.len(), 8);
        for _ in 0..10 { assert!(pool.tick_ink_level(0.5, 2)); }
        assert!(pool.is_animating());
    }

    #[test]
    fn default_strength_and_explicit_zero() {
        assert_eq!(strength_scale(DEFAULT_STRENGTH), 1.);
        assert_eq!(strength_scale(0.), 0.);
        assert_eq!(strength_scale(f32::NAN), 0.);
        assert_eq!(strength_scale(1.), strength_scale(0.45));
        let mut pool = RipplePool::default();
        let target = ClickSurface::new(RectF::new(10., 10., 55., 24.), 30.);
        assert_eq!(target.radius, 12.);
        target.press(&mut pool, (16., 16.), RippleLayer::Top, 0.);
        target.press(&mut pool, (90., 25.), RippleLayer::Top, DEFAULT_STRENGTH);
        assert!(pool.ripples.is_empty());
    }
    #[test]
    fn held_then_released_returns_to_idle() {
        let mut pool = RipplePool::default();
        let target = ClickSurface::new(RectF::new(1., 1., 50., 20.), 6.);
        target.press(
            &mut pool,
            (10., 10.),
            RippleLayer::Overlay,
            DEFAULT_STRENGTH,
        );
        if !current_motion_budget().allows_reveal_highlight {
            assert!(pool.ripples.is_empty());
            return;
        }
        assert!(pool.is_animating());
        for _ in 0..90 {
            tick(&mut pool, 1. / 60.);
        }
        assert!(!pool.is_animating());
        assert_eq!(pool.ripples.len(), 1);
        pool.release_all();
        assert!(pool.is_animating());
        for _ in 0..90 {
            tick(&mut pool, 1. / 60.);
        }
        assert!(!pool.is_animating());
        assert!(pool.ripples.is_empty());
    }
    #[test]
    fn floating_halo_fades_before_clip_edges_at_all_sizes() {
        let mut pool = RipplePool::default();
        for radius in [16., 24., 48., 82., 140., 180., 0., f32::NAN, 48., 24.] {
            spawn_click_halo(&mut pool, 161., 108., radius);
            if !current_motion_budget().allows_reveal_highlight {
                assert!(pool.ripples.is_empty());
                continue;
            }
            let r = pool.ripples.last().unwrap();
            let extent = 10. + (r.max_radius * 1.44).min(118.);
            assert!(extent + 1. <= r.clip_w.min(r.clip_h) * 0.5);
            assert!((r.origin_x - r.clip_x - r.clip_w * 0.5).abs() < 0.001);
            assert!((r.origin_y - r.clip_y - r.clip_h * 0.5).abs() < 0.001);
            assert!(pool.ripples.len() <= 8);
        }
    }
    #[test]
    fn click_halo_auto_dissolves_to_idle() {
        let mut pool = RipplePool::default();
        pool.style = ClickEffectStyle::WaterRim;
        spawn_click_halo(&mut pool, 120., 80., 0.);
        if !current_motion_budget().allows_reveal_highlight {
            assert!(pool.ripples.is_empty());
            return;
        }
        assert_eq!(pool.ripples.len(), 1);
        assert_eq!(pool.ripples[0].layer, RippleLayer::Overlay);
        assert_eq!(pool.ripples[0].style, ClickEffectStyle::LocalPool);
        assert_eq!(pool.ripples[0].clip_radius, 0.0);
        assert!(!pool.ripples[0].held);
        assert!(pool.is_animating());
        for _ in 0..120 {
            tick(&mut pool, 1. / 60.);
        }
        assert!(!pool.is_animating());
        assert!(pool.ripples.is_empty());
    }
}

//! Demand-driven damped spring physics tuned for high-refresh (120–180Hz) displays
//! with guaranteed zero idle CPU once settled.

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

/// Global motion level shared across all springs in the process:
/// `0 = Off` (zero timers / 1-frame snap), `1 = Reduced` (60Hz pure fade), `2 = Full` (120-180Hz physics).
static GLOBAL_MOTION_LEVEL: AtomicU8 = AtomicU8::new(2);

/// Tracks whether the OS "Reduce motion" / client-area animation disabled preference is active.
static OS_REDUCE_MOTION: AtomicBool = AtomicBool::new(false);

/// Real performance budget derived from the effective motion tier (Q16-P1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MotionBudget {
    /// Effective level: 0 = Off, 1 = Reduced, 2 = Full.
    pub level: u8,
    /// Target animation refresh rate in Hz (0 = no animation timers, 60 = Reduced, 180 = Full).
    pub target_hz: u32,
    /// Minimum frame interval in milliseconds for timer pacing (0 when Off).
    pub frame_interval_ms: u32,
    /// Whether hover-only cursor moves should trigger continuous animation repaints.
    pub allows_hover_repaint: bool,
    /// Whether Fluent Reveal Highlight glow is enabled.
    pub allows_reveal_highlight: bool,
    /// Whether origin-anchored transform scaling and diagonal-up offsets are enabled.
    pub allows_physics_transform: bool,
    /// Whether per-item staggered entrance choreography is enabled.
    pub allows_stagger: bool,
}

impl MotionBudget {
    #[inline]
    pub const fn for_level(level: u8) -> Self {
        match level {
            0 => Self {
                level: 0,
                target_hz: 0,
                frame_interval_ms: 0,
                allows_hover_repaint: false,
                allows_reveal_highlight: false,
                allows_physics_transform: false,
                allows_stagger: false,
            },
            1 => Self {
                level: 1,
                target_hz: 60,
                frame_interval_ms: 16,
                allows_hover_repaint: false,
                allows_reveal_highlight: false,
                allows_physics_transform: false,
                allows_stagger: false,
            },
            _ => Self {
                level: 2,
                target_hz: 180,
                frame_interval_ms: 6,
                allows_hover_repaint: true,
                allows_reveal_highlight: true,
                allows_physics_transform: true,
                allows_stagger: true,
            },
        }
    }
}

#[inline]
pub fn set_global_motion_level(level: u8) {
    GLOBAL_MOTION_LEVEL.store(level.min(2), Ordering::Relaxed);
}

#[inline]
pub fn set_os_reduce_motion(reduced: bool) {
    OS_REDUCE_MOTION.store(reduced, Ordering::Relaxed);
}

/// Returns the effective motion level after honoring OS `SPI_GETCLIENTAREAANIMATION`
/// and `SPI_GETHIGHCONTRAST`: when OS animations are disabled or High Contrast is active,
/// ALL animations degrade immediately to `Off (0)` (instant snap, zero semi-transparent ghost frames).
#[inline]
pub fn effective_motion_level() -> u8 {
    if OS_REDUCE_MOTION.load(Ordering::Relaxed) {
        return 0;
    }
    GLOBAL_MOTION_LEVEL.load(Ordering::Relaxed)
}

#[inline]
pub fn global_motion_level() -> u8 {
    effective_motion_level()
}

#[inline]
pub fn current_motion_budget() -> MotionBudget {
    MotionBudget::for_level(effective_motion_level())
}

/// Critically/slightly under-damped spring scalar driven by real frame `dt` (seconds).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpringValue {
    pub value: f32,
    pub velocity: f32,
    pub target: f32,
    pub stiffness: f32,
    pub damping: f32,
}

impl SpringValue {
    /// Snappy, crisp UI spring (hover lift, highlight glide, tab indicator).
    pub const fn snappy(initial: f32) -> Self {
        Self {
            value: initial,
            velocity: 0.0,
            target: initial,
            stiffness: 380.0,
            damping: 30.0,
        }
    }

    /// Crisp Q-elastic spring for Dock shrink-back & style transitions (slight overshoot, fast settle).
    pub const fn bouncy(initial: f32) -> Self {
        Self {
            value: initial,
            velocity: 0.0,
            target: initial,
            stiffness: 340.0,
            damping: 20.5,
        }
    }

    /// Silky entrance spring (slide-in Dock, Start Menu, context menu, drop outline alpha).
    pub const fn smooth(initial: f32) -> Self {
        Self {
            value: initial,
            velocity: 0.0,
            target: initial,
            stiffness: 260.0,
            damping: 26.0,
        }
    }

    /// Crisp ~240ms panel entrance spring (Start Menu, Context Menu, Alt+Tab, Dock width).
    pub const fn entrance(initial: f32) -> Self {
        Self {
            value: initial,
            velocity: 0.0,
            target: initial,
            stiffness: 576.0,
            damping: 48.0,
        }
    }

    /// Critically-damped ~270ms flight spring for Alt+Tab two-stage bookshelf pull-out (NO double easing!).
    pub const fn flight(initial: f32) -> Self {
        Self {
            value: initial,
            velocity: 0.0,
            target: initial,
            stiffness: 400.0,
            damping: 40.0,
        }
    }

    /// Refined ~160ms hover wave spring (damping ratio ~0.85, zero excessive bounce).
    pub const fn hover_wave(initial: f32) -> Self {
        Self {
            value: initial,
            velocity: 0.0,
            target: initial,
            stiffness: 900.0,
            damping: 60.0,
        }
    }

    /// Silky, critically-damped list scroll spring (Start Menu A-Z list).
    pub const fn scroll(initial: f32) -> Self {
        Self {
            value: initial,
            velocity: 0.0,
            target: initial,
            stiffness: 784.0,
            damping: 56.0,
        }
    }

    /// Graceful ~440ms progress-ring sweep spring for Radial Taskbar open/close.
    pub const fn radial_open(initial: f32) -> Self {
        Self {
            value: initial,
            velocity: 0.0,
            target: initial,
            stiffness: 56.0,
            damping: 15.0,
        }
    }

    /// Smooth angular selection glide spring for Radial Taskbar.
    pub const fn radial_select(initial: f32) -> Self {
        Self {
            value: initial,
            velocity: 0.0,
            target: initial,
            stiffness: 150.0,
            damping: 23.0,
        }
    }

    /// Ultra-responsive cursor-tracking glide spring (drop outline & thumbnail tracking).
    pub const fn glide(initial: f32) -> Self {
        Self {
            value: initial,
            velocity: 0.0,
            target: initial,
            stiffness: 520.0,
            damping: 38.0,
        }
    }

    #[inline]
    pub fn set_target(&mut self, target: f32) {
        self.target = target;
    }

    #[inline]
    pub fn snap(&mut self, val: f32) {
        self.value = val;
        self.target = val;
        self.velocity = 0.0;
    }

    #[inline]
    pub fn is_settled(&self) -> bool {
        if self.target.abs() > 10.0 || self.value.abs() > 10.0 {
            (self.target - self.value).abs() < 0.15 && self.velocity.abs() < 0.5
        } else {
            (self.target - self.value).abs() < 0.002 && self.velocity.abs() < 0.02
        }
    }

    // 按帧间隔推进弹簧，保留交互中途反向的当前速度。
    pub fn step(&mut self, dt_secs: f32) -> bool {
        self.step_with_level(dt_secs, global_motion_level())
    }

    pub fn step_with_level(&mut self, dt_secs: f32, level: u8) -> bool {
        if level == 0 {
            let changed = (self.value - self.target).abs() > f32::EPSILON || self.velocity != 0.0;
            self.value = self.target;
            self.velocity = 0.0;
            return changed;
        }
        if self.is_settled() {
            self.value = self.target;
            self.velocity = 0.0;
            return false;
        }
        let (stiff, damp) = if level == 1 {
            // Reduced motion: critically/over-damped fast settle with zero overshoot
            let k = (self.stiffness * 2.1).max(320.0);
            let c = 2.05 * k.sqrt();
            (k, c)
        } else {
            (self.stiffness, self.damping)
        };
        let dt = dt_secs.clamp(0.0, 0.080);
        let omega = damp * 0.5;
        if stiff == omega * omega && omega > 0.0 {
            // 临界阻尼用解析解，消除不同帧率下的积分偏差。
            let x = self.value - self.target;
            let drift = (self.velocity + omega * x) * dt;
            let decay = (-omega * dt).exp();
            self.value = self.target + (x + drift) * decay;
            self.velocity = (self.velocity - omega * drift) * decay;
        } else {
            let steps = (dt * 250.0).ceil().max(1.0) as u32;
            let h = dt / steps as f32;
            for _ in 0..steps {
                self.velocity += ((self.target - self.value) * stiff - self.velocity * damp) * h;
                self.value += self.velocity * h;
            }
        }

        if self.is_settled() {
            self.value = self.target;
            self.velocity = 0.0;
            false
        } else {
            true
        }
    }
}


/// iOS-style origin-anchored expand/collapse & circular submenu reveal helper (Q16-P1).
/// Enters from the trigger origin (cursor or submenu arrow) and exits ~1.4x faster back to origin.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PopupOriginAnim {
    pub progress: SpringValue,
    pub opening: bool,
    pub origin_x: f32,
    pub origin_y: f32,
    pub elapsed: f32,
    pub duration: f32,
    pub start_val: f32,
    pub active: bool,
}

impl PopupOriginAnim {
    pub const fn closed() -> Self {
        Self {
            progress: SpringValue::entrance(0.0),
            opening: false,
            origin_x: 0.0,
            origin_y: 0.0,
            elapsed: 0.0,
            duration: 0.24,
            start_val: 0.0,
            active: false,
        }
    }

    /// Opens from `(origin_x, origin_y)` over 240ms using smooth cubic ease-out (graceful, never twitchy).
    /// Snaps instantaneously when `effective_motion_level() == 0`.
    pub fn open_from(&mut self, origin_x: f32, origin_y: f32) {
        self.origin_x = origin_x;
        self.origin_y = origin_y;
        let reversing = self.active && !self.opening;
        self.opening = true;
        if effective_motion_level() == 0 {
            self.progress.snap(1.0);
            self.elapsed = 0.0;
            self.active = false;
        } else {
            // r147: If not actively mid-close, reset settled 1.0 progress back to 0.0 so reopening
            // after non-Esc closes (click-item / click-outside) always replays the full 240ms expand!
            if !reversing {
                self.progress.snap(0.0);
            }
            self.start_val = self.progress.value.clamp(0.0, 1.0);
            self.progress.target = 1.0;
            self.elapsed = 0.0;
            self.duration = 0.24 * (1. - self.start_val).max(0.1);
            self.active = true;
        }
    }

    /// Closes back to origin over 150ms using ease-in.
    /// Snaps instantaneously when `effective_motion_level() == 0`.
    pub fn close_to_origin(&mut self) {
        self.opening = false;
        if effective_motion_level() == 0 {
            self.progress.snap(0.0);
            self.elapsed = 0.0;
            self.active = false;
        } else {
            self.start_val = self.progress.value.clamp(0.0, 1.0);
            self.progress.target = 0.0;
            self.elapsed = 0.0;
            self.duration = 0.15;
            self.active = self.start_val > 0.001;
        }
    }

    /// Steps by real wall-clock `dt_secs`. Settles at exact 240ms (open) / 150ms (close) with zero tail.
    #[inline]
    pub fn step(&mut self, dt_secs: f32) -> bool {
        if !self.active {
            return false;
        }
        if effective_motion_level() == 0 {
            let tgt = if self.opening { 1.0 } else { 0.0 };
            self.progress.snap(tgt);
            self.active = false;
            return false;
        }
        self.elapsed += dt_secs.clamp(0.001, 0.06);
        let t = (self.elapsed / self.duration).clamp(0.0, 1.0);
        let eased = if self.opening {
            1.0 - (1.0 - t).powi(3)
        } else {
            ease_in_cubic(t)
        };
        let tgt = if self.opening { 1.0 } else { 0.0 };
        self.progress.value = self.start_val + (tgt - self.start_val) * eased;
        self.progress.target = tgt;
        self.progress.velocity = 0.0;
        if t >= 1.0 {
            self.progress.snap(tgt);
            self.active = false;
            false
        } else {
            true
        }
    }

    /// Computes the animated (x, y, w, h, opacity) rectangle expanding from `(origin_x, origin_y)`
    /// to `(target_x, target_y, target_w, target_h)`. In `Reduced` mode, returns full target rect
    /// with pure opacity fade; in `Off` mode, returns full rect at 1.0 opacity.
    pub fn animated_rect(
        &self,
        target_x: f32,
        target_y: f32,
        target_w: f32,
        target_h: f32,
        level: u8,
    ) -> (f32, f32, f32, f32, f32) {
        self.animated_rect_from(target_x, target_y, target_w, target_h, self.origin_x, self.origin_y, level)
    }

    /// Computes animated `(x, y, w, h, opacity)` expanding from an explicit `(origin_x, origin_y)` anchor.
    pub fn animated_rect_from(
        &self,
        target_x: f32,
        target_y: f32,
        target_w: f32,
        target_h: f32,
        origin_x: f32,
        origin_y: f32,
        level: u8,
    ) -> (f32, f32, f32, f32, f32) {
        let p = self.progress.value.clamp(0.0, 1.0);
        if level == 0 {
            return (target_x, target_y, target_w, target_h, if self.opening { 1.0 } else { 0.0 });
        }
        if level == 1 {
            return (target_x, target_y, target_w, target_h, p);
        }
        let scale = 0.14 + 0.86 * p;
        let w = (target_w * scale).max(1.0);
        let h = (target_h * scale).max(1.0);
        let ax = origin_x.clamp(target_x, target_x + target_w);
        let ay = origin_y.clamp(target_y, target_y + target_h);
        let frac_x = if target_w > 1.0 { (ax - target_x) / target_w } else { 0.0 };
        let frac_y = if target_h > 1.0 { (ay - target_y) / target_h } else { 0.0 };
        let x = ax - w * frac_x;
        let y = ay - h * frac_y;
        let alpha = (p * 1.25).clamp(0.0, 1.0);
        (x, y, w, h, alpha)
    }

    /// Computes circular-to-rounded-rect reveal parameters `(cx, cy, radius, corner_radius, alpha)`
    /// for Level-2 submenus expanding from the parent arrow point.
    pub fn submenu_circle_reveal(
        &self,
        target_x: f32,
        target_y: f32,
        target_w: f32,
        target_h: f32,
        final_corner_radius: f32,
        level: u8,
    ) -> (f32, f32, f32, f32, f32) {
        let p = self.progress.value.clamp(0.0, 1.0);
        let ax = self.origin_x.clamp(target_x, target_x + target_w);
        let ay = self.origin_y.clamp(target_y, target_y + target_h);
        let max_dx = (ax - target_x).max((target_x + target_w) - ax);
        let max_dy = (ay - target_y).max((target_y + target_h) - ay);
        let max_r = (max_dx * max_dx + max_dy * max_dy).sqrt().max(1.0);
        if level == 0 {
            return (ax, ay, max_r, final_corner_radius, if self.opening { 1.0 } else { 0.0 });
        }
        if level == 1 {
            return (ax, ay, max_r, final_corner_radius, p);
        }
        let r = (max_r * (0.08 + 0.92 * p)).max(4.0);
        let cr = final_corner_radius + (r - final_corner_radius) * (1.0 - p).powi(2);
        let alpha = (p * 1.35).clamp(0.0, 1.0);
        (ax, ay, r, cr, alpha)
    }
}

/// FL-Studio-inspired diagonal-up reveal offset & opacity helper with large-list auto-degrade.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DiagonalReveal {
    pub dx: f32,
    pub dy: f32,
    pub opacity: f32,
}

impl DiagonalReveal {
    /// Computes `(dx, dy, opacity)` for an item/text reveal at normalized progress `p` in `0..=1`.
    /// Automatically degrades to pure opacity when `level < 2` or `total_items > 60`.
    pub fn evaluate(progress: f32, item_index: usize, total_items: usize, level: u8) -> Self {
        let p = progress.clamp(0.0, 1.0);
        if level == 0 {
            return Self { dx: 0.0, dy: 0.0, opacity: 1.0 };
        }
        if level == 1 || total_items > 60 {
            return Self { dx: 0.0, dy: 0.0, opacity: p };
        }
        // Subtle per-item stagger capped at 0.28 of normalized progress
        let stagger = ((item_index.min(10) as f32) * 0.028).min(0.28);
        let local_p = ((p - stagger) / (1.0 - stagger).max(0.1)).clamp(0.0, 1.0);
        // Ease-out cubic
        let eased = 1.0 - (1.0 - local_p).powi(3);
        Self {
            dx: 6.0 * (1.0 - eased),
            dy: 8.0 * (1.0 - eased),
            opacity: eased,
        }
    }
}

/// Evaluates CSS `cubic-bezier(0.2, 0.0, 0.0, 1.0)` (Standard Emphasized Decelerate)
/// for normalized time `t` in `0.0..=1.0`.
#[inline]
pub fn cubic_bezier_emphasized(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    // P1 = (0.2, 0.0), P2 = (0.0, 1.0)
    // B_x(u) = 3*(1-u)^2*u*0.2 + 3*(1-u)*u^2*0.0 + u^3 = 0.6*u*(1-u)^2 + u^3
    // B_y(u) = 3*(1-u)^2*u*0.0 + 3*(1-u)*u^2*1.0 + u^3 = 3*u^2*(1-u) + u^3 = 3*u^2 - 2*u^3
    let mut u = x;
    for _ in 0..5 {
        let om = 1.0 - u;
        let bx = 0.6 * u * om * om + u * u * u;
        let dbx = 0.6 * (om * om - 2.0 * u * om) + 3.0 * u * u;
        if dbx.abs() < 1e-6 {
            break;
        }
        u = (u - (bx - x) / dbx).clamp(0.0, 1.0);
    }
    (3.0 * u * u - 2.0 * u * u * u).clamp(0.0, 1.0)
}

/// Standard ease-out cubic (`1 - (1 - t)^3`) for entrances & micro-interactions (120-180ms).
#[inline]
pub fn ease_out_cubic(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    1.0 - (1.0 - x).powi(3)
}

/// Standard ease-in cubic (`t^3`) for exits & dismissals.
#[inline]
pub fn ease_in_cubic(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    x * x * x
}

/// Demand-driven timed scalar transition using `cubic-bezier(0.2, 0.0, 0.0, 1.0)` (enter/panel)
/// or `ease-in` (exit). Snaps instantaneously when `effective_motion_level() == 0`
/// (`SPI_GETCLIENTAREAANIMATION == FALSE` / High Contrast) with zero ghost frames and 0% idle CPU.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimedAnim {
    pub value: f32,
    pub start: f32,
    pub target: f32,
    pub elapsed: f32,
    pub duration: f32,
    pub ease_in: bool,
    pub active: bool,
}

impl TimedAnim {
    pub const fn new(initial: f32) -> Self {
        Self {
            value: initial,
            start: initial,
            target: initial,
            elapsed: 0.0,
            duration: 0.22,
            ease_in: false,
            active: false,
        }
    }

    pub fn snap(&mut self, val: f32) {
        self.value = val;
        self.start = val;
        self.target = val;
        self.elapsed = 0.0;
        self.active = false;
    }

    /// Starts or retargets an animation over `duration_ms`.
    /// Immediately snaps if `effective_motion_level() == 0` or already at target.
    pub fn animate_to(&mut self, target: f32, duration_ms: f32, ease_in: bool) {
        if (self.target - target).abs() < 1e-4 && !self.active && (self.value - target).abs() < 1e-4 {
            return;
        }
        if effective_motion_level() == 0 || duration_ms <= 0.0 {
            self.snap(target);
            return;
        }
        if (self.target - target).abs() < 1e-4 && self.active {
            return;
        }
        self.start = self.value;
        self.target = target;
        self.elapsed = 0.0;
        self.duration = (duration_ms / 1000.0).max(0.016);
        self.ease_in = ease_in;
        self.active = true;
    }

    /// Triggers a one-shot 0.0 -> 1.0 entrance animation over `duration_ms`.
    pub fn restart_entrance(&mut self, duration_ms: f32) {
        if effective_motion_level() == 0 || duration_ms <= 0.0 {
            self.snap(1.0);
            return;
        }
        self.value = 0.0;
        self.start = 0.0;
        self.target = 1.0;
        self.elapsed = 0.0;
        self.duration = (duration_ms / 1000.0).max(0.016);
        self.ease_in = false;
        self.active = true;
    }

    /// Advances by `dt_secs`. Returns `true` only while still animating (false = settled, kill timer).
    pub fn step(&mut self, dt_secs: f32) -> bool {
        if !self.active {
            return false;
        }
        if effective_motion_level() == 0 {
            self.snap(self.target);
            return false;
        }
        self.elapsed += dt_secs.clamp(0.001, 0.05);
        let t = (self.elapsed / self.duration).clamp(0.0, 1.0);
        let eased = if self.ease_in {
            ease_in_cubic(t)
        } else {
            cubic_bezier_emphasized(t)
        };
        self.value = self.start + (self.target - self.start) * eased;
        if t >= 1.0 {
            self.value = self.target;
            self.active = false;
            false
        } else {
            true
        }
    }
}

/// Q16-P2 Shared-Axis navigation & View Cross-Fade-Scale transition (180-240ms).
/// `direction`: `+1` = forward/enter, `-1` = back/up, `0` = in-place view cross-fade + scale (`0.97 -> 1.0`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SharedAxisAnim {
    pub progress: f32,
    pub direction: i8,
    pub elapsed: f32,
    pub duration: f32,
    pub active: bool,
}

impl SharedAxisAnim {
    pub const fn settled() -> Self {
        Self {
            progress: 1.0,
            direction: 0,
            elapsed: 0.0,
            duration: 0.21,
            active: false,
        }
    }

    pub fn trigger(&mut self, direction: i8, duration_ms: f32) {
        if effective_motion_level() == 0 || duration_ms <= 0.0 {
            self.progress = 1.0;
            self.direction = 0;
            self.elapsed = 0.0;
            self.active = false;
            return;
        }
        self.progress = 0.0;
        self.direction = direction.clamp(-1, 1);
        self.elapsed = 0.0;
        self.duration = (duration_ms / 1000.0).max(0.016);
        self.active = true;
    }

    pub fn step(&mut self, dt_secs: f32) -> bool {
        if !self.active {
            return false;
        }
        if effective_motion_level() == 0 {
            self.progress = 1.0;
            self.active = false;
            return false;
        }
        self.elapsed += dt_secs.clamp(0.001, 0.05);
        let t = (self.elapsed / self.duration).clamp(0.0, 1.0);
        self.progress = cubic_bezier_emphasized(t);
        if t >= 1.0 {
            self.progress = 1.0;
            self.active = false;
            false
        } else {
            true
        }
    }

    /// Returns `(translate_x_dip, scale, opacity)` for the current frame.
    /// Guaranteed `(0.0, 1.0, 1.0)` when settled or when OS animations are disabled.
    #[inline]
    pub fn eval(&self) -> (f32, f32, f32) {
        if !self.active || effective_motion_level() == 0 {
            return (0.0, 1.0, 1.0);
        }
        let e = self.progress.clamp(0.0, 1.0);
        let tx = (self.direction as f32) * 22.0 * (1.0 - e);
        let scale = 0.97 + 0.03 * e;
        let alpha = (0.15 + 0.85 * e).clamp(0.0, 1.0);
        (tx, scale, alpha)
    }
}

/// Q16-P3: Critically-damped pendulum tilt physics for drag capsules.
/// Horizontal pointer velocity excites tilt angle (clamped to +-14 deg / +-0.244 rad),
/// smoothly swinging back to 0.0 when stationary (0% idle CPU once settled; always 0.0 at level 0).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PendulumState {
    pub angle_rad: f32,
    pub angular_vel: f32,
}

impl PendulumState {
    pub const MAX_ANGLE_RAD: f32 = 0.2443461; // 14 degrees

    pub const fn rest() -> Self {
        Self {
            angle_rad: 0.0,
            angular_vel: 0.0,
        }
    }

    /// Applies horizontal pointer velocity impulse (`vx_dip_per_sec`, positive = moving right).
    /// Moving right tilts the hanging capsule slightly counter-clockwise (lagging behind cursor).
    pub fn apply_velocity(&mut self, vx_dip_per_sec: f32) {
        if effective_motion_level() == 0 {
            self.angle_rad = 0.0;
            self.angular_vel = 0.0;
            return;
        }
        let target_impulse = (-vx_dip_per_sec * 0.00028).clamp(-Self::MAX_ANGLE_RAD, Self::MAX_ANGLE_RAD);
        self.angular_vel += (target_impulse - self.angle_rad) * 18.0;
    }

    /// Advances pendulum by real `dt_secs`. Returns `true` only while still swinging.
    pub fn step(&mut self, dt_secs: f32) -> bool {
        if effective_motion_level() == 0 {
            self.angle_rad = 0.0;
            self.angular_vel = 0.0;
            return false;
        }
        if self.angle_rad.abs() < 0.0015 && self.angular_vel.abs() < 0.008 {
            self.angle_rad = 0.0;
            self.angular_vel = 0.0;
            return false;
        }
        let mut remaining = dt_secs.clamp(0.001, 0.05);
        // r139: Critically damped (omega_n ~33.9 rad/s, zeta ~1.00) — settles strictly <= 250ms at +-450 / +-1200 / +-2000 DIP/s
        let k = 1150.0f32;
        let c = 68.0f32;
        while remaining > 0.0 {
            let sub = remaining.min(0.004);
            let accel = -k * self.angle_rad - c * self.angular_vel;
            self.angular_vel += accel * sub;
            self.angle_rad = (self.angle_rad + self.angular_vel * sub)
                .clamp(-Self::MAX_ANGLE_RAD, Self::MAX_ANGLE_RAD);
            remaining -= sub;
        }
        if self.angle_rad.abs() < 0.0015 && self.angular_vel.abs() < 0.008 {
            self.angle_rad = 0.0;
            self.angular_vel = 0.0;
            false
        } else {
            true
        }
    }
}

/// Q16-P3: Edge overscroll rubber-band damping (`+-28 DIP` max) with critically-damped return to 0.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OverscrollRubberBand {
    pub offset_dip: f32,
    pub velocity: f32,
}

impl OverscrollRubberBand {
    pub const MAX_OFFSET_DIP: f32 = 28.0;

    pub const fn rest() -> Self {
        Self {
            offset_dip: 0.0,
            velocity: 0.0,
        }
    }

    /// Adds a damped edge impulse (`delta_dip`: positive = pulled past top, negative = past bottom).
    pub fn push_impulse(&mut self, delta_dip: f32) {
        if effective_motion_level() == 0 {
            self.offset_dip = 0.0;
            self.velocity = 0.0;
            return;
        }
        // Progressive resistance near MAX_OFFSET_DIP
        let ratio = (self.offset_dip.abs() / Self::MAX_OFFSET_DIP).clamp(0.0, 1.0);
        let resist = (1.0 - ratio).powi(2);
        self.offset_dip = (self.offset_dip + delta_dip * 0.28 * resist)
            .clamp(-Self::MAX_OFFSET_DIP, Self::MAX_OFFSET_DIP);
        self.velocity = 0.0;
    }

    /// Rebounds smoothly back to `0.0` over ~200ms. Returns `true` only while rebounding.
    pub fn step(&mut self, dt_secs: f32) -> bool {
        if effective_motion_level() == 0 {
            self.offset_dip = 0.0;
            self.velocity = 0.0;
            return false;
        }
        if self.offset_dip.abs() < 0.15 && self.velocity.abs() < 0.5 {
            self.offset_dip = 0.0;
            self.velocity = 0.0;
            return false;
        }
        let mut remaining = dt_secs.clamp(0.001, 0.05);
        let k = 280.0f32;
        let c = 34.0f32; // critically damped (zero bounce overshoot)
        while remaining > 0.0 {
            let sub = remaining.min(0.004);
            let accel = -k * self.offset_dip - c * self.velocity;
            self.velocity += accel * sub;
            self.offset_dip = (self.offset_dip + self.velocity * sub)
                .clamp(-Self::MAX_OFFSET_DIP, Self::MAX_OFFSET_DIP);
            remaining -= sub;
        }
        if self.offset_dip.abs() < 0.15 && self.velocity.abs() < 0.5 {
            self.offset_dip = 0.0;
            self.velocity = 0.0;
            false
        } else {
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring_converges_smoothly_and_settles_to_zero_cpu() {
        let mut s = SpringValue::snappy(0.0);
        assert!(!s.step(1.0 / 180.0));
        s.set_target(1.0);
        let mut steps = 0;
        while s.step(1.0 / 180.0) {
            steps += 1;
            assert!(steps < 360, "spring failed to settle within 2s at 180Hz");
        }
        assert!(s.is_settled());
        assert!((s.value - 1.0).abs() < 1e-4);
        assert!(!s.step(1.0 / 180.0));
    }

    #[test]
    fn spring_is_interruptible_mid_flight() {
        let mut s = SpringValue::glide(0.0);
        s.set_target(100.0);
        for _ in 0..10 {
            s.step(1.0 / 180.0);
        }
        let mid = s.value;
        assert!(mid > 0.0 && mid < 100.0);
        s.set_target(0.0);
        assert!(s.step(1.0 / 180.0));
        let mut guard = 0;
        while s.step(1.0 / 180.0) && guard < 400 {
            guard += 1;
        }
        assert!(s.is_settled());
        assert!(s.value.abs() < 1e-2);
    }

    #[test]
    fn full_motion_converges_at_variable_refresh_rates() {
        for ctor in [SpringValue::entrance as fn(f32) -> SpringValue, SpringValue::flight,
                     SpringValue::hover_wave, SpringValue::scroll] {
            let mut checkpoints = Vec::new();
            for hz in [60, 90, 120, 144, 180, 240] {
                let mut s = ctor(0.0);
                s.set_target(1.0);
                let mut v = 0.0;
                for tick in 1..=hz {
                    s.step_with_level(1.0 / hz as f32, 2);
                    assert!(s.value >= v && s.value <= 1.0);
                    v = s.value;
                    if tick * 6 == hz { checkpoints.push(v); }
                }
                assert!(s.is_settled());
                assert_eq!(s.value, 1.0);
                assert!(!s.step_with_level(1.0 / hz as f32, 2));
            }
            assert!(checkpoints.iter().all(|x| (x - checkpoints[0]).abs() < 0.00001));
        }
    }

    #[test]
    fn motion_levels_control_snap_reduced_and_full_spring_dynamics() {
        // Off (0): snaps immediately to target on 1st call (returning true ONCE to trigger final repaint), then false
        let mut s_off = SpringValue::smooth(0.15);
        s_off.set_target(1.0);
        assert!(s_off.step_with_level(1.0 / 180.0, 0));
        assert_eq!(s_off.value, 1.0);
        assert!(!s_off.step_with_level(1.0 / 180.0, 0));

        // Reduced (1): settles faster than Full (2) with zero overshoot
        let mut s_red = SpringValue::smooth(0.0);
        let mut s_full = SpringValue::smooth(0.0);
        s_red.set_target(1.0);
        s_full.set_target(1.0);
        let mut red_steps = 0;
        let mut max_red = 0.0f32;
        while s_red.step_with_level(1.0 / 180.0, 1) {
            red_steps += 1;
            max_red = max_red.max(s_red.value);
            assert!(red_steps < 360);
        }
        let mut full_steps = 0;
        while s_full.step_with_level(1.0 / 180.0, 2) {
            full_steps += 1;
            assert!(full_steps < 360);
        }
        assert!(max_red <= 1.005, "reduced motion should have zero overshoot: {max_red}");
        assert!(red_steps < full_steps, "reduced ({red_steps}) should settle faster than full ({full_steps})");
    }

    #[test]
    fn motion_budget_and_os_reduce_motion_cap() {
        let off = MotionBudget::for_level(0);
        assert_eq!(off.target_hz, 0);
        assert!(!off.allows_hover_repaint);
        assert!(!off.allows_physics_transform);

        let red = MotionBudget::for_level(1);
        assert_eq!(red.target_hz, 60);
        assert_eq!(red.frame_interval_ms, 16);
        assert!(!red.allows_physics_transform);

        let full = MotionBudget::for_level(2);
        assert_eq!(full.target_hz, 180);
        assert!(full.allows_hover_repaint);
        assert!(full.allows_physics_transform);

        set_global_motion_level(2);
        set_os_reduce_motion(true);
        assert_eq!(effective_motion_level(), 0);
        set_global_motion_level(0);
        assert_eq!(effective_motion_level(), 0);
        set_os_reduce_motion(false);
        set_global_motion_level(2);
        assert_eq!(effective_motion_level(), 2);
    }

    #[test]
    fn popup_origin_and_diagonal_reveal_respect_tiers_and_large_lists() {
        let mut pop = PopupOriginAnim::closed();
        pop.open_from(100.0, 100.0);
        pop.progress.value = 0.5;
        let (_x, _y, w_full, h_full, a_full) = pop.animated_rect(100.0, 100.0, 200.0, 300.0, 2);
        assert!(w_full < 200.0 && h_full < 300.0 && a_full > 0.5);
        let (_xr, _yr, w_red, h_red, a_red) = pop.animated_rect(100.0, 100.0, 200.0, 300.0, 1);
        assert_eq!(w_red, 200.0);
        assert_eq!(h_red, 300.0);
        assert!((a_red - 0.5).abs() < 1e-4);

        // r147 regression: reopening after settled 1.0 (e.g., closed by clicking an item) must replay from 0.0
        pop.progress.snap(1.0);
        pop.active = false;
        pop.open_from(100.0, 100.0);
        assert!(pop.active);
        assert!((pop.start_val - 0.0).abs() < 1e-4);
        assert!((pop.progress.value - 0.0).abs() < 1e-4);

        pop.step(0.06);
        pop.close_to_origin();
        pop.step(0.04);
        let previous = pop.progress.value;
        assert!(previous > 0. && previous < 1.);
        pop.open_from(100., 100.);
        assert_eq!(pop.progress.value, previous);
        pop.step(0.01);
        assert!(pop.progress.value > previous);
        let d_small = DiagonalReveal::evaluate(0.5, 2, 12, 2);
        assert!(d_small.dx > 0.0 && d_small.dy > 0.0);
        let d_large = DiagonalReveal::evaluate(0.5, 2, 120, 2);
        assert_eq!(d_large.dx, 0.0);
        assert_eq!(d_large.dy, 0.0);
        assert!((d_large.opacity - 0.5).abs() < 1e-4);
    }

    #[test]
    fn timed_and_shared_axis_anims_settle_and_instant_snap_when_os_reduced() {
        set_os_reduce_motion(false);
        set_global_motion_level(2);

        assert!((cubic_bezier_emphasized(0.0) - 0.0).abs() < 1e-4);
        assert!((cubic_bezier_emphasized(1.0) - 1.0).abs() < 1e-4);
        assert!(cubic_bezier_emphasized(0.3) > 0.5, "emphasized decelerate should rise quickly");

        let mut panel = TimedAnim::new(0.0);
        panel.animate_to(196.0, 220.0, false);
        assert!(panel.active);
        let mut frames = 0;
        while panel.step(1.0 / 60.0) {
            frames += 1;
            assert!(frames < 30);
        }
        assert!(!panel.active);
        assert!((panel.value - 196.0).abs() < 1e-3);

        let mut axis = SharedAxisAnim::settled();
        axis.trigger(1, 210.0);
        let (tx0, sc0, al0) = axis.eval();
        assert!(tx0 > 15.0 && sc0 < 0.99 && al0 < 0.5);
        while axis.step(1.0 / 60.0) {}
        assert_eq!(axis.eval(), (0.0, 1.0, 1.0));

        // OS SPI_GETCLIENTAREAANIMATION=FALSE / High Contrast => instant snap, zero ghosting
        set_os_reduce_motion(true);
        panel.animate_to(0.0, 220.0, true);
        assert!(!panel.active);
        assert_eq!(panel.value, 0.0);
        axis.trigger(-1, 210.0);
        assert!(!axis.active);
        assert_eq!(axis.eval(), (0.0, 1.0, 1.0));
        set_os_reduce_motion(false);
    }

    #[test]
    fn pendulum_and_overscroll_settle_to_zero_cpu_and_snap_at_level_0() {
        set_os_reduce_motion(false);
        set_global_motion_level(2);

        let mut pend = PendulumState::rest();
        pend.apply_velocity(1200.0);
        assert!(pend.step(1.0 / 60.0));
        assert!(pend.angle_rad.abs() > 0.002 && pend.angle_rad.abs() <= PendulumState::MAX_ANGLE_RAD);
        let mut frames = 0;
        while pend.step(1.0 / 60.0) {
            frames += 1;
            assert!(frames <= 15, "pendulum should settle strictly <= 260ms at 60Hz (got {frames} frames)");
        }
        assert_eq!(pend.angle_rad, 0.0);
        assert!(!pend.step(1.0 / 60.0));

        let mut band = OverscrollRubberBand::rest();
        band.push_impulse(40.0);
        assert!(band.offset_dip > 1.0 && band.offset_dip <= OverscrollRubberBand::MAX_OFFSET_DIP);
        let mut bframes = 0;
        while band.step(1.0 / 60.0) {
            bframes += 1;
            assert!(bframes < 45, "overscroll should rebound within 0.75s");
        }
        assert_eq!(band.offset_dip, 0.0);

        // OS reduce motion => instant zero, never activates
        set_os_reduce_motion(true);
        pend.apply_velocity(1200.0);
        assert_eq!(pend.angle_rad, 0.0);
        assert!(!pend.step(1.0 / 60.0));
        band.push_impulse(60.0);
        assert_eq!(band.offset_dip, 0.0);
        assert!(!band.step(1.0 / 60.0));
        set_os_reduce_motion(false);
    }

    #[test]
    fn bouncy_spring_has_q_overshoot_and_settles() {
        set_os_reduce_motion(false);
        set_global_motion_level(2);

        let mut sp = SpringValue::bouncy(600.0);
        sp.set_target(320.0);
        let mut min_val = 600.0f32;
        let mut frames = 0;
        while sp.step(1.0 / 60.0) {
            min_val = min_val.min(sp.value);
            frames += 1;
            assert!(frames < 120, "bouncy spring must settle quickly");
        }
        assert!(min_val < 320.0, "bouncy spring should overshoot target slightly on shrink-back (min={min_val})");
        assert!((sp.value - 320.0).abs() < 0.01);
    }
}

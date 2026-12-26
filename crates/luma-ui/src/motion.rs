//! Motion-first spring physics, particle bursts, and layered click ripples for LumaShell apps.

use std::collections::HashMap;
use std::hash::Hash;
use std::time::Instant;

pub use shell_core::desktop_grid::FolderPages;
pub use shell_core::anim::{
    MotionBudget, SpringValue, current_motion_budget, effective_motion_level,
    global_motion_level, set_global_motion_level, set_os_reduce_motion,
};

/// Real-time frame delta tracker with safe clamping so wake-from-sleep or
/// window drag pauses never explode spring integrators.
#[derive(Debug, Clone)]
pub struct FramePacer {
    last_tick: Option<Instant>,
}

impl Default for FramePacer {
    fn default() -> Self {
        Self::new()
    }
}

impl FramePacer {
    pub const fn new() -> Self {
        Self { last_tick: None }
    }

    pub fn reset(&mut self) {
        self.last_tick = Some(Instant::now());
    }

    pub fn sleep(&mut self) {
        self.last_tick = None;
    }

    /// Returns elapsed seconds since the previous tick, clamped to `[0.001, 0.033]`.
    pub fn next_dt(&mut self) -> f32 {
        let now = Instant::now();
        let dt = match self.last_tick {
            Some(prev) => now.duration_since(prev).as_secs_f32().clamp(0.001, 0.033),
            None => 1.0 / 120.0,
        };
        self.last_tick = Some(now);
        dt
    }

    pub fn timer_interval_ms() -> u32 {
        let budget = current_motion_budget();
        if budget.frame_interval_ms == 0 {
            16
        } else {
            budget.frame_interval_ms
        }
    }
}

/// Damped spring smooth vertical/horizontal scroller.
#[derive(Debug, Clone, Copy)]
pub struct SpringScroll {
    pub spring: SpringValue,
    pub max_scroll: f32,
}

impl Default for SpringScroll {
    fn default() -> Self {
        Self::new()
    }
}

impl SpringScroll {
    pub const fn new() -> Self {
        Self {
            spring: SpringValue {
                value: 0.0,
                velocity: 0.0,
                target: 0.0,
                stiffness: 784.0,
                damping: 56.0,
            },
            max_scroll: 0.0,
        }
    }

    #[inline]
    pub fn offset(&self) -> f32 {
        self.spring.value
    }

    #[inline]
    pub fn target(&self) -> f32 {
        self.spring.target
    }

    pub fn set_max_scroll(&mut self, max_scroll: f32) {
        self.max_scroll = max_scroll.max(0.0);
        let clamped = self.spring.target.clamp(0.0, self.max_scroll);
        self.spring.target = clamped;
        if self.spring.value > self.max_scroll {
            self.spring.snap(clamped);
        }
    }

    pub fn scroll_by(&mut self, delta_dip: f32) {
        let next = (self.spring.target + delta_dip).clamp(0.0, self.max_scroll);
        if effective_motion_level() == 0 {
            self.spring.snap(next);
        } else {
            self.spring.set_target(next);
        }
    }

    pub fn jump_to(&mut self, y: f32) {
        self.spring.snap(y.clamp(0.0, self.max_scroll));
    }

    pub fn tick(&mut self, dt: f32) -> bool {
        if effective_motion_level() == 0 {
            let t = self.spring.target.clamp(0.0, self.max_scroll);
            let moved = (self.spring.value - t).abs() > 0.01;
            self.spring.snap(t);
            return moved;
        }
        let active = self.spring.step(dt);
        if self.spring.value < 0.0 {
            self.spring.value = 0.0;
            self.spring.velocity = 0.0;
        } else if self.spring.value > self.max_scroll {
            self.spring.value = self.max_scroll;
            self.spring.velocity = 0.0;
        }
        active
    }

    pub fn is_animating(&self) -> bool {
        !self.spring.is_settled()
    }
}

/// Spring-driven sliding pill/bar indicator (for sidebar tabs, segmented controls, list selection).
#[derive(Debug, Clone, Copy)]
pub struct SlideIndicator {
    pub pos: SpringValue,
    pub extent: SpringValue,
}

impl SlideIndicator {
    pub const fn new(initial_pos: f32, initial_extent: f32) -> Self {
        Self {
            pos: SpringValue::bouncy(initial_pos),
            extent: SpringValue::snappy(initial_extent),
        }
    }

    pub fn set_target(&mut self, pos: f32, extent: f32) {
        if effective_motion_level() == 0 {
            self.pos.snap(pos);
            self.extent.snap(extent);
        } else {
            self.pos.set_target(pos);
            self.extent.set_target(extent);
        }
    }

    pub fn snap(&mut self, pos: f32, extent: f32) {
        self.pos.snap(pos);
        self.extent.snap(extent);
    }

    pub fn stretch_bonus(&self) -> f32 {
        if !current_motion_budget().allows_physics_transform {
            return 0.0;
        }
        (self.pos.velocity.abs() * 0.012).min(8.0)
    }

    pub fn tick(&mut self, dt: f32) -> bool {
        let a = self.pos.step(dt);
        let b = self.extent.step(dt);
        a || b
    }

    pub fn is_animating(&self) -> bool {
        !self.pos.is_settled() || !self.extent.is_settled()
    }
}

/// Page/tab entrance transition: cross-fade opacity + gentle vertical slide.
#[derive(Debug, Clone, Copy)]
pub struct PageTransition {
    pub progress: SpringValue,
    pub slide_distance: f32,
    direction: SpringValue,
}

impl Default for PageTransition {
    fn default() -> Self {
        Self::new(14.0)
    }
}

impl PageTransition {
    pub const fn new(slide_distance: f32) -> Self {
        Self {
            progress: SpringValue::entrance(1.0),
            slide_distance,
            direction: SpringValue::hover_wave(1.0),
        }
    }

    pub fn trigger(&mut self, direction: f32) {
        let sign = if direction < 0.0 { -1.0 } else { 1.0 };
        if effective_motion_level() == 0 {
            self.progress.snap(1.0);
            self.direction.snap(sign);
        } else {
            // 方向单独过渡，打断时不闪白、不瞬移到另一侧。
            if self.progress.is_settled() {
                self.progress.snap(0.0);
                self.direction.snap(sign);
            } else {
                self.direction.set_target(sign);
            }
            self.progress.set_target(1.0);
        }
    }

    #[inline]
    pub fn opacity(&self) -> f32 {
        self.progress.value.clamp(0.0, 1.0)
    }

    #[inline]
    pub fn offset_y(&self) -> f32 {
        if !current_motion_budget().allows_physics_transform {
            return 0.0;
        }
        (1.0 - self.progress.value.clamp(0.0, 1.0)) * self.slide_distance.abs() * self.direction.value
    }

    pub fn tick(&mut self, dt: f32) -> bool {
        let active = self.progress.step(dt);
        if self.progress.is_settled() {
            self.direction.snap(self.direction.target);
        } else {
            self.direction.step(dt);
        }
        active
    }

    pub fn is_animating(&self) -> bool {
        !self.progress.is_settled()
    }
}

/// Computes staggered per-card entrance `(alpha, y_offset_dip)` from a `PageTransition` progress.
#[derive(Debug, Clone, Copy)]
pub struct StaggerWave {
    pub base_progress: f32,
    pub stagger_step: f32,
    pub max_offset_dip: f32,
}

impl StaggerWave {
    pub const fn new(base_progress: f32) -> Self {
        Self {
            base_progress,
            stagger_step: 0.045,
            max_offset_dip: 10.0,
        }
    }

    pub fn item_transform(&self, index: usize) -> (f32, f32) {
        let budget = current_motion_budget();
        if !budget.allows_stagger {
            return (self.base_progress.clamp(0.0, 1.0), 0.0);
        }
        let delay = (index.min(6) as f32) * self.stagger_step;
        let span = (1.0 - delay).max(0.25);
        let t = ((self.base_progress - delay) / span).clamp(0.0, 1.0);
        let eased = t * (2.0 - t);
        let offset_y = (1.0 - eased) * self.max_offset_dip;
        (eased, offset_y)
    }
}

/// Animated Fluent/Apple toggle switch scalar (`0.0 = Off`, `1.0 = On`, allowing slight spring overshoot).
#[derive(Debug, Clone, Copy)]
pub struct ToggleSpring {
    pub thumb: SpringValue,
}

impl ToggleSpring {
    pub const fn new(on: bool) -> Self {
        let v = if on { 1.0 } else { 0.0 };
        Self {
            thumb: SpringValue::bouncy(v),
        }
    }

    pub fn set_params(&mut self, stiffness: f32, damping: f32) {
        self.thumb.stiffness = stiffness;
        self.thumb.damping = damping;
    }

    pub fn sync(&mut self, on: bool) {
        let target = if on { 1.0 } else { 0.0 };
        if (self.thumb.target - target).abs() > 0.001 {
            if effective_motion_level() == 0 {
                self.thumb.snap(target);
            } else {
                self.thumb.set_target(target);
            }
        }
    }

    #[inline]
    pub fn value(&self) -> f32 {
        self.thumb.value.clamp(0.0, 1.0)
    }

    /// Raw unclamped spring value so thumb can show subtle Q-elastic overshoot.
    #[inline]
    pub fn raw_value(&self) -> f32 {
        self.thumb.value.clamp(-0.08, 1.08)
    }

    #[inline]
    pub fn stretch(&self) -> f32 {
        if !current_motion_budget().allows_physics_transform {
            return 0.0;
        }
        (self.thumb.velocity.abs() * 0.55).min(4.5)
    }

    pub fn tick(&mut self, dt: f32) -> bool {
        self.thumb.step(dt)
    }
}

/// Per-item smooth hover, press, and toggle spring controller keyed by any `Eq + Hash + Copy` ID.
#[derive(Debug, Clone)]
pub struct HoverDeck<K: Eq + Hash + Copy> {
    hover: HashMap<K, SpringValue>,
    press: HashMap<K, SpringValue>,
    toggles: HashMap<K, ToggleSpring>,
    active_hover: Option<K>,
    active_press: Option<K>,
    toggle_stiffness: f32,
    toggle_damping: f32,
}

impl<K: Eq + Hash + Copy> Default for HoverDeck<K> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: Eq + Hash + Copy> HoverDeck<K> {
    pub fn new() -> Self {
        Self {
            hover: HashMap::new(),
            press: HashMap::new(),
            toggles: HashMap::new(),
            active_hover: None,
            active_press: None,
            toggle_stiffness: 340.0,
            toggle_damping: 20.5,
        }
    }

    pub fn set_spring_params(&mut self, stiffness: f32, damping: f32) {
        self.toggle_stiffness = stiffness;
        self.toggle_damping = damping;
        for tg in self.toggles.values_mut() {
            tg.set_params(stiffness, damping);
        }
    }

    pub fn set_hovered(&mut self, key: Option<K>) -> bool {
        if self.active_hover == key {
            return false;
        }
        let instant = effective_motion_level() == 0;
        if let Some(prev) = self.active_hover {
            if let Some(sp) = self.hover.get_mut(&prev) {
                if instant {
                    sp.snap(0.0);
                } else {
                    sp.set_target(0.0);
                }
            }
        }
        self.active_hover = key;
        if let Some(k) = key {
            let sp = self.hover.entry(k).or_insert_with(|| SpringValue::snappy(0.0));
            if instant {
                sp.snap(1.0);
            } else {
                sp.set_target(1.0);
            }
        }
        true
    }

    pub fn set_pressed(&mut self, key: Option<K>) -> bool {
        if self.active_press == key {
            return false;
        }
        let instant = effective_motion_level() == 0;
        if let Some(prev) = self.active_press {
            if let Some(sp) = self.press.get_mut(&prev) {
                if instant {
                    sp.snap(0.0);
                } else {
                    sp.set_target(0.0);
                }
            }
        }
        self.active_press = key;
        if let Some(k) = key {
            let sp = self.press.entry(k).or_insert_with(|| SpringValue::snappy(0.0));
            if instant {
                sp.snap(1.0);
            } else {
                sp.set_target(1.0);
            }
        }
        true
    }

    pub fn hover_amount(&self, key: K) -> f32 {
        self.hover.get(&key).map(|s| s.value.clamp(0.0, 1.0)).unwrap_or(0.0)
    }

    pub fn press_amount(&self, key: K) -> f32 {
        self.press.get(&key).map(|s| s.value.clamp(0.0, 1.0)).unwrap_or(0.0)
    }

    pub fn toggle_state(&mut self, key: K, on: bool) -> (f32, f32) {
        let s = self.toggle_stiffness;
        let d = self.toggle_damping;
        let entry = self.toggles.entry(key).or_insert_with(|| {
            let mut t = ToggleSpring::new(on);
            t.set_params(s, d);
            t
        });
        entry.sync(on);
        (entry.value(), entry.stretch())
    }

    pub fn toggle_state_raw(&mut self, key: K, on: bool) -> (f32, f32) {
        let s = self.toggle_stiffness;
        let d = self.toggle_damping;
        let entry = self.toggles.entry(key).or_insert_with(|| {
            let mut t = ToggleSpring::new(on);
            t.set_params(s, d);
            t
        });
        entry.sync(on);
        (entry.raw_value(), entry.stretch())
    }

    pub fn tick(&mut self, dt: f32) -> bool {
        let mut active = false;
        for sp in self.hover.values_mut() {
            if sp.step(dt) {
                active = true;
            }
        }
        for sp in self.press.values_mut() {
            if sp.step(dt) {
                active = true;
            }
        }
        for tg in self.toggles.values_mut() {
            if tg.tick(dt) {
                active = true;
            }
        }
        self.hover.retain(|_, s| s.value > 0.002 || s.target > 0.002);
        self.press.retain(|_, s| s.value > 0.002 || s.target > 0.002);
        active
    }

    pub fn is_animating(&self) -> bool {
        self.hover.values().any(|s| !s.is_settled())
            || self.press.values().any(|s| !s.is_settled())
            || self.toggles.values().any(|t| !t.thumb.is_settled())
    }
}

/// 3-tier UI hierarchy layer for click ripple clipping.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RippleLayer {
    /// Bottom window background.
    Base,
    /// Mid-tier container card / frame (clipped to card, renders underneath top-tier controls).
    Mid,
    /// Top-tier interactive control / button (strictly clipped inside the control bounds).
    Top,
    /// Floating overlay layer (Popover, Modal Sheet, Flyout, Menu, Dialog) — renders ABOVE overlays.
    Overlay,
}

/// Container-aware 3-phase liquid click wave:
/// 1. **Expand (`0.00s → 0.52s`)**: Smoothly glides from click origin to the farthest corner,
///    progressively illuminating each rounded border edge as the wavefront reaches it.
/// 2. **Edge Hold (`0.52s → 1.52s`, 1.0s)**: Comes to rest cleanly along the container's
///    rounded perimeter with a calm luminous rim and subtle interior wash.
/// 3. **Fade Out (`1.52s → 2.07s`)**: Gently dissolves away.
/// Hold-to-white area-adaptive liquid water-fill click-feedback styles for `luma-ui-studio`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ClickEffectStyle {
    /// 1: Area-adaptive pure-white water fill (crisp on small buttons, subtle on large cards; holds while pressed).
    #[default]
    AdaptiveWater,
    /// 2: Local water pool — fills small buttons completely, stays a localized ~115px soft pool on large cards.
    LocalPool,
    /// 3: Area-adaptive water fill + subtle luminous white border rim once the wave reaches the edges.
    WaterRim,
    /// 4: Center-weighted feathered ink drop — click origin stays gently brighter than far corners for depth.
    CenterInk,
}

impl ClickEffectStyle {
    pub const ALL: [ClickEffectStyle; 4] = [
        ClickEffectStyle::AdaptiveWater,
        ClickEffectStyle::LocalPool,
        ClickEffectStyle::WaterRim,
        ClickEffectStyle::CenterInk,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            ClickEffectStyle::AdaptiveWater => "1 · 自适应水墨",
            ClickEffectStyle::LocalPool => "2 · 局部水洼",
            ClickEffectStyle::WaterRim => "3 · 润边微光",
            ClickEffectStyle::CenterInk => "4 · 中心聚光",
        }
    }

    /// Time in seconds for the liquid wave to flood from click point to the farthest corner.
    pub const fn expand_sec(self) -> f32 {
        match self {
            ClickEffectStyle::AdaptiveWater => 0.48,
            ClickEffectStyle::LocalPool => 0.44,
            ClickEffectStyle::WaterRim => 0.50,
            ClickEffectStyle::CenterInk => 0.56,
        }
    }

    /// Time in seconds to dissolve smoothly after the mouse button is released.
    pub const fn fade_sec(self) -> f32 {
        match self {
            ClickEffectStyle::AdaptiveWater => 0.52,
            ClickEffectStyle::LocalPool => 0.48,
            ClickEffectStyle::WaterRim => 0.54,
            ClickEffectStyle::CenterInk => 0.58,
        }
    }

    pub const fn total_sec(self) -> f32 {
        self.expand_sec() + self.fade_sec()
    }
}

/// Smooth logarithmic area-adaptive opacity factor in `[0.24, 1.0]`:
/// - Small controls (`<= 3,200 px²`, e.g. 100×32 button): `1.00` (clear, crisp tactile fill)
/// - Medium popovers/tiles (`~25,000 px²`): `~0.56`
/// - Large cards/panels (`>= 160,000 px²`, e.g. 520×310 card): `~0.24` (subtle, never washes the card white)
#[inline]
pub fn area_opacity_factor(clip_w: f32, clip_h: f32) -> f32 {
    let area = (clip_w.max(1.0) * clip_h.max(1.0)).max(3_200.0);
    let span = (160_000.0f32 / 3_200.0).ln();
    let t = ((area / 3_200.0).ln() / span).clamp(0.0, 1.0);
    1.0 - 0.76 * t.powf(0.85)
}

#[derive(Debug, Clone, Copy)]
pub struct ClickRipple {
    pub origin_x: f32,
    pub origin_y: f32,
    pub max_radius: f32,
    pub elapsed_sec: f32,
    /// Expansion progress `0.0..=1.0` from click origin to the farthest corner.
    pub progress: f32,
    /// True while the pointer button is still held down (keeps the control filled white).
    pub held: bool,
    /// Seconds elapsed since pointer release (drives smooth fade-out).
    pub release_elapsed: f32,
    pub active: bool,
    pub layer: RippleLayer,
    pub clip_x: f32,
    pub clip_y: f32,
    pub clip_w: f32,
    pub clip_h: f32,
    pub clip_radius: f32,
    pub style: ClickEffectStyle,
}

impl Default for ClickRipple {
    fn default() -> Self {
        Self {
            origin_x: 0.0,
            origin_y: 0.0,
            max_radius: 120.0,
            elapsed_sec: 0.0,
            progress: 1.0,
            held: false,
            release_elapsed: 0.0,
            active: false,
            layer: RippleLayer::Top,
            clip_x: 0.0,
            clip_y: 0.0,
            clip_w: 0.0,
            clip_h: 0.0,
            clip_radius: 8.0,
            style: ClickEffectStyle::AdaptiveWater,
        }
    }
}

impl ClickRipple {
    pub const EXPAND_SEC: f32 = 0.22;
    pub const HOLD_SEC: f32 = 0.14;
    pub const FADE_SEC: f32 = 0.24;
    pub const TOTAL_SEC: f32 = Self::EXPAND_SEC + Self::HOLD_SEC + Self::FADE_SEC;

    pub fn trigger(&mut self, x: f32, y: f32, max_radius: f32) {
        self.trigger_layered(x, y, max_radius, RippleLayer::Top, x - max_radius, y - max_radius, max_radius * 2.0, max_radius * 2.0, 0.0);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn trigger_layered(
        &mut self,
        x: f32,
        y: f32,
        max_radius: f32,
        layer: RippleLayer,
        clip_x: f32,
        clip_y: f32,
        clip_w: f32,
        clip_h: f32,
        clip_radius: f32,
    ) {
        if !current_motion_budget().allows_reveal_highlight {
            self.active = false;
            return;
        }
        self.begin_wave((x, y), max_radius, layer, (clip_x, clip_y, clip_w, clip_h, clip_radius));
    }

    // 按点击点到最远角的距离计算容器内波前。
    pub(crate) fn begin_wave(
        &mut self,
        (x, y): (f32, f32),
        max_radius: f32,
        layer: RippleLayer,
        (clip_x, clip_y, clip_w, clip_h, clip_radius): (f32, f32, f32, f32, f32),
    ) {
        // Compute exact Euclidean distance from click point to farthest corner of the container
        // so the wave arrives precisely at the container boundary without overshooting or falling short.
        let corner_max = if clip_w > 1.0 && clip_h > 1.0 && layer != RippleLayer::Base {
            let dx0 = x - clip_x;
            let dx1 = (clip_x + clip_w) - x;
            let dy0 = y - clip_y;
            let dy1 = (clip_y + clip_h) - y;
            let d0 = dx0.hypot(dy0);
            let d1 = dx1.hypot(dy0);
            let d2 = dx0.hypot(dy1);
            let d3 = dx1.hypot(dy1);
            d0.max(d1).max(d2).max(d3) + 4.0
        } else {
            max_radius
        };
        self.origin_x = x;
        self.origin_y = y;
        self.max_radius = corner_max.max(24.0);
        self.elapsed_sec = 0.0;
        self.progress = 0.0;
        self.held = true;
        self.release_elapsed = 0.0;
        self.active = true;
        self.layer = layer;
        self.clip_x = clip_x;
        self.clip_y = clip_y;
        self.clip_w = clip_w;
        self.clip_h = clip_h;
        self.clip_radius = clip_radius;
    }

    /// Marks the pointer as released so the filled water wave can dissolve smoothly.
    pub fn release(&mut self) {
        self.held = false;
    }

    /// Smooth fade multiplier: `1.0` while pressed/held, smoothly easing `1.0 → 0.0` after release.
    #[inline]
    pub fn release_fade(&self) -> f32 {
        if !self.active {
            return 0.0;
        }
        if self.held {
            return 1.0;
        }
        let fade_sec = self.style.fade_sec().max(0.08);
        let ft = (self.release_elapsed / fade_sec).clamp(0.0, 1.0);
        let inv = 1.0 - ft;
        inv * inv * (3.0 - 2.0 * inv)
    }

    pub fn tick(&mut self, dt: f32) -> bool {
        if !self.active {
            return false;
        }
        let expand_sec = self.style.expand_sec().max(0.08);
        let fade_sec = self.style.fade_sec().max(0.08);
        self.elapsed_sec = (self.elapsed_sec + dt).min(10.0);
        self.progress = (self.elapsed_sec / expand_sec).clamp(0.0, 1.0);

        if self.held {
            if self.elapsed_sec >= 2.8 {
                self.held = false;
            } else {
                return true;
            }
        }

        if self.progress >= 0.60 {
            self.release_elapsed += dt;
        }
        if self.release_elapsed >= fade_sec {
            self.active = false;
            return false;
        }
        true
    }

    /// Expansion fraction `0.0 → 1.0` during Phase 1 (`0..EXPAND_SEC`), then stays `1.0` at the edge.
    #[inline]
    pub fn expand_t(&self) -> f32 {
        (self.elapsed_sec / Self::EXPAND_SEC).clamp(0.0, 1.0)
    }

    /// Overall envelope: `1.0` during expansion & the 1.0s edge-hold, then smooth fade `1.0 → 0.0`.
    #[inline]
    pub fn envelope(&self) -> f32 {
        if !self.active {
            return 0.0;
        }
        let fade_start = Self::EXPAND_SEC + Self::HOLD_SEC;
        if self.elapsed_sec <= fade_start {
            1.0
        } else {
            let ft = ((self.elapsed_sec - fade_start) / Self::FADE_SEC).clamp(0.0, 1.0);
            // Smooth cubic ease-out dissolution
            let inv = 1.0 - ft;
            inv * inv * (3.0 - 2.0 * inv)
        }
    }

    pub fn radius(&self) -> f32 {
        let et = self.expand_t();
        // Smooth cubic ease-out so the wavefront decelerates gracefully as it reaches the edges
        let ease = 1.0 - (1.0 - et).powi(3);
        (0.08 + 0.92 * ease) * self.max_radius
    }

    pub fn alpha(&self) -> f32 {
        if !self.active {
            return 0.0;
        }
        let attack = (self.elapsed_sec / 0.08).min(1.0);
        attack * self.envelope() * 0.24
    }
}

/// Multi-ripple pool supporting up to 8 concurrent overlapping clicks (rapid clicks never cut off).
#[derive(Debug, Clone, Default)]
pub struct RipplePool {
    pub ripples: Vec<ClickRipple>,
    pub style: ClickEffectStyle,
}

impl RipplePool {
    #[allow(clippy::too_many_arguments)]
    pub fn trigger_layered(
        &mut self,
        x: f32,
        y: f32,
        max_radius: f32,
        layer: RippleLayer,
        clip_x: f32,
        clip_y: f32,
        clip_w: f32,
        clip_h: f32,
        clip_radius: f32,
    ) {
        if !current_motion_budget().allows_reveal_highlight {
            return;
        }
        // Release any previously held ripples immediately so rapid multi-clicks
        // or missed WM_LBUTTONUP events can never leave an older ripple frozen on screen.
        self.release_all();
        let mut r = ClickRipple::default();
        r.style = self.style;
        r.trigger_layered(x, y, max_radius, layer, clip_x, clip_y, clip_w, clip_h, clip_radius);
        if r.active {
            if self.ripples.len() >= 8 {
                self.ripples.remove(0);
            }
            self.ripples.push(r);
        }
    }

    /// Releases all currently held ripples so they smoothly dissolve out.
    pub fn release_all(&mut self) {
        for r in &mut self.ripples {
            r.release();
        }
    }

    pub fn tick(&mut self, dt: f32) -> bool {
        if self.ripples.is_empty() {
            return false;
        }
        let mut moving = false;
        for r in &mut self.ripples {
            if r.tick(dt) {
                moving = true;
            }
        }
        self.ripples.retain(|r| r.active);
        moving
    }

    pub fn is_animating(&self) -> bool {
        self.ripples.iter().any(|r| r.active && (!r.held || r.progress < 1.0))
    }

    /// Shifts all active scrolling-page ripples vertically when a scroll container moves,
    /// preventing residual click fills from floating detached during scrolling.
    pub fn shift_y(&mut self, dy: f32) {
        if dy.abs() < 0.01 {
            return;
        }
        for r in &mut self.ripples {
            if r.layer != RippleLayer::Base && r.layer != RippleLayer::Overlay {
                r.origin_y += dy;
                r.clip_y += dy;
            }
        }
    }
}

/// Single particle emitted when deleting tags/tokens or dismissing chips.
#[derive(Debug, Clone, Copy)]
pub struct Particle {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub size: f32,
    pub life: f32,
    pub r: f32,
    pub g: f32,
    pub b: f32,
}

/// Lightweight deterministic particle burst for tag dissolution effects.
#[derive(Debug, Clone, Default)]
pub struct ParticleBurst {
    pub particles: Vec<Particle>,
}

impl ParticleBurst {
    pub fn emit_rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, g: f32, b: f32) {
        if !current_motion_budget().allows_physics_transform {
            return;
        }
        let count = 16usize;
        for i in 0..count {
            let frac = i as f32 / count as f32;
            let px = x + w * (0.1 + 0.8 * frac);
            let py = y + h * (0.25 + 0.5 * ((i * 7 % 5) as f32 / 4.0));
            let angle = (i as f32 * 2.399_963) - 1.2;
            let speed = 38.0 + (i % 4) as f32 * 22.0;
            self.particles.push(Particle {
                x: px,
                y: py,
                vx: angle.cos() * speed,
                vy: angle.sin() * speed - 26.0,
                size: 2.2 + (i % 3) as f32 * 0.9,
                life: 1.0,
                r,
                g,
                b,
            });
        }
    }

    pub fn tick(&mut self, dt: f32) -> bool {
        if self.particles.is_empty() {
            return false;
        }
        for p in &mut self.particles {
            p.x += p.vx * dt;
            p.y += p.vy * dt;
            p.vx *= 0.94;
            p.vy = p.vy * 0.94 - 18.0 * dt; // gentle upward float
            p.life -= dt * 2.1;
        }
        self.particles.retain(|p| p.life > 0.01);
        !self.particles.is_empty()
    }

    pub fn is_animating(&self) -> bool {
        !self.particles.is_empty()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn area_opacity_factor_scales_down_smoothly_for_large_surfaces() {
        let small = super::area_opacity_factor(96.0, 32.0);
        let medium = super::area_opacity_factor(320.0, 140.0);
        let large = super::area_opacity_factor(560.0, 300.0);
        assert!((small - 1.0).abs() < 1e-4, "small button should get full clarity");
        assert!(medium < small && medium > large, "medium card should sit between small and large");
        assert!(large <= 0.28 && large >= 0.22, "large panel should be gently attenuated: {large}");
    }

    #[test]
    fn hold_to_white_water_fill_stays_active_until_release() {
        let mut pool = RipplePool::default();
        pool.trigger_layered(40.0, 20.0, 80.0, RippleLayer::Overlay, 0.0, 0.0, 120.0, 40.0, 8.0);
        assert_eq!(pool.ripples.len(), 1);
        for _ in 0..90 {
            pool.tick(1.0 / 60.0);
        }
        assert_eq!(pool.ripples.len(), 1, "held water fill must stay filled white while pressed");
        assert!((pool.ripples[0].progress - 1.0).abs() < 1e-4);
        assert!((pool.ripples[0].release_fade() - 1.0).abs() < 1e-4);
        pool.release_all();
        for _ in 0..70 {
            pool.tick(1.0 / 60.0);
        }
        assert!(pool.ripples.is_empty(), "water fill must dissolve cleanly after release");
    }

    use super::*;

    #[test]
    fn spring_scroll_clamps_and_settles() {
        set_global_motion_level(2);
        let mut sc = SpringScroll::new();
        sc.set_max_scroll(400.0);
        sc.scroll_by(180.0);
        assert!((sc.target() - 180.0).abs() < 0.01);
        for _ in 0..180 {
            sc.tick(1.0 / 120.0);
        }
        assert!((sc.offset() - 180.0).abs() < 1.0);
        sc.scroll_by(900.0);
        assert!((sc.target() - 400.0).abs() < 0.01);
    }

    #[test]
    fn slide_indicator_glides_and_stretches() {
        set_global_motion_level(2);
        let mut ind = SlideIndicator::new(0.0, 38.0);
        ind.set_target(120.0, 38.0);
        ind.tick(1.0 / 60.0);
        assert!(ind.stretch_bonus() > 0.0);
        for _ in 0..180 {
            ind.tick(1.0 / 120.0);
        }
        assert!((ind.pos.value - 120.0).abs() < 0.5);
    }

    #[test]
    fn hover_deck_tracks_hover_and_toggle() {
        set_global_motion_level(2);
        let mut deck: HoverDeck<u32> = HoverDeck::new();
        assert!(deck.set_hovered(Some(7)));
        let (v0, _) = deck.toggle_state(7, false);
        assert!((v0 - 0.0).abs() < 0.001);
        let _ = deck.toggle_state(7, true);
        for _ in 0..180 {
            deck.tick(1.0 / 120.0);
        }
        assert!(deck.hover_amount(7) > 0.98);
        let (v1, _) = deck.toggle_state(7, true);
        assert!(v1 > 0.98);
    }

    #[test]
    fn page_transition_and_stagger_wave_progress() {
        set_global_motion_level(2);
        let mut pt = PageTransition::new(14.0);
        pt.trigger(1.0);
        assert!(pt.opacity() < 0.01);
        for _ in 0..20 {
            pt.tick(1.0 / 120.0);
        }
        let wave = StaggerWave::new(pt.opacity());
        let (a0, _) = wave.item_transform(0);
        let (a4, _) = wave.item_transform(4);
        assert!(a0 >= a4);
    }

    #[test]
    fn click_ripple_and_particles_finish() {
        set_global_motion_level(2);
        let mut r = ClickRipple::default();
        r.trigger_layered(50.0, 50.0, 100.0, RippleLayer::Top, 10.0, 10.0, 80.0, 40.0, 8.0);
        assert!(r.active);
        assert_eq!(r.layer, RippleLayer::Top);
        r.release();
        for _ in 0..46 {
            r.tick(0.05);
        }
        assert!(!r.active);

        let mut pb = ParticleBurst::default();
        pb.emit_rect(10.0, 10.0, 60.0, 26.0, 1.0, 0.5, 0.2);
        assert!(pb.is_animating());
        for _ in 0..40 {
            pb.tick(0.05);
        }
        assert!(!pb.is_animating());
    }
}

#[cfg(windows)]
pub fn query_os_reduce_motion() -> bool {
    if std::env::var("LUMA_REDUCE_MOTION").ok().as_deref() == Some("1") {
        return true;
    }
    // 测试环境显式要求完整动效时，不受客机系统动画开关降级。
    if std::env::var("LUMA_VM_MOTION").ok().as_deref() == Some("full") {
        return false;
    }
    use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
    use windows::Win32::UI::WindowsAndMessaging::{
        SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION, SPI_GETHIGHCONTRAST,
        SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    };
    unsafe {
        let mut anim_on: i32 = 1;
        if SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&mut anim_on as *mut i32).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
            && anim_on == 0
        {
            return true;
        }
        let mut hc = HIGHCONTRASTW {
            cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32,
            ..Default::default()
        };
        if SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            hc.cbSize,
            Some((&mut hc as *mut HIGHCONTRASTW).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
            && (hc.dwFlags.0 & HCF_HIGHCONTRASTON.0) != 0
        {
            return true;
        }
    }
    false
}

// 记录菜单最后一帧位置和下一段运动的起点。
#[derive(Debug, Clone, Copy, Default)]
pub struct MenuTransition {
    pub value: f32,
    from: f32,
    opening: bool,
    started: Option<Instant>,
}

impl MenuTransition {
    const OPEN_SECONDS: f32 = 0.160;
    const CLOSE_SECONDS: f32 = 0.120;
    const FIRST_FRAME: f32 = 0.04;

    pub fn set_open(&mut self, open: bool) {
        self.retarget(open, Instant::now(), effective_motion_level());
    }

    fn retarget(&mut self, open: bool, now: Instant, level: u8) {
        let target = if open { 1. } else { 0. };
        if level < 2 || self.value == target {
            self.value = target;
            self.opening = open;
            self.started = None;
            return;
        }
        if self.started.is_some() && self.opening == open {
            return;
        }
        if open && self.started.is_none() && self.value == 0. {
            self.value = Self::FIRST_FRAME;
        }
        self.from = self.value;
        self.opening = open;
        self.started = Some(now);
    }

    pub fn is_animating(&self) -> bool {
        self.started.is_some()
    }

    pub fn tick(&mut self, now: Instant) -> bool {
        self.advance(now, effective_motion_level())
    }

    // 从最后呈现的进度匀速推进，由菜单绘制层统一应用缓动。
    fn advance(&mut self, now: Instant, level: u8) -> bool {
        let Some(started) = self.started else { return false; };
        let elapsed = now.saturating_duration_since(started).as_secs_f32();
        let target = if self.opening { 1. } else { 0. };
        self.value = if level < 2 {
            target
        } else if self.opening {
            (self.from + elapsed / Self::OPEN_SECONDS).min(1.)
        } else {
            (self.from - elapsed / Self::CLOSE_SECONDS).max(0.)
        };
        if self.value == target { self.started = None; }
        true
    }
}

#[cfg(test)]
mod menu_transition_tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn menu_transition_reverses_at_the_presented_frame() {
        let t = Instant::now();
        let mut m = MenuTransition::default();
        m.retarget(true, t, 2);
        assert!(m.value > 0.02);
        assert!(m.advance(t + Duration::from_millis(64), 2));
        let open = m.value;
        m.retarget(false, t + Duration::from_millis(67), 2);
        assert_eq!(m.value, open);
        m.advance(t + Duration::from_millis(91), 2);
        let closing = m.value;
        assert!(closing > 0. && closing < open);
        m.retarget(true, t + Duration::from_millis(93), 2);
        assert_eq!(m.value, closing);
        m.advance(t + Duration::from_millis(109), 2);
        assert!(m.value > closing && m.value < open);
        assert!(m.advance(t + Duration::from_millis(253), 2));
        assert_eq!(m.value, 1.);
        assert!(!m.is_animating());
        assert!(!m.advance(t + Duration::from_millis(270), 2));
    }

    #[test]
    fn menu_transition_repeated_closes_do_not_extend_exit() {
        let t = Instant::now();
        let mut m = MenuTransition::default();
        m.retarget(true, t, 2);
        m.advance(t + Duration::from_millis(160), 2);
        m.retarget(false, t + Duration::from_millis(160), 2);
        m.advance(t + Duration::from_millis(200), 2);
        m.retarget(false, t + Duration::from_millis(260), 2);
        m.advance(t + Duration::from_millis(280), 2);
        assert_eq!(m.value, 0.);
        assert!(!m.is_animating());
    }

    #[test]
    fn menu_transition_rapid_toggles_and_reduced_motion_settle() {
        let mut t = Instant::now();
        let mut m = MenuTransition::default();
        m.retarget(true, t, 2);
        t += Duration::from_millis(100);
        m.advance(t, 2);
        for i in 0..60 {
            let before = m.value;
            let open = i % 2 != 0;
            m.retarget(open, t, 2);
            assert_eq!(before, m.value);
            t += Duration::from_millis(if open { 12 } else { 9 });
            m.advance(t, 2);
            assert_eq!(m.value > before, open);
        }
        m.advance(t, 0);
        assert_eq!(m.value, 1.);
        assert!(!m.is_animating());
        for level in [0, 1] {
            m.retarget(false, t, level);
            assert_eq!(m.value, 0.);
            m.retarget(true, t, level);
            assert_eq!(m.value, 1.);
            assert!(!m.is_animating());
        }
    }
}

/// 首次显示才从起点展开，反向保留当前值和速度。
pub fn reveal_panel(spring: &mut SpringValue, reversing: bool, initial: f32) {
    if effective_motion_level() == 0 {
        spring.snap(1.);
    } else {
        if !reversing { spring.snap(initial); }
        spring.set_target(1.);
    }
}

#[test]
fn rapid_navigation_keeps_progress_and_panel_reverses() {
    let mut page = PageTransition::new(14.);
    page.trigger(1.);
    page.tick(0.03);
    let before = (page.opacity(), page.offset_y());
    page.trigger(-1.);
    assert_eq!(before, (page.opacity(), page.offset_y()));
    assert_eq!(page.direction.target, -1.);
    for _ in 0..6 { page.tick(0.012); }
    assert!(page.offset_y() <= 0.);
    let mid = page.offset_y();
    page.trigger(1.);
    assert_eq!(page.direction.target, 1.);
    assert_eq!(mid, page.offset_y());
    for _ in 0..60 { page.tick(0.016); }
    assert!(!page.is_animating());
    assert_eq!(page.offset_y(), 0.);
    let mut panel = SpringValue::entrance(0.53);
    panel.set_target(0.);
    reveal_panel(&mut panel, true, 0.01);
    if effective_motion_level() != 0 { assert_eq!(panel.value, 0.53); }
    assert_eq!(panel.target, 1.);
}

#[path = "confirm_pill.rs"]
pub mod confirm_pill;
#[path = "device_panel.rs"]
pub mod device_panel;
#[path="hardware.rs"]
mod hardware;
#[path = "takeover_cards.rs"]
pub mod takeover_cards;
#[path = "file_extension_field.rs"]
mod file_extension_field;

use crate::click_feedback::{ClickSurface, strength_scale};
use crate::{
    ButtonTone, HoverDeck, LumaCanvas, LumaIcon, LumaPalette, RectF, Rgba, RippleLayer, RipplePool,
    SlideIndicator, StaggerWave, TextFieldState, TextStyle,
    scrollbar::{ScrollBar, ScrollMetrics},
};
use std::collections::HashMap;

pub use crate::theme::ACCENT_PRESETS;

pub fn adjacent_accent(group: usize, active: Option<usize>, right: bool) -> usize {
    let start = group.saturating_mul(5).min(ACCENT_PRESETS.len() - 1);
    let end = (start + 4).min(ACCENT_PRESETS.len() - 1);
    match active.filter(|i| (start..=end).contains(i)) {
        Some(i) if right => (i + 1).min(end),
        Some(i) => i.saturating_sub(1).max(start),
        None if right => start,
        None => end,
    }
}

fn swatch_rects(bounds: RectF) -> [RectF; 5] {
    let step = (bounds.w + 6.) / 5.;
    std::array::from_fn(|i| {
        RectF::new(
            bounds.x + i as f32 * step,
            bounds.y,
            (step - 6.).max(1.),
            bounds.h,
        )
    })
}

pub fn draw_accent_swatches(
    c: &LumaCanvas,
    p: &LumaPalette,
    bounds: RectF,
    active: usize,
    a: f32,
) -> [RectF; 5] {
    draw_accent_swatches_group(c, p, bounds, active, a, 0)
}

pub fn draw_accent_swatches_group(
    c: &LumaCanvas,
    p: &LumaPalette,
    bounds: RectF,
    active: usize,
    a: f32,
    group: usize,
) -> [RectF; 5] {
    let rects = swatch_rects(bounds);
    let start = group.saturating_mul(5);
    for (i, r) in rects.iter().copied().enumerate() {
        let index = start.saturating_add(i);
        let Some(&(_, color)) = ACCENT_PRESETS.get(index) else { continue; };
        c.fill_rounded(r, 6., color.mul_alpha(a));
        if index == active {
            c.stroke_rounded(r.inset(-2., -2.), 8., 2., p.text_primary.mul_alpha(a));
        }
    }
    rects
}

pub const TOP: f32 = 100.;
pub const FOOT: f32 = 34.;
const SIDEBAR_TOP: f32 = 12.;
const SIDEBAR_ITEM_H: f32 = 38.;
pub const CATEGORY_NAMES: [&str; 12] = [
    "主页",
    "系统",
    "蓝牙和其他设备",
    "网络和 Internet",
    "个性化",
    "应用",
    "账户",
    "时间和语言",
    "游戏",
    "辅助功能",
    "隐私和安全性",
    "Windows 更新",
];
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PanelKind {
    Home,
    Links,
    Bar,
    TrayIcons,
    QuickTiles(usize),
    Details,
    Wireless,
    WirelessWithToggle(usize),
    Devices,
    DevicesHome(usize,usize),
    Integration,
    About,
}
#[derive(Clone, Copy)]
pub struct PanelLayout {
    pub width: f32,
    pub height: f32,
    pub count: usize,
    pub kind: PanelKind,
}
impl PanelLayout {
    pub fn content(self) -> (f32, f32, f32) {
        let width = self.width;
        let side = if width >= 1250. {
            230.
        } else if width >= 970. {
            202.
        } else if width >= 850. {
            190.
        } else if width >= 660. {
            162.
        } else {
            62.
        };
        let pad = if width >= 1250. {
            32.
        } else if width >= 850. {
            22.
        } else {
            18.
        };
        let available = (width - side - pad * 2.).max(1.);
        let w = available.min(1160.);
        (side, side + pad + (available - w) * 0.5, w)
    }
    fn nav_top(self, n: usize) -> f32 {
        (self.height - 10. - n as f32 * 26.).clamp(0., SIDEBAR_TOP)
    }
    fn nav_pitch(self, n: usize) -> f32 {
        ((self.height - self.nav_top(n) - 8.).max(0.) / n.max(1) as f32).min(SIDEBAR_ITEM_H + 4.)
    }
    pub fn nav_h(self, n: usize) -> f32 {
        let pitch = self.nav_pitch(n);
        pitch - (pitch - 23.).clamp(0., 4.)
    }
    pub fn nav_y(self, n: usize, i: usize) -> f32 {
        self.nav_top(n) + i as f32 * self.nav_pitch(n)
    }
    fn viewport(self) -> f32 {
        (self.height - TOP - FOOT).max(1.)
    }
    fn item_shape(self) -> (usize, f32, f32) {
        let w = self.content().2;
        match self.kind {
            PanelKind::Home if w >= 570. => (2, 70., 128.),
            PanelKind::Home => (1, 70., 126.),
            PanelKind::Wireless => (1, 54., 0.),
            PanelKind::WirelessWithToggle(count) => (1, 54., 30. * count.min(self.count) as f32),
            PanelKind::QuickTiles(_) => (if w>=560.{2}else{1},56.,92.),
            PanelKind::TrayIcons => (if w>=476.{2}else{1},56.,32.),
            PanelKind::Bar => (1,56.,32.),
            PanelKind::Links => (1, 56., 0.),
            PanelKind::Details if w < 545. => (1, 124., 0.),
            PanelKind::Details => (1, 56., 0.),
            PanelKind::About => (1, device_panel::section_height(w), 0.),
            PanelKind::DevicesHome(..) => (1,50.,0.),
            PanelKind::Devices => device_panel::grid_shape(w),
            PanelKind::Integration => {
                let cols = takeover_cards::columns(w);
                let rows = self.count.div_ceil(cols).max(1) as f32;
                let pitch = ((self.viewport() - 16.) / rows).floor().clamp(148., 166.);
                (cols, pitch, 0.)
            }
        }
    }
    fn row_bounds(self, index: usize) -> (f32, f32) {
        if let PanelKind::DevicesHome(on,off)=self.kind {let r=self.hardware_rect(index,on,off);return (r.y,r.h);}
        let (cols, pitch, pad) = self.item_shape();
        if self.kind==PanelKind::Bar {
            return (pad+pitch*index as f32+36.*index.min(2) as f32,pitch);
        }
        if let PanelKind::QuickTiles(active)=self.kind {
            if index==0 {return (0.,pitch);}
            let row=if cols==1 || index<=active { index-1 }else{ index-1-active };
            return (pad + row as f32*pitch+if cols==1 && index>active{36.}else{0.},pitch);
        }
        if matches!(self.kind, PanelKind::WirelessWithToggle(count) if index < count) {
            (84. * index as f32, 84.)
        } else {
            (pad + (index / cols) as f32 * pitch, pitch)
        }
    }
    fn row_rect(self, index: usize, offset: f32, shift: f32) -> RectF {
        let (_, x, w) = self.content();
        if let PanelKind::DevicesHome(on,off)=self.kind {
            let mut r=self.hardware_rect(index,on,off);r.x+=x;r.y+=TOP+shift-offset;return r;
        }
        let cols = self.item_shape().0;
        let gap = if cols > 1 { 10. } else { 0. };
        let cell = (w + gap) / cols as f32;
        let (top, pitch) = self.row_bounds(index);
        let inset = match self.kind {
            PanelKind::QuickTiles(_)|PanelKind::TrayIcons|PanelKind::Bar|PanelKind::Links|PanelKind::Details => 0.,
            PanelKind::Wireless => 1.,
            PanelKind::WirelessWithToggle(count) if index >= count => 1.,
            PanelKind::Home => 6.,
            _ => 7.,
        };
        let col=match self.kind {
            PanelKind::QuickTiles(_) if index==0 =>return RectF::new(x,TOP+shift-offset,w,pitch),
            PanelKind::QuickTiles(active) =>usize::from(index>active && cols>1),
            _=>index%cols,
        };
        RectF::new(
            x + col as f32 * cell,
            TOP + top + shift - offset + inset,
            cell - gap,
            pitch - 2. * inset,
        )
    }
    pub fn max_scroll(self) -> f32 {
        if let PanelKind::DevicesHome(on,off)=self.kind {
            return (self.hardware_rect(self.count.saturating_sub(1),on,off).bottom()+16.-self.viewport()).max(0.);
        }
        let (cols, rh, pad) = self.item_shape();
        if let PanelKind::QuickTiles(active)=self.kind {
            let pool=self.count.saturating_sub(1+active);
            let height=if cols>1 {active.max(pool).max(1) as f32*rh}else{(active+pool) as f32*rh+36.};
            return (pad+height+16.-self.viewport()).max(0.);
        }
        let extra=if self.kind==PanelKind::Bar{72.}else{0.};
        (pad + rh * self.count.div_ceil(cols) as f32 + extra + 16. - self.viewport()).max(0.)
    }
    pub fn scroll_target(self, n: usize, old: f32) -> f32 {
        let (y, rh) = self.row_bounds(n);
        y.min(old)
            .max(y + rh - self.viewport())
            .clamp(0., self.max_scroll())
    }
    pub fn visible(self, offset: f32) -> std::ops::Range<usize> {
        let (cols, rh, pad) = self.item_shape();
        if let PanelKind::DevicesHome(on,off)=self.kind {
            let top=(0..self.count).find(|&i|self.hardware_rect(i,on,off).bottom()>=offset).unwrap_or(self.count);
            return top..(top..self.count).find(|&i|self.hardware_rect(i,on,off).y>offset+self.viewport()).unwrap_or(self.count);
        }
        if matches!(self.kind,PanelKind::QuickTiles(_)|PanelKind::Bar){return 0..self.count;}
        if let PanelKind::WirelessWithToggle(count) = self.kind {
            let toggles=count.min(self.count);
            let index=|y:f32| if y<84.*toggles as f32{(y/84.).floor() as usize}else{((y-pad)/rh).floor() as usize};
            return index(offset).saturating_sub(1).min(self.count)..(index(offset+self.viewport())+3).min(self.count);
        }
        let start = (((offset - pad).max(0.) / rh).floor() as usize)
            .saturating_sub(1)
            .min(self.count.div_ceil(cols));
        let end = start + (self.viewport() / rh).ceil() as usize + 3;
        (start * cols).min(self.count)..(end * cols).min(self.count)
    }
    fn track(self) -> RectF {
        RectF::new(self.width - 16., TOP, 16., self.viewport())
    }
    pub fn metrics(self, offset: f32) -> ScrollMetrics {
        let side = self.content().0;
        ScrollMetrics::new(
            RectF::new(side, TOP, self.width - side, self.viewport()),
            self.max_scroll(),
            offset,
        )
    }
    pub fn hit_index(
        self,
        x: f32,
        y: f32,
        hits: impl DoubleEndedIterator<Item = (RectF, bool)> + ExactSizeIterator,
    ) -> Option<usize> {
        hits.enumerate()
            .rev()
            .find(|(_, (r, scrolled))| {
                (!scrolled || (y >= TOP && y < self.height - FOOT)) && r.contains(x, y)
            })
            .map(|(i, _)| i)
    }
    pub fn fraction(slider: RectF, x: f32) -> f32 {
        ((x - slider.x) / slider.w.max(1.)).clamp(0., 1.)
    }

    // 同一位置优先命中具体控件，其次才是整行操作。
    pub fn target_index<A>(self, x: f32, y: f32, hits: &[PanelHit<A>]) -> Option<usize> {
        let side = self.content().0;
        let mut best = None;
        let mut area = f32::INFINITY;
        for (i, hit) in hits.iter().enumerate().rev() {
            if hit.in_scroll_area && (x < side || y < TOP || y >= self.height - FOOT) { continue; }
            if !hit.rect.contains(x, y) { continue; }
            if !hit.in_scroll_area { return Some(i); }
            let rect = hit.control.filter(|s| s.rect.contains(x, y)).map_or(hit.rect, |s| s.rect);
            if rect.w * rect.h < area {
                best = Some(i);
                area = rect.w * rect.h;
            }
        }
        best
    }
}
pub type PanelScroll = ScrollBar;

#[derive(Default)]
struct PanelInkFrame {
    bounds: RectF,
    viewport: RectF,
    cards: Vec<ClickSurface>,
}

#[derive(Default)]
pub struct PanelInk {
    scrolling: RipplePool,
    stationary: RipplePool,
    frame: std::cell::RefCell<PanelInkFrame>,
}

#[derive(Clone, Copy)]
enum CardInk<'a> {
    Panel { ink: &'a PanelInk, scale: f32 },
    Demo {
        pool: &'a RipplePool,
        scale: f32,
        card: &'a std::cell::Cell<Option<ClickSurface>>,
    },
}

impl CardInk<'_> {
    // 在卡面和子控件之间绘制，并记下本帧实际参与绘制的圆角区域。
    fn draw(self, c: &LumaCanvas, p: &LumaPalette, r: RectF, radius: f32, alpha: f32) {
        if alpha <= 0.002 { return; }
        let surface = ClickSurface::new(r, radius);
        let (pool, strength) = match self {
            Self::Panel { ink, scale } => {
                if !ink.record_card(surface) { return; }
                (&ink.scrolling, scale)
            }
            Self::Demo { pool, scale, card } => {
                card.set(Some(surface));
                (pool, scale)
            }
        };
        if pool.ripples.is_empty() { return; }
        let scale = match crate::current_motion_budget().level {
            0 => return,
            1 => strength * 0.65,
            _ => strength,
        };
        c.draw_ripples_for_card(pool, r, p, scale * alpha);
    }
}

impl PanelInk {
    fn begin_frame(&self, layout: PanelLayout) {
        let mut f = self.frame.borrow_mut();
        let side = layout.content().0;
        f.bounds = RectF::new(0., 0., layout.width, layout.height);
        f.viewport = RectF::new(side, TOP, (layout.width - side).max(0.), layout.viewport());
        f.cards.clear();
    }

    fn record_card(&self, surface: ClickSurface) -> bool {
        let mut f = self.frame.borrow_mut();
        if crate::flat_app::clipped(surface.rect, f.viewport).is_none() { return false; }
        f.cards.push(surface);
        true
    }

    fn target<A>(&self, (x, y): (f32, f32), hit: Option<&PanelHit<A>>, radius: f32)
        -> Option<(ClickSurface, RippleLayer, bool)>
    {
        let f = self.frame.borrow();
        let sized = f.bounds.w > 0. && f.bounds.h > 0.;
        if sized && !f.bounds.contains(x, y) { return None; }
        let in_view = !sized || (f.viewport.contains(x, y) && y < f.viewport.bottom());
        let hit = hit.filter(|h| h.rect.contains(x, y) && (!h.in_scroll_area || in_view));
        if let Some(h) = hit {
            if let Some(s) = h.control.filter(|s| s.contains(x, y)) {
                return Some((s, RippleLayer::Top, h.in_scroll_area));
            }
            if !h.in_scroll_area {
                return Some((h.feedback_surface(x, y, radius), RippleLayer::Top, false));
            }
        }
        if in_view && let Some(&card) = f.cards.iter().rev().find(|s| {
            s.rect.contains(x, y) && s.rect.inset(s.radius, s.radius).distance_to_point(x, y) <= s.radius
        }) {
            return Some((card, RippleLayer::Mid, true));
        }
        if let Some(h) = hit {
            return Some((h.feedback_surface(x, y, radius), RippleLayer::Top, true));
        }
        let page = if !sized {
            RectF::new(x - 160., y - 160., 320., 320.)
        } else if x < f.viewport.x {
            RectF::new(0., 0., f.viewport.x, f.bounds.h)
        } else {
            RectF::new(f.viewport.x, 0., f.viewport.w, f.bounds.h)
        };
        Some((ClickSurface::new(page, 0.), RippleLayer::Base, false))
    }

    pub fn press<A>(
        &mut self,
        point: (f32, f32),
        hit: Option<&PanelHit<A>>,
        radius: f32,
        strength: f32,
    ) -> bool {
        if strength_scale(strength) <= 0.002 || crate::effective_motion_level() == 0
            || !point.0.is_finite() || !point.1.is_finite()
        {
            return false;
        }
        let Some((surface, layer, scrolling)) = self.target(point, hit, radius) else { return false; };
        if surface.rect.w <= 1. || surface.rect.h <= 1. { return false; }
        self.release_all();
        let pool = if scrolling { &mut self.scrolling } else { &mut self.stationary };
        pool.hold_ink_layer(point, surface, layer);
        true
    }

    pub fn tick(&mut self, dt: f32) -> bool {
        let mut changed = self.scrolling.tick_ink(dt);
        changed |= self.stationary.tick_ink(dt);
        changed
    }

    pub fn is_animating(&self) -> bool {
        self.scrolling.is_animating() || self.stationary.is_animating()
    }

    pub fn shift_y(&mut self, dy: f32) {
        self.scrolling.shift_ink_y(dy);
    }

    pub fn release_all(&mut self) {
        self.scrolling.release_all();
        self.stationary.release_all();
    }

    pub fn clear(&mut self) {
        self.scrolling.ripples.clear();
        self.stationary.ripples.clear();
    }

    pub fn page_changed(&mut self) {
        self.scrolling.ripples.clear();
        self.frame.get_mut().cards.clear();
        self.stationary.ripples.retain(|r| r.layer == RippleLayer::Top);
    }

    pub fn style(&self) -> crate::ClickEffectStyle {
        self.stationary.style
    }
}

#[derive(Debug, Clone)]
pub struct PanelHit<A> {
    pub id: u32,
    pub rect: RectF,
    pub action: A,
    pub in_scroll_area: bool,
    control: Option<ClickSurface>,
}
impl<A> PanelHit<A> {
    pub fn control_surface(&self) -> Option<ClickSurface> {
        self.control
    }

    pub fn feedback_surface(&self, x: f32, y: f32, radius: f32) -> ClickSurface {
        self.control
            .filter(|s| s.rect.contains(x, y))
            .unwrap_or_else(|| {
                ClickSurface::new(self.rect, if self.in_scroll_area { radius } else { 7. })
            })
    }
    pub fn feedback_layer(&self) -> RippleLayer {
        if self.in_scroll_area {
            RippleLayer::Top
        } else {
            RippleLayer::Overlay
        }
    }
}
pub enum PanelWidget<A> {
    BluetoothMaster{enabled:Option<bool>,toggle:A,add:A,pending:Option<(bool,f32)>},
    BluetoothDevice{connected:Option<bool>,action:A,link:Option<(String,A)>},
    Tray(&'static str,bool,Option<A>,f32),
    Module{glyph:&'static str,added:bool,change:A,resize:Option<A>,progress:f32},
    Dropdown(&'static str,A,f32),
    FileExtension {
        field: TextFieldState,
        focus: A,
        submit: A,
        presets: [(&'static str, A); 5],
    },
    Overview(device_panel::Overview),
    Printer {
        default: bool,
        problem: bool,
        queue: A,
        preferences: A,
        set_default: A,
    },
    Endpoint {
        input: bool,
        main: bool,
        comm: bool,
        default: A,
        communication: A,
    },
    PendingToggle(bool, f32),
    WirelessHeader {
        label: &'static str,
        refresh: A,
        busy: bool,
    },
    Wireless {
        signal: Option<u32>,
        secured: bool,
        connected: bool,
        saved: bool,
        label: &'static str,
        action: Option<A>,
    },
    Group(&'static str),
    Secret {
        masked: String,
        label: &'static str,
        action: A,
    },
    Link(LumaIcon, A),
    App(Option<windows::Win32::Graphics::Direct2D::ID2D1Bitmap>, A),
    Info,
    Warning,
    Toggle(bool, A),
    Button(&'static str, A),
    ColorButton(&'static str, crate::Rgba, A),
    Swatches(usize, [A; 5]),
    SwatchGroup(usize, usize, [A; 5]),
    Choices(usize, Vec<(&'static str, A)>),
    Volume {
        progress: f32,
        label: String,
        dragging: bool,
        slider: A,
        muted: bool,
        mute: A,
        input: bool,
    },
    Range {
        progress: f32,
        label: String,
        dragging: bool,
        wide: bool,
        slider: A,
        steps: [Option<A>; 2],
    },
    Confirm {
        origin: confirm_pill::Origin,
        cancel: A,
        accept: A,
    },
}
pub struct PanelRow<A> {
    pub id: u32,
    pub title: String,
    pub detail: String,
    pub widget: PanelWidget<A>,
    pub selected: bool,
    pub locate: Option<A>,
}
pub struct PanelSummary<A> {
    pub title: String,
    pub detail: String,
    pub devices: String,
    pub volume: Option<(String, f32)>,
    pub open: A,
}
pub struct PanelPage<'a, A> {
    pub layout: PanelLayout,
    pub nav: Vec<(&'a str, LumaIcon, A)>,
    pub active: usize,
    pub search: &'a TextFieldState,
    pub title: &'a str,
    pub parents: Vec<(String, A)>,
    pub back: Option<A>,
    pub focus: A,
    pub clear: A,
    pub refresh: A,
    pub system: Option<(&'static str, A)>,
    pub scroll: A,
    pub summary: Option<PanelSummary<A>>,
    pub empty: &'a str,
    pub status: Option<(&'a str, Rgba)>,
    pub cursor: Option<(f32, f32)>,
    pub offset: f32,
    pub transition: (f32, f32),
}
pub struct PanelPainter<'a, A> {
    pub hover_deck: &'a mut HoverDeck<u32>,
    pub seg_indicators: &'a mut HashMap<u32, SlideIndicator>,
    pub hits: Vec<PanelHit<A>>,
}

fn draw_icon(c: &LumaCanvas, i: LumaIcon, x: f32, y: f32, size: f32, color: Rgba) {
    crate::icons::d2d::draw_icon(&c.target, &c.brush, i, x, y, size, color);
}

pub(crate) struct WirelessRow<'a> {
    pub title: &'a str,
    pub detail: &'a str,
    pub info: crate::control_center::WifiRowInfo,
    pub connected: bool,
    pub selected: bool,
}

impl WirelessRow<'_> {
    fn state(&self) -> &'static str {
        if self.connected {
            "已连接"
        } else if self.info.saved {
            "已保存"
        } else {
            ""
        }
    }
    fn subtitle(&self, badge: bool) -> std::borrow::Cow<'_, str> {
        let state = self.state();
        if state.is_empty() {
            return self.detail.into();
        }
        let detail = self
            .detail
            .strip_prefix(state)
            .unwrap_or(self.detail)
            .trim_start_matches([' ', '·']);
        if badge {
            detail.into()
        } else if detail.is_empty() {
            state.into()
        } else {
            format!("{state} · {detail}").into()
        }
    }
    pub(crate) fn draw(
        &self,
        c: &LumaCanvas,
        p: &LumaPalette,
        r: RectF,
        feedback: (f32, f32, f32),
        expanded: bool,
    ) -> RectF {
        let (hover, down, a) = feedback;
        let g = NetworkLayout::new(r, expanded);
        let tint = if self.connected {
            p.success
        } else if self.info.saved {
            p.accent
        } else {
            p.text_secondary
        };
        let tone = tint.mul_alpha(a);
        let background = if self.selected {
            p.accent_soft.lerp(p.card_hover, 0.25 * hover)
        } else if self.connected {
            connected_surface(p,hover)
        } else {
            p.card_hover.mul_alpha(0.42 * hover)
        };
        c.fill_rounded(r, 7., background.mul_alpha(a*(1.-down*0.15)));
        c.draw_borderless_proximity_glow(r, 7., p, hover, a);
        if self.selected {
            c.fill_rounded(
                RectF::new(r.x, r.y + r.h * 0.25, 3., r.h * 0.5),
                1.5,
                p.accent.mul_alpha(a),
            );
        }
        c.draw_line(
            g.text.x,
            r.bottom(),
            r.right() - 8.,
            r.bottom(),
            1.,
            p.divider.mul_alpha(0.55 * a),
        );
        let bars = NetworkLayout::bars(self.info.signal);
        let x = g.symbol.x + 4.;
        let y = g.symbol.bottom() - 8.;
        for i in 0..4 {
            let h = 5. + 4. * i as f32;
            let color = if i < bars {
                tone
            } else {
                p.text_muted.mul_alpha(0.30 * a)
            };
            c.fill_rounded(RectF::new(x + i as f32 * 5.5, y - h, 3.5, h), 1.4, color);
        }
        if self.info.secured {
            let x = g.symbol.right() - 5.;
            let y = g.symbol.bottom() - 9.;
            crate::icons::d2d::draw_arc(
                c,
                x,
                y - 2.,
                3.,
                std::f32::consts::PI,
                std::f32::consts::TAU,
                1.5,
                tone,
            );
            c.fill_rounded(RectF::new(x - 4.5, y - 2., 9., 7.), 1.8, tone);
        }
        let title = if self.connected {
            tint.lerp(p.text_primary, if p.is_dark { 0. } else { 0.34 })
                .mul_alpha(a)
        } else {
            p.text_primary.mul_alpha(a)
        };
        let badge = r.w >= 460. && !self.state().is_empty();
        let detail = self.subtitle(badge);
        let position = if detail.is_empty() {
            g.text.y + 11.
        } else {
            g.text.y + 1.
        };
        c.draw_text_vcenter(
            self.title,
            RectF::new(g.text.x, position, g.text.w, 21.),
            TextStyle::BodyBold,
            title,
        );
        c.draw_text_vcenter(
            &detail,
            RectF::new(g.text.x, g.text.y + 22., g.text.w, 20.),
            TextStyle::Caption,
            p.text_secondary.mul_alpha(a),
        );
        if badge {
            c.fill_rounded(g.badge, 12., tint.mul_alpha(0.11 * a));
            c.draw_text_centered(self.state(), g.badge, TextStyle::Badge, tone);
        }
        g.action
    }
}

struct NetworkLayout {
    symbol: RectF,
    text: RectF,
    badge: RectF,
    action: RectF,
}

impl NetworkLayout {
    fn new(r: RectF, expanded: bool) -> Self {
        let cy = r.y + r.h * 0.5;
        let symbol = RectF::new(r.x + 14., cy - 18., 36., 36.);
        let width = if expanded { 86. } else { 0. };
        let action = RectF::new(r.right() - width - 12., cy - 16., width, 32.);
        let badge = RectF::new(action.x - 80., cy - 12., 68., 24.);
        let tx = symbol.right() + 12.;
        let end = if r.w >= 460. { badge.x } else { action.x };
        Self {
            symbol,
            action,
            badge,
            text: RectF::new(tx, cy - 22., (end - tx - 10.).max(1.), 44.),
        }
    }
    fn header(r: RectF) -> (RectF, RectF) {
        let button = RectF::new(r.right() - 94., r.y + r.h * 0.5 - 16., 86., 32.);
        let text = RectF::new(r.x + 4., button.y, (button.x - r.x - 18.).max(1.), button.h);
        (text, button)
    }
    fn bars(signal: Option<u32>) -> usize {
        signal
            .map(|n| n.min(100).div_ceil(25) as usize)
            .unwrap_or(0)
    }
    fn secret(r: RectF) -> (RectF, RectF, RectF) {
        let stack = r.w < 545. && r.h >= 100.;
        let y = if stack {
            r.bottom() - 44.
        } else {
            r.y + (r.h - 34.) * 0.5
        };
        let action = RectF::new(r.right() - 100., y, 86., 34.);
        let left = if stack {
            r.x + 14.
        } else {
            r.right() - (r.w * 0.60).clamp(240., 470.).min(r.w - 100.)
        };
        let field = RectF::new(left, y, (action.x - left - 10.).max(1.), 34.);
        let title = if stack {
            RectF::new(r.x + 14., r.y + 8., r.w - 28., 44.)
        } else {
            RectF::new(r.x + 16., y - 5., (field.x - r.x - 26.).max(1.), 44.)
        };
        (title, field, action)
    }
    fn dots(masked: &str, width: f32) -> String {
        let fit = ((width - 32.) / 9.).floor().max(1.) as usize;
        "•".repeat(masked.chars().take(fit).count())
    }
}

const TRAIL_GAP: f32 = 18.;

fn trail_widths(w: f32, title: f32, parents: impl Iterator<Item = f32>) -> Vec<f32> {
    let mut remaining = (w - (title.ceil() + 4.).clamp(80., 240.)).max(0.);
    parents
        .map(|advance| advance.ceil() + 8.)
        .take_while(|width| {
            remaining -= *width + TRAIL_GAP;
            remaining >= 0.
        })
        .collect()
}

fn label_lines(r: RectF, width: f32, stack: bool, single: bool, _down: f32) -> (RectF, RectF) {
    let gap = if r.h < 60. { 4. } else { 8. };
    let block = if single { 20. } else { 39. + gap };
    let y = r.y + if stack { 10. } else { (r.h - block) * 0.5 };
    let title = RectF::new(r.x + 16., y, width, 20.);
    let detail = RectF::new(title.x, title.bottom() + gap, width, 19.);
    (title, detail)
}

struct HeaderLayout {
    back: Option<RectF>,
    search: RectF,
    clear: Option<RectF>,
    system: Option<RectF>,
    refresh: RectF,
}

impl HeaderLayout {
    fn new(x: f32, w: f32, back: bool, filled: bool, system: bool) -> Self {
        let compact = w < 535.;
        let gap = if compact { 6. } else { 10. };
        let slot = |x, w| RectF::new(x, 11., w, 36.);
        let back = back.then(|| slot(x, 36.));
        let start = back.map_or(x, |r| r.right() + gap);
        let refresh_w = 36.;
        let refresh = slot(x + w - refresh_w, refresh_w);
        let system_w = if compact { 84. } else { 108. };
        let system = system.then(|| slot(refresh.x - gap - system_w, system_w));
        let end = system.unwrap_or(refresh).x - gap;
        let clear = filled.then(|| slot(end - 32., 32.));
        let search = slot(start, (clear.map_or(end, |r| r.x - 4.) - start).max(1.));
        Self {
            back,
            search,
            clear,
            system,
            refresh,
        }
    }
}

struct VolumeLayout {
    button: RectF,
    label: RectF,
    slider: RectF,
    stacked: bool,
}
impl VolumeLayout {
    fn new(r: RectF) -> Self {
        let stacked = r.w < 545. && r.h >= 100.;
        let width = if stacked {
            r.w - 28.
        } else {
            ((r.w - 40.) * 0.55).clamp(230., 444.).min(r.w - 106.)
        };
        let x = r.right() - width - 14.;
        let y = if stacked {
            r.bottom() - 44.
        } else {
            r.y + (r.h - 34.) * 0.5
        };
        Self {
            button: RectF::new(x, y, 36., 34.),
            label: RectF::new(x + 36., y, 50., 34.),
            slider: RectF::new(x + 96., y, (width - 104.).max(1.), 34.),
            stacked,
        }
    }
    fn icon(input: bool, muted: bool) -> LumaIcon {
        if input {
            LumaIcon::Mic
        } else if muted {
            LumaIcon::VolumeMuted
        } else {
            LumaIcon::Volume
        }
    }
}

impl<A: Clone> PanelPainter<'_, A> {
    fn hit(&mut self, id: u32, rect: RectF, action: A, in_scroll_area: bool) {
        self.hits.push(PanelHit {
            id,
            rect,
            action,
            in_scroll_area,
            control: None,
        });
    }
    fn control(&mut self, rect: RectF, radius: f32) {
        if let Some(hit) = self.hits.last_mut() {
            hit.control = Some(ClickSurface::new(rect, radius));
        }
    }
    fn dropdown_button(&mut self, paint:(&LumaCanvas,&LumaPalette,f32), r:RectF, id:u32,
        label:&str, action:A, progress:f32) {
        let (c,p,alpha)=paint;
        c.draw_popup_button_progress(r,8.,label,progress,p,
            self.hover_deck.hover_amount(id),self.hover_deck.press_amount(id),alpha);
        self.hit(id,r,action,true);
        self.control(r,8.);
    }
    fn button(
        &mut self,
        paint: (&LumaCanvas, &LumaPalette, f32),
        r: RectF,
        id: u32,
        label: &str,
        tone: ButtonTone,
        action: A,
    ) {
        let (c, p, a) = paint;
        c.draw_button(
            r,
            label,
            tone,
            p,
            self.hover_deck.hover_amount(id),
            self.hover_deck.press_amount(id),
            a,
        );
        self.hit(id, r, action, true);
        self.control(r, 8.);
    }
    pub fn category(
        &mut self,
        paint: (&LumaCanvas, &LumaPalette, f32),
        r: RectF,
        id: u32,
        choice: (&str, LumaIcon, A),
        selected: bool,
    ) {
        let (c, p, alpha) = paint;
        let (label, fallback, action) = choice;
        let compact = r.w < 106.;
        let hover = self.hover_deck.hover_amount(id);
        let down = self.hover_deck.press_amount(id);
        let cy = r.y + r.h * 0.5;
        let cx = r.x + if compact { r.w * 0.5 } else { 21. };
        if !selected || down > 0. {
            c.fill_rounded(
                r,
                7.,
                p.card_hover
                    .mul_alpha(alpha * (0.48 * hover + down * 0.25).min(1.)),
            );
        }
        c.draw_row_reveal(r, 7., p, alpha, true);
        let tone = if selected {
            p.accent
        } else {
            p.text_secondary.lerp(p.text_primary, 0.76 + 0.24 * hover)
        }
        .mul_alpha(alpha * (1. - 0.22 * down));
        let size = (19. + hover - 1.7 * down).min((r.h - 2.).max(1.));
        if !crate::icons::d2d::draw_category_icon(c, label, cx, cy, size, p.is_dark, alpha) {
            draw_icon(c, fallback, cx, cy, size, tone);
        }
        if !compact {
            c.draw_text(
                label,
                RectF::new(r.x + 41., cy - 10., r.w - 44., 21.),
                if selected {
                    TextStyle::BodyBold
                } else {
                    TextStyle::Body
                },
                tone,
            );
        }
        self.hit(id, r, action, false);
    }
    pub fn category_grid(
        &mut self,
        paint: (&LumaCanvas, &LumaPalette, f32),
        area: RectF,
        selected: usize,
        action: impl Fn(usize) -> A,
    ) -> f32 {
        let (c, p, a) = paint;
        let cols = ((area.w / 164.) as usize).clamp(1, 4);
        let col_width = area.w / cols as f32;
        for (n, label) in CATEGORY_NAMES.into_iter().enumerate() {
            let r = RectF::new(
                area.x + (n % cols) as f32 * col_width,
                area.y + (n / cols) as f32 * 40.,
                col_width - 4.,
                36.,
            );
            if selected == n {
                c.fill_rounded(r, 7., p.selection_ink().with_alpha(0.12*a));
                c.fill_rounded(
                    RectF::new(r.x, r.y + 10., 3., 16.),
                    1.5,
                    p.selection_ink().mul_alpha(a),
                );
            }
            self.category(
                paint,
                r,
                8200 + n as u32,
                (label, LumaIcon::Settings, action(n)),
                selected == n,
            );
        }
        40. * CATEGORY_NAMES.len().div_ceil(cols) as f32
    }
    fn sidebar(
        &mut self,
        c: &LumaCanvas,
        p: &LumaPalette,
        side: f32,
        page: &PanelPage<A>,
        tab_indicator: &mut SlideIndicator,
        background: (&RipplePool, f32),
    ) {
        c.fill_rect(RectF::new(0., 0., side, page.layout.height), p.sidebar_bg);
        c.draw_ink_layer(background.0, p, background.1, RippleLayer::Base);
        c.fill_rect(RectF::new(side - 1., 0., 1., page.layout.height), p.divider);
        let compact = side < 120.;
        let top=page.layout.nav_top(page.nav.len());
        tab_indicator.set_target(
            page.layout.nav_y(page.nav.len(), page.active),
            page.layout.nav_h(page.nav.len()),
        );
        if page.search.text.trim().is_empty() {
            let stretch = tab_indicator.stretch_bonus();
            let h = tab_indicator.extent.value + stretch;
            let y = (tab_indicator.pos.value - stretch * 0.5)
                .clamp((top - 4.).max(0.), (page.layout.height - h).max(top));
            c.fill_rounded(RectF::new(10., y, side - 20., h), 7., p.selection_ink().with_alpha(0.12));
            c.fill_rounded(RectF::new(10., y + h * 0.5 - 9., 3., 18.), 1.5, p.selection_ink());
            c.fill_rect(RectF::new(19., y + 0.5, side - 38., 1.), p.specular_top);
        }
        for (tab, (label, icon, action)) in page.nav.iter().enumerate() {
            let id = 100 + tab as u32;
            let r = RectF::new(
                10.,
                page.layout.nav_y(page.nav.len(), tab),
                side - 20.,
                page.layout.nav_h(page.nav.len()),
            );
            let selected = page.active == tab && page.search.text.trim().is_empty();
            self.category((c, p, 1.), r, id, (label, *icon, action.clone()), selected);
        }
        if !compact
            && page.layout.height
                > SIDEBAR_TOP + page.nav.len() as f32 * (SIDEBAR_ITEM_H + 4.) + 54.
        {
            let key = RectF::new(18., page.layout.height - 39., 34., 22.);
            c.fill_rounded(key, 6., p.pill_bg);
            c.stroke_rounded(key, 6., 1., p.card_border);
            c.draw_text_centered("Tab", key, TextStyle::Badge, p.text_secondary);
            c.draw_text_vcenter(
                "切换分类",
                RectF::new(key.right() + 9., key.y, side - 65., key.h),
                TextStyle::Caption,
                p.text_secondary,
            );
        }
    }
    fn header(&mut self, c: &LumaCanvas, p: &LumaPalette, x: f32, w: f32, page: &PanelPage<A>) {
        let searching = !page.search.text.trim().is_empty();
        let l = HeaderLayout::new(
            x,
            w,
            page.back.is_some(),
            !page.search.text.is_empty(),
            page.system.is_some(),
        );
        if let (Some(action), Some(r)) = (&page.back, l.back) {
            let hover = self.hover_deck.hover_amount(5);
            let down = self.hover_deck.press_amount(5);
            c.draw_button_rounded(r, 9., "", ButtonTone::Ghost, p, hover, down, 1.);
            draw_icon(
                c,
                LumaIcon::Back,
                r.x + 18.,
                r.y + 18.,
                19.,
                p.text_primary.lerp(p.accent, hover),
            );
            self.hit(5, r, action.clone(), false);
        }
        if let (Some((label, action)), Some(r)) = (&page.system, l.system) {
            self.button(
                (c, p, 1.),
                r,
                6,
                label,
                ButtonTone::Secondary,
                action.clone(),
            );
            if let Some(hit) = self.hits.last_mut() {
                hit.in_scroll_area = false;
            }
        }
        let r = l.search;
        let placeholder = if r.w < 170. {
            "搜索"
        } else {
            "搜索设置和应用"
        };
        c.draw_text_field_state(r, 10., page.search, placeholder, true, p, 1.);
        self.hit(1, r, page.focus.clone(), false);
        self.control(r, 10.);
        if !page.search.focused && page.search.text.is_empty() && r.w > 264. {
            let shortcut = RectF::new(r.right() - 64., r.y + 7., 54., 22.);
            c.fill_rounded(shortcut, 6., p.card_bg);
            c.stroke_rounded(shortcut, 6., 1., p.card_border);
            c.draw_text_centered("Ctrl F", shortcut, TextStyle::Badge, p.text_secondary);
        }
        if let Some(clear) = l.clear {
            let down = self.hover_deck.press_amount(2);
            c.draw_button_rounded(
                clear,
                8.,
                "",
                ButtonTone::Ghost,
                p,
                self.hover_deck.hover_amount(2),
                down,
                1.,
            );
            c.draw_close_icon(clear.x + 16., clear.y + 18., 4., p.text_secondary);
            self.hit(2, clear, page.clear.clone(), false);
        }
        let refresh = l.refresh;
        let hover = self.hover_deck.hover_amount(3);
        let press = self.hover_deck.press_amount(3);
        c.draw_button_rounded(refresh, 9., "", ButtonTone::Ghost, p, hover, press, 1.);
        draw_icon(c,LumaIcon::Refresh,refresh.x+18.,refresh.y+18.+press,15.+hover,p.text_secondary);
        self.hit(3, refresh, page.refresh.clone(), false);
        self.control(refresh, 9.);
        if searching {
            c.draw_text_vcenter(
                "搜索结果",
                RectF::new(x, 56., 110., 36.),
                TextStyle::Title,
                p.text_primary,
            );
            let count = RectF::new(x + 106., 62., 64., 24.);
            c.fill_rounded(count, 12., p.accent_soft);
            c.draw_text_centered(
                &format!("{} 项", page.layout.count),
                count,
                TextStyle::Badge,
                p.accent,
            );
            if w >= 510. {
                c.draw_text_vcenter(
                    "点击名称查看所在页面",
                    RectF::new(x + 184., 56., w - 184., 36.),
                    TextStyle::Caption,
                    p.text_secondary,
                );
            }
        } else {
            self.trail(c, p, x, w, page);
        }
    }
    fn trail(&mut self, c: &LumaCanvas, p: &LumaPalette, x: f32, w: f32, page: &PanelPage<A>) {
        let title_width = c.measure_text_width(page.title, TextStyle::Title);
        let widths = trail_widths(
            w,
            title_width,
            page.parents
                .iter()
                .map(|(label, _)| c.measure_text_width(label, TextStyle::BodyBold)),
        );
        let mut start = x;
        for (i, (node, width)) in page.parents.iter().zip(widths).rev().enumerate() {
            let id = 20 + i as u32;
            let r = RectF::new(start, 57., width, 34.);
            let hover = self.hover_deck.hover_amount(id);
            c.fill_rounded(r, 7., p.card_hover.mul_alpha(hover * 0.55));
            c.draw_borderless_proximity_glow(r, 7., p, hover, 1.);
            c.draw_text(
                &node.0,
                RectF::new(
                    start + 4.,
                    64.,
                    width - 6.,
                    21.,
                ),
                TextStyle::BodyBold,
                p.text_secondary.lerp(p.accent, hover),
            );
            c.draw_chevron(r.right() + 7., 74., 9., 0., 1.5, p.text_muted);
            self.hit(id, r, node.1.clone(), false);
            start += width + TRAIL_GAP;
        }
        let title = page.title;
        let remaining = x + w - start;
        c.draw_text(
            title,
            RectF::new(start, 58., remaining, 33.),
            if title_width.ceil() + 2. > remaining {
                TextStyle::Heading
            } else {
                TextStyle::Title
            },
            p.text_primary,
        );
    }
    fn home_banner(
        &mut self,
        c: &LumaCanvas,
        p: &LumaPalette,
        r: RectF,
        a: f32,
        summary: &PanelSummary<A>,
    ) {
        let hover = self.hover_deck.hover_amount(9);
        let down = self.hover_deck.press_amount(9);
        let frame = r.inset(down * 1.2, down * 0.8);
        c.fill_rounded(
            frame,
            14.,
            p.card_bg.lerp(p.accent, 0.064 + 0.032 * hover).mul_alpha(a),
        );
        c.stroke_rounded(
            frame,
            14.,
            1.,
            p.card_border.lerp(p.card_border_hover, hover).mul_alpha(a),
        );
        c.fill_rect(
            RectF::new(frame.x + 14., frame.y + 0.8, frame.w - 28., 1.),
            p.specular_top.mul_alpha(a),
        );
        c.draw_proximity_reveal(frame, 14., p, a, false);
        let cx = r.x + 43.;
        let cy = r.y + r.h * 0.5;
        draw_icon(
            c,
            LumaIcon::ThisPc,
            cx,
            cy,
            27. + hover * 1.5,
            p.accent.mul_alpha(a),
        );
        let wide = r.w >= 680.;
        let tx = r.x + 82.;
        let tw = r.right() - tx - if wide { 256. } else { 38. };
        c.draw_text(
            &summary.title,
            RectF::new(tx, cy - 26., tw, 30.),
            if c.measure_text_width(&summary.title, TextStyle::Title)
                .ceil()
                + 2.
                > tw
            {
                TextStyle::Heading
            } else {
                TextStyle::Title
            },
            p.text_primary.mul_alpha(a),
        );
        c.draw_text(
            &summary.detail,
            RectF::new(tx, cy + 9., tw, 22.),
            TextStyle::Body,
            p.text_secondary.mul_alpha(a),
        );
        if wide {
            let dx = r.right() - 229.;
            c.fill_rect(
                RectF::new(dx - 19., cy - 24., 1., 48.),
                p.divider.mul_alpha(a),
            );
            let devices_y = cy - if summary.volume.is_some() { 13. } else { 0. };
            draw_icon(
                c,
                LumaIcon::Monitor,
                dx + 8.,
                devices_y,
                16.,
                p.text_secondary.mul_alpha(a),
            );
            c.draw_text_vcenter(
                &summary.devices,
                RectF::new(dx + 25., devices_y - 11., 160., 22.),
                TextStyle::BodyBold,
                p.text_primary.mul_alpha(a),
            );
            if let Some((text, value)) = &summary.volume {
                let v = value.clamp(0., 1.);
                draw_icon(
                    c,
                    if v == 0. {
                        LumaIcon::VolumeMuted
                    } else {
                        LumaIcon::Volume
                    },
                    dx + 8.,
                    cy + 13.,
                    16.,
                    p.text_secondary.mul_alpha(a),
                );
                c.draw_text_vcenter(
                    text,
                    RectF::new(dx + 25., cy + 2., 74., 22.),
                    TextStyle::Caption,
                    p.text_secondary.mul_alpha(a),
                );
                c.draw_progress(RectF::new(dx + 102., cy + 10.5, 80., 5.), v, p, a);
            }
        }
        c.draw_chevron(
            r.right() - 23. + hover * 3.,
            cy,
            10.,
            0.,
            1.6,
            p.text_secondary.lerp(p.accent, hover).mul_alpha(a),
        );
        self.hit(9, r, summary.open.clone(), true);
        self.control(r, 14.);
        c.draw_text(
            "常用设置",
            RectF::new(r.x, r.bottom() + 15., 164., 26.),
            TextStyle::Heading,
            p.text_primary.mul_alpha(a),
        );
    }
    pub fn row(
        &mut self,
        c: &LumaCanvas,
        p: &LumaPalette,
        row: PanelRow<A>,
        r: RectF,
        home: bool,
        a: f32,
    ) {
        self.row_with_layout(c, p, row, r, home, a, false, false, None);
    }

    pub fn demo_group(c:&LumaCanvas,p:&LumaPalette,rect:RectF,dividers:&[f32],alpha:f32) {
        c.fill_rounded(rect,10.,p.card_bg.mul_alpha(alpha));
        for &offset in dividers {
            c.fill_rect(RectF::new(rect.x+14.,rect.y+offset,rect.w-28.,1.),p.text_primary.with_alpha(0.06*alpha));
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn row_demo(
        &mut self,
        c: &LumaCanvas,
        p: &LumaPalette,
        row: PanelRow<A>,
        r: RectF,
        home: bool,
        a: f32,
        ripples: &RipplePool,
        scale: f32,
    ) -> Option<ClickSurface> {
        let card = std::cell::Cell::new(None);
        let feedback = CardInk::Demo { pool: ripples, scale, card: &card };
        self.row_with_layout(c, p, row, r, home, a, false, true, Some(feedback));
        card.get()
    }

    #[allow(clippy::too_many_arguments)]
    fn row_with_layout(
        &mut self,
        c: &LumaCanvas,
        p: &LumaPalette,
        row: PanelRow<A>,
        r: RectF,
        home: bool,
        a: f32,
        grid: bool,
        grouped: bool,
        feedback: Option<CardInk<'_>>,
    ) {
        use PanelWidget as Widget;
        if let Widget::FileExtension {field, focus, submit, presets} = &row.widget {
            self.extension_field(c, p, r, row.id, field, focus, submit, presets, row.selected, a, feedback);
            return;
        }
        if self.hardware_row(c,p,r,&row,a,feedback){return;}
        if self.draw_device_row(c, p, r, &row, a, grid, feedback) {
            return;
        }
        let id = row.id;
        let hover = self.hover_deck.hover_amount(id);
        let compact = r.w < 545. && r.h >= 96.;
        if let Widget::WirelessHeader {
            label,
            refresh,
            busy,
        } = &row.widget
        {
            let (text, button) = NetworkLayout::header(r);
            c.draw_text_vcenter(
                label,
                text,
                TextStyle::BodyBold,
                p.text_secondary.mul_alpha(a),
            );
            let press = if *busy {
                0.
            } else {
                self.hover_deck.press_amount(id)
            };
            let alpha = if *busy { a * 0.72 } else { a };
            c.draw_button_rounded(
                button,
                8.,
                "",
                ButtonTone::Tinted,
                p,
                if *busy { 0. } else { hover },
                press,
                alpha,
            );
            let color = p.accent.mul_alpha(alpha);
            let left = button.x + if *busy { 16. } else { 22. };
            draw_icon(
                c,
                LumaIcon::Refresh,
                left,
                button.y + 16.,
                15.,
                color,
            );
            c.draw_text_vcenter(
                if *busy { "刷新中" } else { "刷新" },
                RectF::new(left + 13., button.y, 45., 32.),
                TextStyle::BodyBold,
                color,
            );
            if !*busy {
                if row.selected {
                    c.stroke_rounded(button.inset(-2., -2.), 10., 1.5, color);
                }
                self.hit(id, button, refresh.clone(), true);
                self.control(button, 8.);
            }
            return;
        }
        if let Widget::Group(title) = &row.widget {
            let cy = r.y + r.h * 0.57;
            let width = (c.measure_text_width(title, TextStyle::BodyBold).ceil() + 6.).min(r.w);
            c.draw_text_vcenter(
                title,
                RectF::new(r.x + 4., cy - 13., width, 26.),
                TextStyle::BodyBold,
                p.text_secondary.mul_alpha(a),
            );
            let start = r.x + width + 14.;
            if start < r.right() {
                c.draw_line(start, cy, r.right(), cy, 1., p.divider.mul_alpha(a));
            }
            return;
        }
        if let Widget::Wireless {
            signal,
            secured,
            connected,
            saved,
            label,
            action,
        } = &row.widget
        {
            let expanded = !label.is_empty();
            let down = self.hover_deck.press_amount(id);
            let button_rect = WirelessRow {
                title: &row.title,
                detail: &row.detail,
                connected: *connected,
                selected: row.selected,
                info: crate::control_center::WifiRowInfo {
                    signal: *signal,
                    secured: *secured,
                    saved: *saved,
                },
            }
            .draw(c, p, r, (hover, down, a), expanded);
            if let Some(action) = action {
                self.hit(id, r, action.clone(), true);
                self.control(r, 7.);
                if expanded {
                    let button = if *connected {
                        ButtonTone::Secondary
                    } else {
                        ButtonTone::Tinted
                    };
                    c.draw_button_rounded(button_rect, 8., label, button, p, hover, down, a);
                    self.control(button_rect, 8.);
                }
            } else if expanded {
                c.draw_text_centered(
                    label,
                    button_rect,
                    TextStyle::Caption,
                    p.text_muted.mul_alpha(a),
                );
            }
            return;
        }
        if let Widget::Secret {
            masked,
            label,
            action,
        } = &row.widget
        {
            let (text, field, button) = NetworkLayout::secret(r);
            let title_y = text.y + if row.detail.is_empty() { 11. } else { 0. };
            c.draw_text_vcenter(
                &row.title,
                RectF::new(text.x, title_y, text.w, 22.),
                TextStyle::BodyBold,
                p.text_primary.mul_alpha(a),
            );
            c.draw_text_vcenter(
                &row.detail,
                RectF::new(text.x, text.y + 23., text.w, 20.),
                TextStyle::Caption,
                p.text_secondary.mul_alpha(a),
            );
            c.draw_text_field(
                field,
                8.,
                &NetworkLayout::dots(masked, field.w),
                "输入网络密码",
                true,
                p,
                a,
            );
            self.button(
                (c, p, a),
                button,
                id,
                label,
                ButtonTone::Primary,
                action.clone(),
            );
            return;
        }
        let confirm = matches!(row.widget, Widget::Confirm { .. });
        let hot_label = if row.locate.is_some() {
            self.hover_deck.hover_amount(id + 7)
        } else {
            0.
        };
        let hover = hover.max(hot_label);
        // 子控件的按压不改变卡面和文字的位置。
        let press = if matches!(row.widget, Widget::Link(..) | Widget::App(..)) {
            self.hover_deck.press_amount(id)
        } else { 0. };
        let radius = 8.;
        if grouped || home || matches!(row.widget,Widget::Link(..)|Widget::App(..)){
            c.fill_rounded(r,radius,p.card_hover.mul_alpha((0.72*hover+0.23*press)*a));
            c.draw_row_reveal(r,radius,p,a,false);
        }else{
            c.draw_card_rounded(r, radius, p, hover, press, a);
        }
        if row.selected && !confirm {
            let color = p.accent;
            c.fill_rounded(r.inset(1., 1.), radius - 1., color.mul_alpha(0.045 * a));
            c.stroke_rounded(r.inset(0.5, 0.5), radius, 1.5, color.mul_alpha(a));
        }
        if let Some(ink) = feedback {
            ink.draw(c, p, r, radius, a);
        }
        let app = matches!(&row.widget, Widget::App(..));
        let link = match &row.widget {
            Widget::Link(i, action) => Some((i, action, None)),
            Widget::App(bitmap, action) => Some((&LumaIcon::ViewGrid, action, bitmap.as_ref())),
            _ => None,
        };
        if let Some((i, action, bitmap)) = link {
            let color = p.text_secondary;
            let cx = r.x + if home { 24. } else { 30. };
            let cy = r.y+r.h*0.5;
            if let Some(icon) = bitmap {
                c.draw_bitmap(icon, RectF::new(cx - 16., cy - 16., 32., 32.), a);
            } else if app {
                let initial = row
                    .title
                    .chars()
                    .find(|v| v.is_alphanumeric())
                    .unwrap_or('·');
                let color = match (initial as u32) % 4 {
                    0 => p.success,
                    1 => p.warning,
                    2 => p.accent,
                    _ => p.text_secondary,
                };
                c.fill_rounded(
                    RectF::new(cx - 17., cy - 17., 34., 34.),
                    9.,
                    p.card_hover.mul_alpha(a),
                );
                c.draw_text_centered(
                    &initial.to_uppercase().to_string(),
                    RectF::new(cx - 16., cy - 16., 32., 32.),
                    TextStyle::Heading,
                    color.mul_alpha(a),
                );
            } else {
                let half = if home { 14. } else { 17. };
                let size = half + 2. + hover * 1.3;
                if r.h==50. && matches!(row.title.as_str(),"鼠标"|"键盘"|"摄像头"|"显示器") {
                    hardware::device_symbol(c,&row.title,cx,cy,color.mul_alpha(a));
                } else if !crate::icons::d2d::draw_category_icon(c, &row.title, cx, cy, size, p.is_dark, a)
                {
                    draw_icon(c, *i, cx, cy, size, color.mul_alpha(a));
                }
            }
            let tx = cx + if home { 26. } else { 30. };
            let tw = (r.right() - tx - 36.).max(1.);
            let center = row.detail.trim().is_empty();
            let separation = 2.;
            c.draw_text_vcenter(
                &c.fit_label(&row.title,tw,TextStyle::BodyBold),
                RectF::new(
                    tx,
                    cy - if center { 12. } else { 20. + separation },
                    tw,
                    24.,
                ),
                TextStyle::BodyBold,
                p.text_primary.mul_alpha(a),
            );
            let detail = RectF::new(tx,cy+1.,tw,20.);
            c.draw_text_vcenter(
                &c.fit_label(&row.detail,tw,TextStyle::Caption),
                detail,
                TextStyle::Caption,
                p.text_secondary.mul_alpha(a),
            );
            if app {
                draw_icon(
                    c,
                    LumaIcon::MoreDots,
                    r.right() - 25.,
                    cy,
                    20.,
                    p.text_secondary.lerp(p.accent, hover).mul_alpha(a),
                );
            } else {
                c.draw_chevron(
                    r.right() - 24. + hover * 3.,
                    cy,
                    10.,
                    0.,
                    1.5,
                    p.text_secondary.lerp(p.accent, hover).mul_alpha(a),
                );
            }
            self.hit(id, r, action.clone(), true);
            self.control(r, radius);
            return;
        }
        if let Widget::Tray(glyph,..)|Widget::Module{glyph,..}=&row.widget {
            let cy=r.y+r.h*0.5;
            let cx=r.x+25.;
            let ink=p.text_secondary.mul_alpha(a);
            match *glyph {
                "ime"=>c.draw_text_centered("中",RectF::new(cx-10.,cy-10.,20.,20.),TextStyle::BodyBold,ink),
                "pen"=>draw_icon(c,LumaIcon::Rename,cx,cy,18.,ink),
                "brightness"=>crate::icons::d2d::draw_sun_icon(c,cx,cy,18.,0.8,ink,ink),
                "touch_kb"=>{
                    c.stroke_rounded(RectF::new(cx-8.,cy-5.5,16.,11.),2.,1.3,ink);
                    for i in -2..=2{c.fill_rounded(RectF::new(cx+2.5*i as f32-0.7,cy-2.7,1.4,1.4),0.35,ink);}
                    c.draw_line(cx-4.,cy+2.,cx+4.,cy+2.,1.5,ink);
                }
                id=>crate::icons::d2d::draw_shell_tile_icon(c,id,cx,cy,19.,ink),
            }
            let edge=match &row.widget {
                Widget::Tray(_,on,act,phase)=>{
                    let (progress,stretch)=self.hover_deck.toggle_state(id,*on);
                    let pill=RectF::new(r.right()-58.,cy-12.,44.,24.);
                    if let Some(act)=act{
                        c.draw_toggle(pill,p,progress,stretch,hover,a);
                        self.hit(id,r,act.clone(),true);
                        self.control(pill,12.);
                    }else{c.draw_pending_toggle(pill,p,progress,stretch,*phase,a);}
                    pill.x
                }
                Widget::Module{added,change,resize,progress,..}=>{
                    let button=RectF::new(r.right()-57.,cy-16.,48.,32.);
                    self.button((c,p,a),button,id+6,if *added{"移除"}else{"添加"},ButtonTone::Ghost,change.clone());
                    if *added && let Some(action)=resize {
                        let slot=RectF::new(button.x-70.,cy-16.,66.,32.);
                        self.dropdown_button((c,p,a),slot,id,&row.detail,action.clone(),*progress);
                        slot.x
                    }else{button.x}
                }
                _=>unreachable!(),
            };
            let label=RectF::new(cx+19.,cy-12.,(edge-cx-27.).max(1.),24.);
            c.draw_text_vcenter(&c.fit_label(&row.title,label.w,TextStyle::BodyBold),label,TextStyle::BodyBold,p.text_primary.mul_alpha(a));
            return;
        }
        let action_w = match &row.widget {
            Widget::BluetoothMaster{..}|Widget::BluetoothDevice{..}|Widget::Tray(..)|Widget::Module{..}=>unreachable!(),
            Widget::Dropdown(label,..) => (c.measure_text_width(label,TextStyle::BodyBold)+54.).clamp(108.,(r.w*0.49).max(108.)),
            Widget::Choices(_,values)=>values.iter().map(|(label,_)| c.measure_text_width(label,TextStyle::Body).ceil()+24.).fold(54.,f32::max)*values.len() as f32+6.,
            Widget::Confirm { .. } => 152.,
            Widget::Info
            | Widget::Warning
            | Widget::Link(..)
            | Widget::App(..)
            | Widget::Overview(_)
            | Widget::Endpoint { .. }
            | Widget::Printer { .. }
            | Widget::WirelessHeader { .. }
            | Widget::Group(_)
            | Widget::Wireless { .. }
            | Widget::FileExtension { .. }
            | Widget::Secret { .. } => 0.,
            Widget::Toggle(..) | Widget::PendingToggle(..) => 50.,
            Widget::Button(..) => 90.,
            Widget::ColorButton(..) => 120.,
            Widget::Range { .. } => ((r.w - 40.) * 0.49).clamp(262., 374.),
            Widget::Volume { .. } => r.right() - VolumeLayout::new(r).button.x - 14.,
            Widget::Swatches(..) | Widget::SwatchGroup(..) => 254.,
        };
        let stack = if matches!(row.widget, Widget::Volume { .. }) {
            VolumeLayout::new(r).stacked
        } else {
            compact && action_w > 120. && !confirm
        };
        let text_w = (r.w - 44. - if stack { 0. } else if self.seg_indicators.contains_key(&confirm_pill::key(id)) {152.} else { action_w }).max(1.);
        let (title_rect, detail_rect) = label_lines(r, text_w, stack, row.detail.is_empty(), press);
        c.draw_text_vcenter(
            &c.fit_label(&row.title,title_rect.w,TextStyle::BodyBold),
            title_rect,
            TextStyle::BodyBold,
            p.text_primary.lerp(p.accent, hot_label).mul_alpha(a),
        );
        let detail = row.detail;
        let warning = matches!(row.widget, Widget::Warning);
        c.draw_text_vcenter(
            &c.fit_label(&detail,detail_rect.w,TextStyle::Caption),
            detail_rect,
            TextStyle::Caption,
            if warning { p.warning } else { p.text_secondary }.mul_alpha(a),
        );
        let slot = if stack {
            RectF::new(r.x + 14., r.bottom() - 44., r.w - 28., 34.)
        } else {
            RectF::new(
                r.right() - action_w - 14.,
                r.y + r.h / 2. - 17.,
                action_w,
                34.,
            )
        };
        if self.split_confirm((c,p,a),id,&row.widget,
            RectF::new(slot.right()-47., slot.y+5.,44.,24.),
            RectF::new(slot.right()-90., slot.y,90.,34.)) {
            return;
        }
        let searching = row.locate.is_some();
        if let Some(action) = row.locate {
            let bottom = if detail.is_empty() {
                title_rect.bottom()
            } else {
                detail_rect.bottom()
            };
            self.hit(
                id + 7,
                RectF::new(r.x, title_rect.y, text_w + 16., bottom - title_rect.y),
                action,
                true,
            );
        }
        match row.widget {
            Widget::Module{..}|Widget::Tray(..)=>unreachable!(),
            Widget::Dropdown(label,action,progress)=>{
                self.dropdown_button((c,p,a),slot,id,label,action,progress);
            }
            Widget::Confirm { .. }
            | Widget::Overview(_)
            | Widget::Endpoint { .. }
            | Widget::Printer { .. }
            | Widget::WirelessHeader { .. }
            | Widget::Group(_)
            | Widget::Wireless { .. }
            | Widget::FileExtension { .. }
            | Widget::Secret { .. }
            | Widget::Info
            | Widget::Warning
            | Widget::Link(..)
            | Widget::App(..) => {}
            Widget::BluetoothMaster{..}|Widget::BluetoothDevice{..}=>unreachable!(),
            Widget::PendingToggle(on, phase) => {
                let (progress, stretch) = self.hover_deck.toggle_state(id, on);
                let pill = RectF::new(slot.x + 3., slot.y + 5., 44., 24.);
                c.draw_pending_toggle(pill, p, progress, stretch, phase, a);
            }
            Widget::Toggle(on, act) => {
                let (progress, stretch) = self.hover_deck.toggle_state(id, on);
                let pill = RectF::new(slot.x + 3., slot.y + 5., 44., 24.);
                c.draw_toggle(pill, p, progress, stretch, hover, a);
                self.hit(id, if searching { slot } else { r }, act, true);
                self.control(pill, 12.);
            }
            Widget::Button(label, act) => {
                self.button((c, p, a), slot, id, label, ButtonTone::Secondary, act)
            }
            Widget::ColorButton(label,color,act) => {
                let chip=RectF::new(slot.x,slot.y+(slot.h-22.)*0.5,22.,22.);
                c.fill_rounded(chip,7.,color.mul_alpha(a));
                c.stroke_rounded(chip,7.,1.,p.card_border.mul_alpha(a));
                self.button((c,p,a),RectF::new(slot.x+30.,slot.y,slot.w-30.,slot.h),id,label,ButtonTone::Secondary,act);
            }
            swatches @ (Widget::Swatches(..) | Widget::SwatchGroup(..)) => {
                let (group, active, actions) = match swatches {
                    Widget::Swatches(active, actions) => (0, active, actions),
                    Widget::SwatchGroup(group, active, actions) => (group, active, actions),
                    _ => unreachable!(),
                };
                let rects = draw_accent_swatches_group(c, p, slot.inset(3., 4.), active, a, group);
                for (i, (r, action)) in rects.into_iter().zip(actions).enumerate() {
                    if group.saturating_mul(5).saturating_add(i) >= ACCENT_PRESETS.len() { break; }
                    let key = id + i as u32;
                    let hover = self.hover_deck.hover_amount(key);
                    let press = self.hover_deck.press_amount(key);
                    if hover > 0.001 || press > 0.001 {
                        c.stroke_rounded(r.inset(1.5, 1.5), 5., 1.5,
                            p.text_primary.mul_alpha(a * (hover * 0.48 + press * 0.4)));
                    }
                    self.hit(key, r, action, true);
                    self.control(r, 6.);
                }
            }
            Widget::Choices(current, values) => {
                let ind = self
                    .seg_indicators
                    .entry(id)
                    .or_insert_with(|| SlideIndicator::new(current as f32, 1.));
                ind.set_target(current as f32, 1.);
                let labels: Vec<_> = values.iter().map(|(l, _)| *l).collect();
                let boxes = c.draw_segmented_control(slot, 9., &labels, current, ind, p, a);
                for (i, (rect, (_, act))) in boxes.into_iter().zip(values).enumerate() {
                    self.hit(id + i as u32, rect, act, true);
                    self.control(rect, 7.);
                }
            }
            Widget::Volume {
                progress,
                label,
                dragging,
                slider,
                muted,
                mute,
                input,
            } => {
                let v = VolumeLayout::new(r);
                let button = v.button;
                let over = self.hover_deck.hover_amount(id + 1);
                let down = self.hover_deck.press_amount(id + 1);
                let cx = button.x + button.w * 0.5;
                let cy = button.y + button.h * 0.5;
                let ink = if muted {
                    p.warning
                } else {
                    p.text_primary.lerp(p.accent, over)
                };
                let bg = if muted { p.warning } else { p.accent };
                let alpha = if muted { 0.13 } else { 0. };
                c.fill_rounded(
                    button,
                    7.,
                    bg.mul_alpha(a * (alpha + over * 0.12 + down * 0.09)),
                );
                let size = 22. + over - 2. * down;
                draw_icon(
                    c,
                    VolumeLayout::icon(input, muted),
                    cx,
                    cy,
                    size,
                    ink.mul_alpha(a),
                );
                if input && muted {
                    let d = size * 0.35;
                    c.draw_line(cx - d, cy + d, cx + d, cy - d, 1.9, ink.mul_alpha(a));
                }
                c.draw_text_centered(
                    &label,
                    v.label,
                    TextStyle::Body,
                    p.text_primary.mul_alpha(a),
                );
                c.draw_slider(v.slider, progress, p, hover, dragging, a);
                self.hit(id, v.slider, slider, true);
                self.control(v.slider, v.slider.h * 0.5);
                self.hit(id + 1, button, mute, true);
                self.control(button, 7.);
            }
            Widget::Range {
                progress,
                label,
                wide,
                dragging,
                slider: action,
                steps,
            } => {
                let sw = if wide { 154. } else { 126. };
                let slider = RectF::new(slot.x + 8., slot.y, (slot.w - sw - 25.).max(1.), slot.h);
                c.draw_slider(slider, progress.clamp(0., 1.), p, hover, dragging, a);
                self.hit(id, slider, action, true);
                self.control(slider, slider.h * 0.5);
                let (minus, plus) = c.draw_stepper(
                    RectF::new(slot.right() - sw, slot.y, sw, slot.h),
                    9.,
                    &label,
                    p,
                    self.hover_deck.hover_amount(id + 1),
                    self.hover_deck.hover_amount(id + 2),
                    a,
                );
                for (n, (r, step)) in [minus, plus].into_iter().zip(steps).enumerate() {
                    if let Some(action) = step {
                        self.hit(id + 1 + n as u32, r, action, true);
                        self.control(r, 8.);
                    }
                }
            }
        }
    }
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        c: &LumaCanvas,
        p: &LumaPalette,
        page: PanelPage<A>,
        rows: Vec<PanelRow<A>>,
        tab_indicator: &mut SlideIndicator,
        scrollbar: &PanelScroll,
        ink: &PanelInk,
        ripple_strength: f32,
    ) {
        let layout = page.layout;
        let (side, x, w) = layout.content();
        let vh = layout.viewport();
        let (_, _, pad) = layout.item_shape();
        let offset = page.offset;
        let bottom = layout.height - FOOT;
        ink.begin_frame(layout);
        let scale = strength_scale(ripple_strength);
        let feedback = CardInk::Panel { ink, scale };
        c.push_clip(RectF::new(0., 0., layout.width, layout.height));
        self.sidebar(c, p, side, &page, tab_indicator, (&ink.stationary, scale));
        self.header(c, p, x, w, &page);
        c.push_clip(RectF::new(side, TOP, layout.width - side, vh));
        let wave = StaggerWave::new(page.transition.0);
        if let Some(summary) = &page.summary {
            self.home_banner(
                c,
                p,
                RectF::new(x, TOP + 4. - offset + page.transition.1, w, pad - 50.),
                page.transition.0,
                summary,
            );
        }
        let grouped=matches!(layout.kind,PanelKind::DevicesHome(..)|PanelKind::Links|PanelKind::Details|PanelKind::Bar|PanelKind::TrayIcons|PanelKind::QuickTiles(_));
        let (columns,pitch,padding)=layout.item_shape();
        let origin=TOP-offset+page.transition.1+wave.item_transform(0).1;
        let group=|left:f32,top:f32,width:f32,count:usize,label:&str|{
            let alpha=page.transition.0.clamp(0.,1.);
            if !label.is_empty(){
                c.draw_text_vcenter(label,RectF::new(left+6.,top-32.,width-12.,28.),TextStyle::BodyBold,p.text_secondary.mul_alpha(alpha));
            }
            if count==0{return}
            let rect=RectF::new(left,top,width,count as f32*pitch);
            c.fill_rounded(rect,10.,p.card_bg.mul_alpha(alpha));
            let start=(((TOP-top)/pitch).floor().max(1.)) as usize;
            let end=(((bottom-top)/pitch).ceil().max(0.) as usize).min(count);
            for i in start..end{
                c.fill_rect(RectF::new(left+14.,top+i as f32*pitch,width-28.,1.),p.text_primary.with_alpha(0.06*alpha));
            }
        };
        if let PanelKind::DevicesHome(on,off)=layout.kind{
            for (i,count,label) in [(1,0,"已连接设备"),(1+on,off,"已配对设备"),(1+on+off,layout.count.saturating_sub(1+on+off),"其他硬件")] {
                if (label=="已连接设备" && on>0)||count>0 {group(x,origin+layout.row_bounds(i).0,w,count,label);}
            }
        }else if let PanelKind::QuickTiles(active)=layout.kind{
            let width=if columns>1{(w-10.)*0.5}else{w};
            group(x,origin,w,1,"");
            group(x,origin+padding,width,active,"已显示");
            let (px,py)=if columns>1{(x+width+10.,origin+padding)}else{(x,origin+padding+pitch*active as f32+36.)};
            group(px,py,width,layout.count.saturating_sub(active+1),"未添加");
        }else if layout.kind==PanelKind::Bar {
            for (i,label) in ["控制中心布局","托盘图标","状态栏与 Dock"].iter().enumerate() {
                let count=if i==2{layout.count.saturating_sub(2)}else{1};
                group(x,origin+layout.row_bounds(i).0,w,count,label);
            }
        }else if grouped {
            let label=if layout.kind==PanelKind::TrayIcons{"托盘图标"}else{""};
            if columns==2{
                group(x,origin+padding,(w-10.)*0.5,layout.count.div_ceil(2),label);
                group(x+(w+10.)*0.5,origin+padding,(w-10.)*0.5,layout.count/2,"");
            }else{group(x,origin+padding,w,layout.count,label);}
        }
        // 离开可视区的临时确认动画不带到下一页或下一次展开。
        self.seg_indicators.retain(|&id,_|id & 0x8000_0000 == 0 || rows.iter().any(|row|
            confirm_pill::key(row.id)==id && matches!(&row.widget,PanelWidget::Confirm{..}
                |PanelWidget::Toggle(..)|PanelWidget::Button(..)|PanelWidget::PendingToggle(..))));
        let mut hovered = None;
        for (idx, (n, row)) in layout.visible(offset).zip(rows).enumerate() {
            let (a, dy) = wave.item_transform(if grouped {0}else{idx});
            let rect = layout.row_rect(n, offset, page.transition.1 + dy);
            if let Some((mx, my)) = page.cursor
                && my >= TOP
                && my < bottom
                && rect.contains(mx, my)
            {
                if let PanelWidget::Volume { muted, .. } = &row.widget
                    && VolumeLayout::new(rect).button.contains(mx, my)
                {
                    hovered = Some(if *muted { "取消静音" } else { "静音" }.to_owned());
                } else if row.title.chars().count() > 15 {
                    hovered = Some(row.title.clone());
                } else if row.detail.chars().count() > 23 {
                    hovered = Some(row.detail.clone());
                }
            }
            if layout.kind == PanelKind::Integration {
                self.takeover_card(c, p, row, rect, a, feedback);
                continue;
            }
            self.row_with_layout(
                c,
                p,
                row,
                rect,
                layout.kind == PanelKind::Home,
                a,
                layout.kind == PanelKind::Devices,
                grouped,
                Some(feedback),
            );
        }
        if layout.count == 0 {
            c.draw_text_centered(
                page.empty,
                RectF::new(x, TOP + vh * 0.3, w, 40.),
                TextStyle::Body,
                p.text_secondary,
            );
        }
        if layout.max_scroll() > 0. {
            scrollbar.draw(c, layout.metrics(offset), p.text_primary);
            self.hit(4, layout.track(), page.scroll, false);
            self.control(layout.track(), 6.);
        }
        c.draw_ink_layer(&ink.scrolling, p, scale, RippleLayer::Top);
        c.pop_clip();
        c.draw_ink_layer(&ink.stationary, p, scale, RippleLayer::Top);
        c.fill_rect(RectF::new(side,bottom,layout.width-side,FOOT),p.card_bg.with_alpha(1.));
        c.fill_rect(RectF::new(side, bottom, layout.width-side, 1.), p.divider);
        let hover_nav = page
            .cursor
            .and_then(|(mx, my)| {
                self.hits.iter().find(|h| {
                    (100..100 + page.nav.len() as u32).contains(&h.id) && h.rect.contains(mx, my)
                })
            })
            .map(|h| page.nav[h.id as usize - 100].0);
        let (hint, tone) = if let Some(status) = page.status {
            status
        } else if let Some(tab) = hover_nav.filter(|_|!matches!(layout.kind,PanelKind::DevicesHome(..))) {
            (tab, p.accent)
        } else if let Some(label) = hovered.as_ref().filter(|_|!matches!(layout.kind,PanelKind::DevicesHome(..))) {
            (label.as_str(), p.text_secondary)
        } else if w < 530. {
            ("Ctrl + F 搜索    ·    Tab 切换分类", p.text_secondary)
        } else {
            (
                "↑ ↓  选择      ← →  调整      Enter  确认      Esc  返回      F5  刷新",
                p.text_secondary,
            )
        };
        c.draw_text(
            hint,
            RectF::new(x, bottom + 10., w, 22.),
            TextStyle::Caption,
            tone,
        );
        c.pop_clip();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ink_blank_is_stationary_and_a_control_has_only_one_soft_wave() {
        let mut ink = PanelInk::default();
        let hit = PanelHit {
            id: 15, rect: RectF::new(40., 100., 210., 50.), in_scroll_area: true,
            action: (), control: Some(ClickSurface::new(RectF::new(190., 110., 44., 24.), 12.)),
        };
        let point = (212., 122.);
        assert!(!ink.press(point, Some(&hit), 10., 0.));
        assert!(!ink.press::<()>(point, None, 10., f32::NAN));
        assert!(!ink.is_animating());
        if !ink.press::<()>((280., 193.), None, 10., 0.24) {
            assert!(!ink.is_animating());
            return;
        }
        assert!(ink.scrolling.ripples.is_empty());
        assert_eq!(ink.stationary.ripples.len(), 1);
        assert_eq!(ink.stationary.ripples[0].layer, RippleLayer::Base);
        assert!(ink.press(point, Some(&hit), 10., 0.24));
        assert_eq!(ink.stationary.ripples.len(), 1);
        assert_eq!(ink.scrolling.ripples.len(), 1);
        assert_eq!(ink.scrolling.ripples[0].layer, RippleLayer::Top);
        ink.shift_y(-24.);
        assert_eq!(ink.stationary.ripples[0].origin_y, 193.);
        assert_eq!(ink.scrolling.ripples[0].origin_y, 98.);
        ink.page_changed();
        assert!(ink.scrolling.ripples.is_empty());
        assert!(ink.stationary.ripples.is_empty());
        ink.release_all();
        for _ in 0..100 { ink.tick(0.016); }
        assert!(!ink.is_animating());
    }

    #[test]
    fn panel_ink_targets_control_card_or_page_and_clips_to_viewport() {
        let mut ink = PanelInk::default();
        let layout = layout(960., PanelKind::Details, 20);
        ink.begin_frame(layout);
        let card = ClickSurface::new(RectF::new(220., 82., 600., 70.), 9.);
        assert!(ink.record_card(card));
        assert!(!ink.record_card(ClickSurface::new(RectF::new(220., 0., 600., 70.), 9.)));
        let button = ClickSurface::new(RectF::new(753., 108., 44., 24.), 12.);
        let row = PanelHit { id: 22, rect: card.rect, control: Some(button), action: (), in_scroll_area: true };
        let (surface, layer, moves) = ink.target((765., 118.), Some(&row), 10.).unwrap();
        assert_eq!((surface.rect, layer, moves), (button.rect, RippleLayer::Top, true));
        for hit in [None, Some(&row)] {
            let (surface, layer, moves) = ink.target((250., 115.), hit, 10.).unwrap();
            assert_eq!((surface.rect, layer, moves), (card.rect, RippleLayer::Mid, true));
        }
        for point in [(300., 92.), (260., 191.), (20., 202.)] {
            let (surface, layer, moves) = ink.target(point, Some(&row), 10.).unwrap();
            assert_eq!((layer, moves), (RippleLayer::Base, false));
            assert!(surface.rect.contains(point.0, point.1));
        }
        ink.page_changed();
        assert_eq!(ink.target::<()>((250., 115.), None, 10.).unwrap().1, RippleLayer::Base);
        assert!(ink.target::<()>((250., -1.), None, 10.).is_none());
    }
    #[test]
    fn settings_hit_prefers_inner_control_and_rejects_clipped_content() {
        let layout = layout(960., PanelKind::Details, 4);
        let row = RectF::new(200., 75., 550., 120.);
        let small = RectF::new(430., 135., 38., 25.);
        let hit = |r| PanelHit { id: 23, rect: r, action: (), in_scroll_area: true,
            control: Some(ClickSurface::new(r, 8.)) };
        let hits = [hit(small), hit(row)];
        assert_eq!(layout.target_index(440., 145., &hits), Some(0));
        assert_eq!(layout.target_index(400., 145., &hits), Some(1));
        assert_eq!(layout.target_index(220., 77., &hits), None);
        assert_eq!(layout.target_index(188., 133., &[hit(RectF::new(178., 120., 60., 40.))]), None);
    }

    #[test]
    fn toggle_and_label_use_distinct_clips() {
        let hit = PanelHit {
            id: 23,
            rect: RectF::new(10., 120., 500., 66.),
            action: (),
            in_scroll_area: true,
            control: Some(ClickSurface::new(RectF::new(450., 140., 44., 24.), 12.)),
        };
        let pill = hit.feedback_surface(462., 152., 10.);
        let label = hit.feedback_surface(180., 152., 10.);
        assert_eq!((pill.rect.w, pill.radius), (44., 12.));
        assert_eq!((label.rect.w, label.radius), (500., 10.));
    }
    #[test]
    fn scroll_moves_only_content_feedback() {
        let mut pool = RipplePool::default();
        let mut hit = PanelHit {
            id: 6,
            rect: RectF::new(10., 17., 110., 37.),
            action: (),
            in_scroll_area: false,
            control: None,
        };
        assert_eq!(hit.feedback_layer(), RippleLayer::Overlay);
        hit.feedback_surface(24., 30., 10.).press(
            &mut pool,
            (24., 30.),
            hit.feedback_layer(),
            0.24,
        );
        hit.in_scroll_area = true;
        hit.rect.y = 117.;
        assert_eq!(hit.feedback_layer(), RippleLayer::Top);
        hit.feedback_surface(24., 130., 10.).press(
            &mut pool,
            (24., 130.),
            hit.feedback_layer(),
            0.24,
        );
        pool.shift_y(-48.);
        if crate::current_motion_budget().allows_reveal_highlight {
            assert_eq!(pool.ripples.len(), 2);
            assert_eq!(
                (pool.ripples[0].clip_y, pool.ripples[0].origin_y),
                (17., 30.)
            );
            assert_eq!(
                (pool.ripples[1].clip_y, pool.ripples[1].origin_y),
                (69., 82.)
            );
        }
    }
    fn layout(width: f32, kind: PanelKind, count: usize) -> PanelLayout {
        PanelLayout {
            width,
            height: 625.,
            count,
            kind,
        }
    }
    #[test]
    fn accent_presets_match_studio_order_and_do_not_overlap() {
        assert_eq!(
            std::array::from_fn::<_, 5, _>(|i| ACCENT_PRESETS[i].0),
            ["冰蓝", "极光紫", "翠绿", "琥珀", "珊瑚红"]
        );
        for (group, colors) in ACCENT_PRESETS.chunks(5).enumerate() {
            let first = group * 5;
            let last = first + colors.len() - 1;
            assert_eq!(adjacent_accent(group, None, true), first);
            assert_eq!(adjacent_accent(group, None, false), last);
            assert_eq!(adjacent_accent(group, Some(last), true), last);
            assert_eq!(adjacent_accent(group, Some(first), false), first);
        }
        let rects = swatch_rects(RectF::new(5., 15., 248., 26.));
        for pair in rects.windows(2) {
            assert!(pair[0].right() < pair[1].x);
        }
        assert!((rects[4].right() - 253.).abs() < 0.01);
    }
    #[test]
    fn desktop_settings_geometry_keeps_focus_and_controls_visible() {
        for width in [440., 550., 660., 850., 996., 1600.] {
            let home = PanelLayout {
                width,
                height: 705. - 38.,
                kind: PanelKind::Home,
                count: 19,
            };
            let (_, x, w) = home.content();
            for back in [false, true] {
                for clear in [false, true] {
                    for system in [false, true] {
                        let h = HeaderLayout::new(x, w, back, clear, system);
                        let mut end = x;
                        for r in [h.back, Some(h.search), h.clear, h.system, Some(h.refresh)]
                            .into_iter()
                            .flatten()
                        {
                            assert!(r.x >= end && r.w >= 32. && r.bottom() < TOP);
                            end = r.right();
                        }
                        assert!(h.search.w >= 125. && end <= x + w);
                    }
                }
            }
            if width == 996. {
                assert_eq!(home.item_shape().0, 2);
                assert!(home.row_rect(14, home.scroll_target(14,0.), 0.).bottom() <= home.height - FOOT);
                assert!(home.row_rect(0, 0., 0.).right() < home.row_rect(1, 0., 0.).x);
            }
            let mut offset = 0.;
            for i in (0..home.count).chain((0..home.count).rev()) {
                offset = home.scroll_target(i, offset);
                let r = home.row_rect(i, offset, 0.);
                assert!(r.y >= TOP && r.bottom() <= home.height - FOOT);
                assert!(r.x >= x && r.right() <= x + w + 0.001);
            }
        }
    }

    #[test]
    fn wireless_toggle_has_room_without_loosening_network_rows() {
        for width in [440., 660., 996., 1600.] {
            let pair = layout(width, PanelKind::WirelessWithToggle(2), 120);
            let radio = pair.row_rect(0,0.,0.);
            let hotspot = pair.row_rect(1,0.,0.);
            assert_eq!(hotspot.y-radio.bottom(),14.);
            assert_eq!(hotspot.h,radio.h);
            assert!(pair.row_rect(2,0.,0.).y-hotspot.bottom()>=8.);
            let l = layout(width, PanelKind::WirelessWithToggle(1), 120);
            let first = l.row_rect(0, 0., 0.);
            let second = l.row_rect(1, 0., 0.);
            assert_eq!(first.h, 70.);
            assert!(first.bottom() + 8. <= second.y);
            assert_eq!(second.h, 52.);
            assert_eq!(l.row_rect(2, 0., 0.).y - second.y, 54.);
            let (label, refresh) = NetworkLayout::header(second);
            assert!(label.right() + 10. <= refresh.x && refresh.right() < second.right());
            assert!(refresh.y >= second.y && refresh.bottom() <= second.bottom());
            let mut offset = 0.;
            for n in (0..l.count).chain((0..l.count).rev()) {
                offset = l.scroll_target(n, offset);
                let r = l.row_rect(n, offset, 0.);
                assert!(r.y >= TOP && r.bottom() <= l.height - FOOT);
                assert!(l.visible(offset).contains(&n));
            }
            assert_eq!(offset, 0.);
            assert_eq!(l.visible(l.max_scroll()).end, l.count);
        }
    }

    #[test]
    fn trail_uses_measured_advance_and_keeps_nearest_parent() {
        let measured = [88.25, 52.1, 74.];
        assert_eq!(
            trail_widths(720., 110., measured.into_iter()),
            vec![97., 61., 82.]
        );
        assert_eq!(trail_widths(230., 110., measured.into_iter()), vec![97.]);
        assert!(trail_widths(228., 110., measured.into_iter()).is_empty());
    }

    #[test]
    fn quick_tiles_split_without_cross_column_drift() {
        for count in [0,1,8,22] {
            let l=layout(1180.,PanelKind::QuickTiles(count),23);
            let auto=l.row_rect(0,0.,0.);
            assert_eq!(auto.w,l.content().2);
            if count>0 && count<22{
                let left=l.row_rect(1,0.,0.);
                let right=l.row_rect(1+count,0.,0.);
                assert_eq!(left.y,right.y);
                assert!(left.right()<right.x && left.y>=auto.bottom()+32.);
            }
            for i in 0..l.count {
                let shown=l.row_rect(i,l.scroll_target(i,0.),0.);
                assert!(shown.y>=TOP && shown.bottom()<=l.height-FOOT);
            }
        }
        let narrow=layout(440.,PanelKind::QuickTiles(3),23);
        assert!(narrow.row_rect(4,0.,0.).y>=narrow.row_rect(3,0.,0.).bottom()+32.);
        let tray=layout(1000.,PanelKind::TrayIcons,8);
        assert_eq!(tray.row_rect(0,0.,0.).bottom(),tray.row_rect(2,0.,0.).y);
    }
    #[test]
    fn status_sections_keep_actions_and_scroll_end_above_footer() {
        let layout=layout(1050.,PanelKind::Bar,14);
        for i in 1..=2 {
            assert!(layout.row_rect(i,0.,0.).y-layout.row_rect(i-1,0.,0.).bottom()>=32.);
        }
        let last=layout.row_rect(13,layout.max_scroll(),0.);
        assert_eq!(last.bottom(),layout.height-FOOT-16.);
    }
    #[test]
    fn detail_card_spacing_clears_stacked_controls() {
        for width in [440., 660., 996., 1600.] {
            let l = layout(width, PanelKind::Details, 4);
            let r = l.row_rect(0, 0., 0.);
            assert_eq!(l.row_rect(1, 0., 0.).y - r.bottom(), 0.);
            let stack = r.w < 545.;
            let (title, detail) = label_lines(r, r.w - 32., stack, false, 1.);
            assert!(title.y >= r.y && detail.bottom() <= r.bottom());
            assert!(detail.y - title.bottom() >= 4.);
            if stack {
                assert!(detail.bottom() < VolumeLayout::new(r).button.y);
            }
        }
    }

    #[test]
    fn wireless_list_spacing_hit_clipping_and_masked_field() {
        for width in [440., 660., 996., 1500.] {
            let l = layout(width, PanelKind::Wireless, 120);
            assert_eq!(l.row_rect(1, 0., 0.).y - l.row_rect(0, 0., 0.).y, 54.);
            let mut offset = 0.;
            for i in 0..l.count {
                offset = l.scroll_target(i, offset);
                let r = l.row_rect(i, offset, 0.);
                assert!(
                    r.y >= TOP && r.bottom() <= l.height - FOOT && l.visible(offset).contains(&i)
                );
                for expanded in [false, true] {
                    let g = NetworkLayout::new(r, expanded);
                    assert!(
                        g.symbol.right() < g.text.x
                            && g.text.right() < g.action.x
                            && g.text.w > 120.
                    );
                    assert_eq!(g.action.w > 0., expanded);
                    if r.w >= 460. {
                        assert!(g.text.right() < g.badge.x && g.badge.right() < g.action.x);
                    }
                }
                let (title, field, submit) = NetworkLayout::secret(r);
                assert!(
                    title.right() < field.x
                        && field.right() < submit.x
                        && submit.right() < r.right()
                );
                assert!(field.w >= 90. && field.y >= r.y && field.bottom() <= r.bottom());
            }
            let r = l.row_rect(0, 24., 0.);
            let hits = [(r, true)];
            assert_eq!(l.hit_index(r.x + 10., TOP - 1., hits.into_iter()), None);
            assert_eq!(l.hit_index(r.x + 10., TOP + 1., hits.into_iter()), Some(0));
        }
        assert_eq!(NetworkLayout::dots("abc测试", 180.), "•••••");
        assert!(NetworkLayout::dots(&"•".repeat(64), 90.).chars().count() < 10);
    }

    #[test]
    fn wireless_shared_row_uses_typed_signal_and_retains_popup_actions() {
        use crate::control_center::{
            QuickListAction, QuickListItemVisual, WifiRowInfo, hit_test_quick_list,
        };
        for (signal, expected) in [
            (None, 0),
            (Some(0), 0),
            (Some(1), 1),
            (Some(25), 1),
            (Some(70), 3),
            (Some(101), 4),
        ] {
            assert_eq!(NetworkLayout::bars(signal), expected);
        }
        let info = WifiRowInfo {
            signal: Some(70),
            secured: true,
            saved: true,
        };
        let mut row = WirelessRow {
            title: "已连接 100%",
            detail: "已保存  ·  WPA2 · 70%",
            info,
            connected: false,
            selected: false,
        };
        assert_eq!(row.state(), "已保存");
        assert_eq!(row.subtitle(true), "WPA2 · 70%");
        assert_eq!(row.subtitle(false), "已保存 · WPA2 · 70%");
        row.connected = true;
        assert_eq!(row.state(), "已连接");
        let item = QuickListItemVisual {
            title: "测试".into(),
            subtitle: "WPA2 · 70%".into(),
            active: true,
            selected: true,
            secondary_label: Some("忘记".into()),
            is_section_header: false,
            expand_progress: 1.,
            action_primary: Some("断开".into()),
            wifi: Some(info),
        };
        let hit = |x, y| hit_test_quick_list(x, y, 332., 260., std::slice::from_ref(&item), false);
        assert_eq!(hit(40., 64.), QuickListAction::SelectItem(0));
        assert_eq!(hit(80., 112.), QuickListAction::PrimaryAction(0));
        assert_eq!(hit(288., 112.), QuickListAction::SecondaryItem(0));
        assert_eq!(hit(90., 226.), QuickListAction::OpenSettings);
    }

    #[test]
    fn every_category_fits_small_clients() {
        let n = CATEGORY_NAMES.len();
        assert_eq!(n, 12);
        for height in [290., 320., 342., 358., 380., 461., 680., 1080.] {
            let l = PanelLayout {
                height,
                ..layout(440., PanelKind::Links, 0)
            };
            let h = l.nav_h(n);
            let hits: Vec<_> = (0..n)
                .map(|i| (RectF::new(10., l.nav_y(n, i), 42., h), false))
                .collect();
            assert!(h >= 22.);
            for (i, (r, _)) in hits.iter().enumerate() {
                assert!(r.y >= 0. && r.y + r.h <= height);
                assert_eq!(
                    l.hit_index(31., r.y + h * 0.5, hits.iter().copied()),
                    Some(i)
                );
                if i > 0 {
                    assert!(hits[i - 1].0.y + h <= r.y + 0.001);
                }
            }
        }
    }
    #[test]
    fn category_motion_tracks_the_selected_row_and_stops() {
        let n = CATEGORY_NAMES.len();
        let l = layout(870., PanelKind::Links, 0);
        let mut indicator = SlideIndicator::new(l.nav_y(n, 0), l.nav_h(n));
        let target = l.nav_y(n, n - 1);
        indicator.set_target(target, l.nav_h(n));
        if indicator.is_animating() {
            indicator.tick(1. / 60.);
            assert!(indicator.pos.value > l.nav_y(n, 0) && indicator.pos.value < target);
        }
        for _ in 0..240 {
            indicator.tick(1. / 60.);
        }
        assert!(!indicator.is_animating());
        assert!((indicator.pos.value - target).abs() < 0.01);
        assert!(!indicator.tick(1. / 60.));
    }
    #[test]
    fn volume_targets_stay_separate_in_compact_and_wide_panels() {
        for kind in [PanelKind::Links, PanelKind::Details] {
            for width in [440., 550., 660., 742., 850., 970., 1600.] {
                let l = layout(width, kind, 1);
                let (_, x, w) = l.content();
                let row = RectF::new(x, TOP + 4., w - 12., l.item_shape().1 - 9.);
                let v = VolumeLayout::new(row);
                assert!(v.button.x >= row.x + 13.9 && v.button.y >= row.y);
                assert!(v.button.bottom() <= row.bottom());
                assert!(v.button.right() <= v.label.x && v.label.right() < v.slider.x);
                assert!(v.slider.right() + 8. <= row.right());
                assert!(v.slider.w >= 90.);
                if v.stacked {
                    assert!(v.button.y >= row.y + 53.);
                } else {
                    assert!(v.button.x >= row.x + 90.);
                }
                let y = v.slider.y + 17.;
                let hit = |x| l.hit_index(x, y, [(v.slider, true), (v.button, true)].into_iter());
                assert_eq!(hit(v.button.x + 18.), Some(1));
                assert_eq!(hit(v.label.x + 25.), None);
                assert_eq!(hit(v.slider.x + 1.), Some(0));
                assert_eq!(PanelLayout::fraction(v.slider, v.slider.x), 0.);
                assert!((PanelLayout::fraction(v.slider, v.slider.right()) - 1.).abs() < 0.001);
            }
        }
    }
    #[test]
    fn bounded_render_in_long_lists() {
        for w in [440., 580., 660., 850., 1140., 1600.] {
            let l = layout(w, PanelKind::Details, 50000);
            let (_, x, width) = l.content();
            assert!(x + width <= w && width >= 310.);
            let range = l.visible(250000.);
            assert!(range.len() <= 16 && range.start > 2000);
            assert_eq!(l.visible(l.max_scroll()).end, 50000);
        }
        assert!(layout(600., PanelKind::Links, 0).visible(0.).is_empty());
    }
    #[test]
    fn home_grid_tracks_keyboard_selection() {
        for (w, cols) in [(440., 1), (870., 2), (1600., 2)] {
            let l = layout(w, PanelKind::Home, 45);
            assert_eq!(l.item_shape().0, cols);
            let mut offset = 0.;
            for n in (0..45).chain((0..45).rev()) {
                offset = l.scroll_target(n, offset);
                assert!(l.visible(offset).contains(&n));
                assert!((0.0..=l.max_scroll()).contains(&offset));
            }
        }
    }
    #[test]
    fn clipped_actions_do_not_leak_to_chrome() {
        let l = layout(1000., PanelKind::Details, 100);
        let hits = [
            (RectF::new(50., 30., 500., 42.), false),
            (RectF::new(50., 20., 500., 625.), true),
        ];
        assert_eq!(l.hit_index(150., 35., hits.into_iter()), Some(0));
        assert_eq!(l.hit_index(150., TOP, hits.into_iter()), Some(1));
        assert_eq!(l.hit_index(150., l.height - FOOT, hits.into_iter()), None);
        assert_eq!(l.hit_index(150., -3., hits.into_iter()), None);
    }
    #[test]
    fn bar_sleeps_after_hover_and_release() {
        let l = layout(900., PanelKind::Links, 34);
        let mut bar = PanelScroll::default();
        let metrics = l.metrics(0.);
        assert!(!bar.is_animating());
        bar.move_to(metrics, 500., 188.);
        assert!(!bar.is_animating());
        bar.move_to(metrics, 879., 188.);
        assert!(bar.is_animating());
        for _ in 0..36 {
            bar.tick(1. / 60.);
        }
        assert!(!bar.is_animating());
        assert!(bar.press(metrics, 892., TOP).is_some());
        assert!(bar.dragging());
        bar.release();
        bar.leave();
        for _ in 0..36 {
            bar.tick(1. / 60.);
        }
        assert!(!bar.is_animating());
        assert!(!bar.dragging());
    }
    #[test]
    fn drag_clamps_inside_view() {
        let r = RectF::new(100., 12., 200., 32.);
        assert_eq!(PanelLayout::fraction(r, 99.), 0.);
        assert_eq!(PanelLayout::fraction(r, 200.), 0.5);
        assert_eq!(PanelLayout::fraction(r, 350.), 1.);
        let l = layout(880., PanelKind::Links, 51);
        let mut bar = ScrollBar::default();
        assert_eq!(bar.press(l.metrics(0.), 879., TOP), Some(0.));
        assert_eq!(
            bar.move_to(l.metrics(0.), 30., l.height),
            Some(l.max_scroll())
        );
        bar.release();
        assert_eq!(bar.move_to(l.metrics(0.), 40., TOP), None);
    }
}

pub(crate) fn connected_surface(p:&crate::LumaPalette,hover:f32)->crate::Rgba{p.success.mul_alpha(0.065+0.055*hover)}

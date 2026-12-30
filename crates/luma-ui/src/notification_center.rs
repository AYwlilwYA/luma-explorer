//! Animated Notification Center (`luma-ui::notification_center`) —
//! Full-physics, app-grouped Notification Center shared by `luma-ui-studio` and `shell-host`.
//!
//! Features:
//! - Pendulum bell swing physics on arrival + glowing crescent moon morph on DND toggle
//! - Elastic bouncing total count pill badge (`SpringValue`)
//! - Strict in-place app grouping: every app is a cohesive group that stays in place
//!   whether collapsed (physical depth-peek card deck) or expanded (unified group container)
//! - Full desktop interaction (hover `×`, click-to-expand action bar, right-click context menu)
//!   PLUS optional 1:1 horizontal swipe-to-dismiss (separated from entrance `enter_x` so red
//!   delete slot NEVER flashes on entrance, and card NEVER vanishes while still held!)
//! - Live animated progress notification with sweeping specular shimmer
//! - Waterfall cascading Clear All / Clear App Group + serene floating halo empty state
//! - Smooth spring wheel scrolling (`SpringScroll`)

#[path = "notification_banner.rs"]
pub mod banner;

use std::collections::{HashMap, HashSet};

use crate::motion::{ParticleBurst, SpringScroll, SpringValue, ToggleSpring};
use crate::theme::Rgba;
#[cfg(windows)]
use crate::theme::LumaPalette;
use crate::widgets::RectF;
#[cfg(windows)]
use crate::widgets::TextStyle;

fn make_spring(initial: f32, stiffness: f32, damping: f32) -> SpringValue {
    let mut sp = SpringValue::snappy(initial);
    sp.stiffness = stiffness;
    sp.damping = damping;
    sp
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotifTone {
    Info,
    Success,
    Warning,
    Urgent,
    Message,
    Progress,
}

impl NotifTone {
    pub fn accent(self, fallback: Rgba) -> Rgba {
        match self {
            Self::Info | Self::Progress => fallback,
            Self::Success => Rgba::from_u8(52, 211, 153, 255),
            Self::Warning => Rgba::from_u8(251, 191, 36, 255),
            Self::Urgent => Rgba::from_u8(251, 113, 133, 255),
            Self::Message => Rgba::from_u8(74, 222, 128, 255),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotifEvent {
    None,
    Opened { id: u64, app: String, title: String },
    Action { id: u64, index: usize },
    Dismissed { id: u64, app: String },
    ClearedAll(usize),
    ClearedGroup { app: String, count: usize },
    DndToggled(bool),
    GroupToggled { app: String, expanded: bool },
}

/// Snapshot of a hit-tested notification card for building desktop right-click context menus.
#[derive(Debug, Clone)]
pub struct NotifCardHit {
    pub id: u64,
    pub app: String,
    pub title: String,
    pub body: String,
    pub action_primary: Option<String>,
    pub action_secondary: Option<String>,
    pub group_count: usize,
    pub group_expanded: bool,
}

pub struct NotifItem {
    pub id: u64,
    pub external_id: Option<u64>,
    pub actions: Vec<String>,
    pub thumbnail_key: Option<u64>,
    pub app: String,
    pub app_badge: String,
    pub title: String,
    pub body: String,
    pub time_label: String,
    pub tone: NotifTone,
    pub progress: Option<f32>,
    pub action_primary: Option<String>,
    pub action_secondary: Option<String>,

    // Per-card physics springs (enter_x strictly separated from user swipe_x!)
    pub y_spring: SpringValue,
    pub enter_spring: SpringValue,
    pub enter_x: SpringValue,
    pub height_spring: SpringValue,
    pub swipe_x: SpringValue,
    pub hover_spring: SpringValue,
    pub detail_spring: SpringValue,
    pub y_inited: bool,
    pub expanded: bool,
    pub dismissing: bool,
    pub dismiss_delay: f32,
    pub dismiss_dir: f32,
    pub particle_emitted: bool,
    pub last_rect: RectF,
}

#[derive(Debug, Clone, Copy)]
struct CardDragState {
    id: u64,
    start_x: f32,
    start_y: f32,
    last_x: f32,
    velocity_x: f32,
    dragging_h: bool,
}

#[derive(Debug, Clone)]
struct AppGroupBucket {
    app: String,
    expanded: bool,
    indices: Vec<usize>,
    active_count: usize,
}

pub struct LumaNotificationCenter {
    pub items: Vec<NotifItem>,
    next_id: u64,
    pub dnd: bool,
    pub dnd_toggle: ToggleSpring,
    pub dnd_tint: SpringValue,
    pub bell_swing: SpringValue,
    pub badge_scale: SpringValue,
    pub empty_spring: SpringValue,
    pub scroll: SpringScroll,
    pub particles: ParticleBurst,
    pub expanded_groups: HashSet<String>,
    pub group_springs: HashMap<String, SpringValue>,
    pub elapsed: f32,
    pub stiffness: f32,
    pub damping: f32,
    hovered_id: Option<u64>,
    dragging: Option<CardDragState>,
    pressed: Option<CenterPress>,
    action_feedback: crate::motion::HoverDeck<(u64, usize)>,
    clear_hover: SpringValue,
    pub last_bounds: RectF,
    pub last_list_rect: RectF,
    last_radius: f32,
    last_dnd_rect: RectF,
    last_clear_rect: RectF,
    last_toggle_all_rect: RectF,
    group_header_rects: Vec<(String, RectF, RectF)>, // (app, collapse_rect, clear_group_rect)
    card_action_rects: Vec<(u64, RectF, RectF, RectF)>,
}

impl Default for LumaNotificationCenter {
    fn default() -> Self {
        Self::new_with_demo_data()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum CenterPress {
    Dnd,
    Clear,
    Groups,
    Collapse(String),
    ClearGroup(String),
    Close(u64),
    Expand(u64),
    Action(u64, usize, String, Option<u64>),
    Body(u64),
}

impl LumaNotificationCenter {
    pub fn new_empty() -> Self {
        let mut bell_swing = make_spring(0.0, 210.0, 6.5);
        bell_swing.snap(0.0);
        let mut badge_scale = make_spring(1.0, 420.0, 14.0);
        badge_scale.snap(1.0);
        let mut dnd_tint = make_spring(0.0, 240.0, 22.0);
        dnd_tint.snap(0.0);
        let mut empty_spring = make_spring(1.0, 260.0, 20.0);
        empty_spring.snap(1.0);
        let mut clear_hover = make_spring(0.0, 360.0, 26.0);
        clear_hover.snap(0.0);

        Self {
            items: Vec::new(),
            next_id: 1,
            dnd: false,
            dnd_toggle: ToggleSpring::new(false),
            dnd_tint,
            bell_swing,
            badge_scale,
            empty_spring,
            scroll: SpringScroll::new(),
            particles: ParticleBurst::default(),
            expanded_groups: HashSet::new(),
            group_springs: HashMap::new(),
            elapsed: 0.0,
            stiffness: 340.0,
            damping: 22.0,
            hovered_id: None,
            dragging: None,
            pressed: None,
            action_feedback: crate::motion::HoverDeck::new(),
            clear_hover,
            last_bounds: RectF::default(),
            last_list_rect: RectF::default(),
            last_radius: 14.,
            last_dnd_rect: RectF::default(),
            last_clear_rect: RectF::default(),
            last_toggle_all_rect: RectF::default(),
            group_header_rects: Vec::new(),
            card_action_rects: Vec::new(),
        }
    }

    pub fn new_with_demo_data() -> Self {
        let mut nc = Self::new_empty();
        nc.seed_demo_notifications();
        nc
    }

    pub fn set_spring_params(&mut self, stiffness: f32, damping: f32) {
        self.stiffness = stiffness.clamp(140.0, 600.0);
        self.damping = damping.clamp(10.0, 48.0);
        self.dnd_toggle.set_params(self.stiffness, self.damping);
        for item in &mut self.items {
            item.y_spring.stiffness = self.stiffness;
            item.y_spring.damping = (self.damping * 1.15).clamp(14.0, 50.0);
            item.enter_spring.stiffness = self.stiffness;
            item.enter_spring.damping = self.damping;
            item.enter_x.stiffness = self.stiffness;
            item.enter_x.damping = self.damping;
            item.swipe_x.stiffness = self.stiffness * 1.05;
            item.swipe_x.damping = self.damping;
            item.detail_spring.stiffness = self.stiffness;
            item.detail_spring.damping = (self.damping * 1.1).clamp(14.0, 48.0);
        }
    }

    pub fn seed_demo_notifications(&mut self) {
        self.items.clear();
        self.expanded_groups.clear();
        self.scroll.jump_to(0.0);
        // Oldest first -> newest app group sits cleanly at the top!
        self.push_internal(
            "日历提醒",
            "历",
            "15 分钟后：LumaShell 架构评审",
            "会议室 B-302 · 讨论窗口合成器与通知中心交互细节",
            "12 分钟前",
            NotifTone::Warning,
            None,
            None,
            None,
            0.20,
        );
        self.push_internal(
            "系统安全",
            "盾",
            "内核驱动签名校验完成",
            "已拦截 1 次未知后台自启请求，系统处于受保护状态。",
            "8 分钟前",
            NotifTone::Success,
            None,
            None,
            None,
            0.16,
        );
        self.push_internal(
            "Luma Files",
            "文",
            "批量归档任务已排队",
            "待同步：Projects/LumaShell/assets (420 MB)",
            "5 分钟前",
            NotifTone::Info,
            None,
            None,
            None,
            0.14,
        );
        self.push_internal(
            "Luma Files",
            "文",
            "正在同步 4K 素材归档",
            "NVMe → NAS · 1.24 GB/s · 剩余 6 秒",
            "进行中",
            NotifTone::Progress,
            Some(0.62),
            None,
            None,
            0.10,
        );
        self.push_internal(
            "微信",
            "微",
            "产品设计群 · Kiki",
            "附件：LumaShell-Motion-Spec-v2.fig（14.2 MB）",
            "3 分钟前",
            NotifTone::Message,
            None,
            None,
            None,
            0.08,
        );
        self.push_internal(
            "微信",
            "微",
            "产品设计群 · 阿哲",
            "收到！右键菜单和按应用原地分组太顺手了。",
            "1 分钟前",
            NotifTone::Message,
            None,
            None,
            None,
            0.04,
        );
        self.push_internal(
            "微信",
            "微",
            "产品设计群 · 林清",
            "通知中心新版动效预览已经上线，点击可原地展开分组，右键可直接操作！",
            "刚刚",
            NotifTone::Message,
            None,
            None,
            None,
            0.0,
        );
        if let Some(item) = self.items.first_mut() {
            item.actions = vec!["查看消息".into(), "稍后提醒".into()];
        }
        self.bell_swing.velocity += 10.5;
        self.badge_scale.velocity += 4.2;
        self.empty_spring.set_target(0.0);
    }

    #[allow(clippy::too_many_arguments)]
    fn push_internal(
        &mut self,
        app: &str,
        badge: &str,
        title: &str,
        body: &str,
        time_label: &str,
        tone: NotifTone,
        progress: Option<f32>,
        action_primary: Option<&str>,
        action_secondary: Option<&str>,
        initial_y_offset: f32,
    ) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        let mut enter_spring = make_spring(0.0, self.stiffness, self.damping);
        enter_spring.set_target(1.0);
        let mut enter_x = make_spring(46.0 + initial_y_offset * 60.0, self.stiffness, self.damping);
        enter_x.set_target(0.0);
        let mut y_spring = make_spring(-24.0 - initial_y_offset * 100.0, self.stiffness, (self.damping * 1.15).clamp(14.0, 50.0));
        y_spring.set_target(0.0);
        let mut height_spring = make_spring(0.0, self.stiffness, (self.damping * 1.1).clamp(14.0, 48.0));
        height_spring.set_target(78.0);
        let mut swipe_x = make_spring(0.0, self.stiffness * 1.05, self.damping);
        swipe_x.snap(0.0);
        let mut hover_spring = make_spring(0.0, 380.0, 26.0);
        hover_spring.snap(0.0);
        let mut detail_spring = make_spring(0.0, self.stiffness, (self.damping * 1.1).clamp(14.0, 48.0));
        detail_spring.snap(0.0);

        self.items.insert(
            0,
            NotifItem {
                id,
                external_id: None,
                actions: Vec::new(),
                thumbnail_key: None,
                app: app.to_string(),
                app_badge: badge.to_string(),
                title: title.to_string(),
                body: body.to_string(),
                time_label: time_label.to_string(),
                tone,
                progress,
                action_primary: action_primary.map(|s| s.to_string()),
                action_secondary: action_secondary.map(|s| s.to_string()),
                y_spring,
                enter_spring,
                enter_x,
                height_spring,
                swipe_x,
                hover_spring,
                detail_spring,
                y_inited: false,
                expanded: false,
                dismissing: false,
                dismiss_delay: 0.0,
                dismiss_dir: 1.0,
                particle_emitted: false,
                last_rect: RectF::default(),
            },
        );
        id
    }

    /// Push a brand-new notification to the top of its app group with full physics fanfare!
    #[allow(clippy::too_many_arguments)]
    pub fn push_notification(
        &mut self,
        app: &str,
        badge: &str,
        title: &str,
        body: &str,
        tone: NotifTone,
        action_primary: Option<&str>,
        action_secondary: Option<&str>,
    ) -> u64 {
        let id = self.push_internal(
            app,
            badge,
            title,
            body,
            "刚刚",
            tone,
            None,
            action_primary,
            action_secondary,
            0.0,
        );
        let kick = if tone == NotifTone::Urgent { 18.0 } else { 13.0 };
        self.bell_swing.velocity += kick;
        self.badge_scale.velocity += 5.5;
        self.empty_spring.set_target(0.0);
        self.scroll.jump_to(0.0);
        id
    }

    /// Upsert a notification keyed by external Windows identity (`(AUMID, NotificationId)` or `(AUMID, tag, group)`):
    /// - If an active card with the same `identity` already exists, updates its title/body/time/tone in-place
    ///   (promoting it to the top when content changed) without creating a duplicate card.
    /// - Otherwise inserts a new card with `external_id = Some(identity)`.
    /// Returns `(ui_id, is_new)`.
    #[allow(clippy::too_many_arguments)]
    pub fn upsert_notification(
        &mut self,
        identity: u64,
        app: &str,
        badge: &str,
        title: &str,
        body: &str,
        time_label: &str,
        tone: NotifTone,
        action_primary: Option<&str>,
        action_secondary: Option<&str>,
    ) -> (u64, bool) {
        if let Some(pos) = self
            .items
            .iter()
            .position(|it| !it.dismissing && it.external_id == Some(identity))
        {
            let content_changed = {
                let it = &mut self.items[pos];
                let changed = it.title != title || it.body != body || it.app != app;
                if changed {
                    it.expanded = false;
                    it.actions.clear();
                    it.thumbnail_key = None;
                }
                it.app = app.to_string();
                it.app_badge = badge.to_string();
                it.title = title.to_string();
                it.body = body.to_string();
                if !time_label.is_empty() {
                    it.time_label = time_label.to_string();
                }
                it.tone = tone;
                it.action_primary = action_primary.map(|s| s.to_string());
                it.action_secondary = action_secondary.map(|s| s.to_string());
                changed
            };
            let ui_id = self.items[pos].id;
            if content_changed && (self.dragging.is_some_and(|d| d.id == ui_id)
                || matches!(&self.pressed, Some(CenterPress::Action(id, ..)) if *id == ui_id))
            {
                self.cancel_pointer();
            }
            if content_changed && pos > 0 {
                let updated = self.items.remove(pos);
                self.items.insert(0, updated);
            }
            return (ui_id, false);
        }

        let id = self.push_internal(
            app,
            badge,
            title,
            body,
            if time_label.is_empty() { "刚刚" } else { time_label },
            tone,
            None,
            action_primary,
            action_secondary,
            0.0,
        );
        if let Some(first) = self.items.first_mut()
            && first.id == id
        {
            first.external_id = Some(identity);
        }
        let kick = if tone == NotifTone::Urgent { 18.0 } else { 13.0 };
        self.bell_swing.velocity += kick;
        self.badge_scale.velocity += 5.5;
        self.empty_spring.set_target(0.0);
        self.scroll.jump_to(0.0);
        (id, true)
    }

    pub fn active_count(&self) -> usize {
        self.items.iter().filter(|i| !i.dismissing).count()
    }

    pub fn app_group_count(&self) -> usize {
        self.build_app_groups().iter().filter(|g| g.active_count > 0).count()
    }

    pub fn toggle_dnd(&mut self) -> bool {
        self.dnd = !self.dnd;
        self.dnd_toggle.sync(self.dnd);
        self.dnd_tint.set_target(if self.dnd { 1.0 } else { 0.0 });
        self.bell_swing.velocity += if self.dnd { -9.5 } else { 11.0 };
        self.dnd
    }

    pub fn toggle_group(&mut self, app: &str) -> bool {
        let now_expanded = if self.expanded_groups.contains(app) {
            self.expanded_groups.remove(app);
            false
        } else {
            self.expanded_groups.insert(app.to_string());
            true
        };
        let sp = self
            .group_springs
            .entry(app.to_string())
            .or_insert_with(|| make_spring(0.0, self.stiffness, self.damping));
        sp.set_target(if now_expanded { 1.0 } else { 0.0 });
        now_expanded
    }

    pub fn dismiss(&mut self, id: u64, accent: Rgba) -> Option<String> {
        let mut app_name = None;
        if let Some(item) = self.items.iter_mut().find(|i| i.id == id && !i.dismissing) {
            item.dismissing = true;
            item.dismiss_delay = 0.0;
            item.dismiss_dir = 1.0;
            item.swipe_x.set_target(380.0);
            item.enter_spring.set_target(0.0);
            item.height_spring.set_target(0.0);
            app_name = Some(item.app.clone());
            if !item.particle_emitted && item.last_rect.w > 1.0 {
                let c = item.tone.accent(accent);
                self.particles.emit_rect(
                    item.last_rect.x + item.last_rect.w * 0.55,
                    item.last_rect.y + 8.0,
                    item.last_rect.w * 0.35,
                    (item.last_rect.h - 16.0).max(16.0),
                    c.r,
                    c.g,
                    c.b,
                );
                item.particle_emitted = true;
            }
            self.badge_scale.velocity += 3.8;
        }
        app_name
    }

    /// Cascading waterfall clear for a single app group.
    pub fn dismiss_group(&mut self, app: &str) -> usize {
        let mut count = 0usize;
        for item in &mut self.items {
            if item.app == app && !item.dismissing {
                item.dismissing = true;
                item.dismiss_delay = 0.001 + (count as f32) * 0.042;
                item.dismiss_dir = 1.0;
                count += 1;
            }
        }
        if count > 0 {
            self.expanded_groups.remove(app);
            self.badge_scale.velocity += 4.2;
            self.bell_swing.velocity -= 6.5;
        }
        count
    }

    /// Waterfall cascading clear-all: each card launches out to the right 46ms after the previous!
    pub fn clear_all(&mut self) -> usize {
        let mut count = 0usize;
        for item in &mut self.items {
            if !item.dismissing {
                item.dismissing = true;
                item.dismiss_delay = 0.001 + (count as f32) * 0.046;
                item.dismiss_dir = 1.0;
                count += 1;
            }
        }
        if count > 0 {
            self.expanded_groups.clear();
            self.badge_scale.velocity += 5.0;
            self.bell_swing.velocity -= 8.0;
        }
        count
    }

    pub fn replay_entrance(&mut self) {
        let mut rank = 0usize;
        for item in &mut self.items {
            if !item.dismissing {
                item.enter_spring.snap(0.0);
                item.enter_spring.set_target(1.0);
                // Strictly animate `enter_x` — NEVER touch `swipe_x` so red delete slot never appears!
                item.enter_x.snap(48.0 + rank as f32 * 16.0);
                item.enter_x.set_target(0.0);
                item.swipe_x.snap(0.0);
                rank += 1;
            }
        }
        self.bell_swing.velocity += 12.0;
        self.badge_scale.velocity += 4.5;
    }

    /// Groups ALL notifications strictly by `app`, ordered by each app's newest item!
    /// Expanding or collapsing a group NEVER moves its items to a different position.
    fn build_app_groups(&self) -> Vec<AppGroupBucket> {
        let mut order: Vec<String> = Vec::new();
        let mut map: HashMap<String, Vec<usize>> = HashMap::new();
        for (idx, item) in self.items.iter().enumerate() {
            if !map.contains_key(&item.app) {
                order.push(item.app.clone());
            }
            map.entry(item.app.clone()).or_default().push(idx);
        }
        order
            .into_iter()
            .map(|app| {
                let indices = map.remove(&app).unwrap_or_default();
                let active_count = indices.iter().filter(|&&i| !self.items[i].dismissing).count();
                let expanded = self.expanded_groups.contains(&app) && active_count > 1;
                AppGroupBucket {
                    app,
                    expanded,
                    indices,
                    active_count,
                }
            })
            .collect()
    }

    /// Hit-tests which notification card is under `(x, y)` (for right-click desktop context menus).
    pub fn hit_test_card(&self, x: f32, y: f32) -> Option<NotifCardHit> {
        if !self.last_list_rect.contains(x, y) {
            return None;
        }
        let item = self
            .items
            .iter()
            .find(|i| !i.dismissing && i.last_rect.w > 1.0 && i.last_rect.contains(x, y))?;
        let group_count = self
            .items
            .iter()
            .filter(|i| !i.dismissing && i.app == item.app)
            .count();
        let group_expanded = self.expanded_groups.contains(&item.app) && group_count > 1;
        Some(NotifCardHit {
            id: item.id,
            app: item.app.clone(),
            title: item.title.clone(),
            body: item.body.clone(),
            action_primary: item.action_primary.clone(),
            action_secondary: item.action_secondary.clone(),
            group_count,
            group_expanded,
        })
    }

    fn target_card_height(item: &NotifItem, stack_count: usize) -> f32 {
        if item.dismissing && item.dismiss_delay <= 0.0 {
            return 0.0;
        }
        let base = if item.progress.is_some() { 86.0 } else { 78.0 };
        let detail_bonus = item.detail_spring.value.clamp(0.0, 1.0) * 40.0;
        let stack_peek = if stack_count >= 3 {
            14.0
        } else if stack_count == 2 {
            8.0
        } else {
            0.0
        };
        base + detail_bonus + stack_peek + banner::extra_height(item.actions.len(), item.thumbnail_key.is_some())
    }

    fn content_fits(item: &NotifItem) -> bool {
        let minimum = if item.progress.is_some() { 80. } else { 72. };
        item.last_rect.h >= minimum + banner::extra_height(item.actions.len(), item.thumbnail_key.is_some())
    }

    pub fn is_dragging(&self) -> bool {
        self.dragging.is_some()
    }

    pub fn is_animating(&self) -> bool {
        self.dragging.is_some()
            || self.action_feedback.is_animating()
            || !self.dnd_toggle.thumb.is_settled()
            || !self.dnd_tint.is_settled()
            || !self.bell_swing.is_settled()
            || !self.badge_scale.is_settled()
            || !self.empty_spring.is_settled()
            || !self.clear_hover.is_settled()
            || self.scroll.is_animating()
            || self.particles.is_animating()
            || self.group_springs.values().any(|s| !s.is_settled())
            || self.items.iter().any(|i| {
                !i.y_spring.is_settled()
                    || !i.enter_spring.is_settled()
                    || !i.enter_x.is_settled()
                    || !i.height_spring.is_settled()
                    || !i.swipe_x.is_settled()
                    || !i.hover_spring.is_settled()
                    || !i.detail_spring.is_settled()
                    || i.dismissing
                    || i.progress.is_some()
            })
            || self.active_count() == 0
    }

    pub fn tick(&mut self, dt: f32, accent: Rgba) -> bool {
        let dt = dt.clamp(0.001, 0.05);
        self.elapsed += dt;
        let mut active = self.action_feedback.tick(dt);

        if self.dnd_toggle.tick(dt) {
            active = true;
        }
        if self.dnd_tint.step(dt) {
            active = true;
        }
        if self.bell_swing.step(dt) {
            active = true;
        }
        if self.badge_scale.step(dt) {
            active = true;
        }
        if self.clear_hover.step(dt) {
            active = true;
        }
        if self.scroll.tick(dt) {
            active = true;
        }
        if self.particles.tick(dt) {
            active = true;
        }
        for sp in self.group_springs.values_mut() {
            if sp.step(dt) {
                active = true;
            }
        }

        let groups = self.build_app_groups();
        let has_visible_active = groups.iter().any(|g| g.active_count > 0);
        self.empty_spring.set_target(if has_visible_active { 0.0 } else { 1.0 });
        if self.empty_spring.step(dt) {
            active = true;
        }

        let mut cursor_y = 6.0f32;
        for g in &groups {
            if g.expanded && g.active_count > 1 {
                cursor_y += 30.0; // App-group header strip inside unified group frame
            }
            let mut first_active_shown = false;
            for &idx in &g.indices {
                let item = &mut self.items[idx];
                if let Some(p) = item.progress.as_mut() {
                    if !item.dismissing {
                        *p += dt * 0.055;
                        if *p > 1.0 {
                            *p = 0.08;
                        }
                        active = true;
                    }
                }

                // Staggered waterfall clear countdown
                if item.dismissing && item.dismiss_delay > 0.0 {
                    item.dismiss_delay = (item.dismiss_delay - dt).max(0.0);
                    if item.dismiss_delay <= 0.0 {
                        item.swipe_x.set_target(item.dismiss_dir * 380.0);
                        item.enter_spring.set_target(0.0);
                        item.height_spring.set_target(0.0);
                        if !item.particle_emitted && item.last_rect.w > 1.0 {
                            let c = item.tone.accent(accent);
                            self.particles.emit_rect(
                                item.last_rect.x + item.last_rect.w * 0.5,
                                item.last_rect.y + 8.0,
                                item.last_rect.w * 0.35,
                                (item.last_rect.h - 16.0).max(16.0),
                                c.r,
                                c.g,
                                c.b,
                            );
                            item.particle_emitted = true;
                        }
                    }
                    active = true;
                }

                // Collapsed multi-card group: only top active card occupies layout slot; tucked cards follow its y
                let is_tucked = !g.expanded && g.active_count > 1 && !item.dismissing && first_active_shown;
                if !item.dismissing && !first_active_shown {
                    first_active_shown = true;
                }
                let stack_count = if !g.expanded && g.active_count > 1 && !item.dismissing && !is_tucked {
                    g.active_count
                } else {
                    1
                };

                let target_h = if is_tucked {
                    78.0
                } else {
                    Self::target_card_height(item, stack_count)
                };
                item.height_spring.set_target(target_h);
                if item.height_spring.step(dt) {
                    active = true;
                }

                if !item.y_inited {
                    item.y_spring.snap((cursor_y - 18.0).max(-14.0));
                    item.y_inited = true;
                }
                item.y_spring.set_target(if is_tucked { (cursor_y - 78.0).max(6.0) } else { cursor_y });
                if item.y_spring.step(dt) {
                    active = true;
                }

                if item.enter_spring.step(dt) {
                    active = true;
                }
                if item.enter_x.step(dt) {
                    active = true;
                }

                let is_being_dragged = self.dragging.map(|d| d.id == item.id && d.dragging_h).unwrap_or(false);
                if !is_being_dragged && item.swipe_x.step(dt) {
                    active = true;
                }

                let is_hov = self.hovered_id == Some(item.id) && !item.dismissing && !is_tucked;
                item.hover_spring.set_target(if is_hov { 1.0 } else { 0.0 });
                if item.hover_spring.step(dt) {
                    active = true;
                }

                item.detail_spring.set_target(if item.expanded && !item.dismissing && !is_tucked { 1.0 } else { 0.0 });
                if item.detail_spring.step(dt) {
                    active = true;
                }

                if !is_tucked {
                    let slot_h = item.height_spring.value.max(0.0);
                    if slot_h > 1.0 {
                        cursor_y += slot_h + if g.expanded { 8.0 } else { 10.0 };
                    }
                }
            }
            if g.expanded && g.active_count > 1 {
                cursor_y += 6.0; // Bottom padding of unified app-group frame
            }
        }

        // Remove fully dismissed cards
        self.items.retain(|i| {
            !(i.dismissing
                && i.dismiss_delay <= 0.0
                && i.height_spring.value <= 2.0
                && i.enter_spring.value <= 0.04)
        });

        let view_h = self.last_list_rect.h.max(120.0);
        self.scroll.set_max_scroll((cursor_y - view_h + 12.0).max(0.0));

        if has_visible_active && self.items.iter().any(|i| !i.dismissing && i.progress.is_some()) {
            active = true;
        }
        if !has_visible_active {
            active = true;
        }
        active
    }

    pub fn on_pointer_move(&mut self, x: f32, y: f32) -> bool {
        let action = match self.press_target(x, y) {
            Some(CenterPress::Action(id, index, ..)) if self.dragging.is_none() => Some((id, index)),
            _ => None,
        };
        let mut changed = self.action_feedback.set_hovered(action);
        let clear_hov = self.last_clear_rect.contains(x, y);
        self.clear_hover.set_target(if clear_hov { 1.0 } else { 0.0 });

        if let Some(mut d) = self.dragging {
            let dx = x - d.start_x;
            let dy = y - d.start_y;
            if !d.dragging_h && dx.abs() > 7.0 && dx.abs() > dy.abs() * 0.95 {
                d.dragging_h = true;
            }
            if d.dragging_h {
                d.velocity_x = (x - d.last_x) * 60.0;
                d.last_x = x;
                // Left drag: rubber-band resistance; Right drag: 1:1 up to 190px then soft elastic damping so it NEVER vanishes mid-hold!
                let mapped_dx = if dx < 0.0 {
                    dx * 0.26
                } else if dx > 190.0 {
                    190.0 + (dx - 190.0) * 0.28
                } else {
                    dx
                };
                if let Some(item) = self.items.iter_mut().find(|i| i.id == d.id) {
                    item.swipe_x.snap(mapped_dx);
                }
                changed = true;
            }
            self.dragging = Some(d);
            return changed || d.dragging_h;
        }

        let new_hov = if self.last_list_rect.contains(x, y) {
            self.items
                .iter()
                .find(|i| !i.dismissing && i.last_rect.w > 1.0 && i.last_rect.contains(x, y))
                .map(|i| i.id)
        } else {
            None
        };
        if new_hov != self.hovered_id {
            self.hovered_id = new_hov;
            changed = true;
        }
        changed
    }

    pub fn show_details(&mut self, id: u64) {
        if let Some(item) = self.items.iter_mut().find(|item| item.id == id && !item.dismissing) {
            item.expanded = true;
            item.detail_spring.set_target(1.);
        }
    }

    pub fn cancel_pointer(&mut self) {
        self.pressed = None;
        self.action_feedback.set_pressed(None);
        if let Some(drag) = self.dragging.take()
            && let Some(item) = self.items.iter_mut().find(|item| item.id == drag.id)
        {
            item.swipe_x.set_target(0.);
        }
    }

    fn press_surface(&self, x: f32, y: f32) -> Option<(CenterPress, RectF, f32)> {
        if !self.last_bounds.contains(x, y) { return None; }
        let hit = |r: RectF| r.w > 0. && r.h > 0. && r.contains(x, y);
        if hit(self.last_dnd_rect) {
            let switch = RectF::new(self.last_dnd_rect.right() - 42., self.last_dnd_rect.y + 2., 42., 22.);
            if hit(switch) { return Some((CenterPress::Dnd, switch, 11.)); }
            return Some((CenterPress::Dnd, self.last_dnd_rect, 11.));
        }
        if hit(self.last_clear_rect) { return Some((CenterPress::Clear, self.last_clear_rect, 7.)); }
        if hit(self.last_toggle_all_rect) { return Some((CenterPress::Groups, self.last_toggle_all_rect, 6.)); }
        if !hit(self.last_list_rect) { return None; }
        for (app, collapse, clear) in &self.group_header_rects {
            if hit(*collapse) { return Some((CenterPress::Collapse(app.clone()), *collapse, 6.)); }
            if hit(*clear) { return Some((CenterPress::ClearGroup(app.clone()), *clear, 6.)); }
        }
        for (id, close, expand, _) in &self.card_action_rects {
            if hit(*close) { return Some((CenterPress::Close(*id), *close, 6.)); }
            if hit(*expand) { return Some((CenterPress::Expand(*id), *expand, 8.5)); }
        }
        self.items.iter().find(|item| !item.dismissing && hit(item.last_rect))
            .map(|item| {
                if Self::content_fits(item) && !item.actions.is_empty() {
                    let buttons = banner::action_rects(item.last_rect, item.actions.len());
                    for (index, (rect, label)) in buttons.into_iter().zip(&item.actions).enumerate() {
                        if hit(rect) {
                            let action = CenterPress::Action(item.id, index, label.clone(), item.thumbnail_key);
                            return (action, rect, 7.);
                        }
                    }
                }
                (CenterPress::Body(item.id), item.last_rect, (self.last_radius - 1.).max(8.))
            })
    }

    fn press_target(&self, x: f32, y: f32) -> Option<CenterPress> {
        self.press_surface(x, y).map(|v| v.0)
    }

    pub fn press_with_ink(&mut self, pool: &mut crate::RipplePool, x: f32, y: f32) -> bool {
        use crate::{RippleLayer, click_feedback::ClickSurface};
        let target = self.press_surface(x, y);
        if let Some((_, rect, radius)) = &target {
            let layer = if self.last_list_rect.contains(x, y) { RippleLayer::Top } else { RippleLayer::Overlay };
            pool.press_ink_layer((x, y), ClickSurface::new(*rect, *radius), layer);
        } else if self.last_bounds.contains(x, y) {
            pool.press_ink_layer((x, y), ClickSurface::new(self.last_bounds, self.last_radius), RippleLayer::Base);
        }
        self.on_pointer_down(x, y);
        target.is_some()
    }

    pub fn on_pointer_down(&mut self, x: f32, y: f32) -> bool {
        self.cancel_pointer();
        self.pressed = self.press_target(x, y);
        if let Some(CenterPress::Action(id, index, ..)) = self.pressed.as_ref() {
            self.action_feedback.set_pressed(Some((*id, *index)));
        }
        if let Some(CenterPress::Body(id)) = self.pressed.as_ref() {
            self.dragging = Some(CardDragState {
                id: *id, start_x: x, start_y: y, last_x: x, velocity_x: 0., dragging_h: false,
            });
        }
        self.pressed.is_some()
    }

    pub fn on_pointer_up(&mut self, x: f32, y: f32, accent: Rgba) -> NotifEvent {
        let Some(pressed) = self.pressed.take() else { return NotifEvent::None };
        self.action_feedback.set_pressed(None);
        if !self.dragging.is_some_and(|d| d.dragging_h) && self.press_target(x, y).as_ref() != Some(&pressed) {
            self.cancel_pointer();
            return NotifEvent::None;
        }
        if let CenterPress::Action(id, index, ..) = pressed {
            return NotifEvent::Action { id, index };
        }
        if let CenterPress::Expand(id) = pressed {
            if let Some(item) = self.items.iter().find(|item| item.id == id && !item.dismissing) {
                let app = item.app.clone();
                let expanded = self.toggle_group(&app);
                return NotifEvent::GroupToggled { app, expanded };
            }
            return NotifEvent::None;
        }
        if let Some(d) = self.dragging.take() {
            if d.dragging_h {
                let dx = x - d.start_x;
                if dx > 86.0 || (dx > 38.0 && d.velocity_x > 340.0) {
                    if let Some(app) = self.dismiss(d.id, accent) {
                        return NotifEvent::Dismissed { id: d.id, app };
                    }
                } else if let Some(item) = self.items.iter_mut().find(|i| i.id == d.id) {
                    item.swipe_x.set_target(0.0);
                }
                return NotifEvent::None;
            } else {
                if (y - d.start_y).abs() <= 8. && (x - d.start_x).abs() <= 8.
                    && let Some(item) = self.items.iter().find(|i| i.id == d.id && !i.dismissing)
                {
                    return NotifEvent::Opened { id: d.id, app: item.app.clone(), title: item.title.clone() };
                }
                return NotifEvent::None;
            }
        }

        if !self.last_bounds.contains(x, y) {
            return NotifEvent::None;
        }

        // 2. Header DND toggle
        if self.last_dnd_rect.contains(x, y) {
            let on = self.toggle_dnd();
            return NotifEvent::DndToggled(on);
        }

        // 3. Header Clear All
        if self.last_clear_rect.contains(x, y) && self.active_count() > 0 {
            let n = self.clear_all();
            return NotifEvent::ClearedAll(n);
        }

        // 4. Sub-header Expand All / Collapse All groups
        if self.last_toggle_all_rect.contains(x, y) {
            let multi_apps: Vec<String> = self
                .build_app_groups()
                .into_iter()
                .filter(|g| g.active_count > 1)
                .map(|g| g.app)
                .collect();
            if !multi_apps.is_empty() {
                let any_collapsed = multi_apps.iter().any(|a| !self.expanded_groups.contains(a));
                for app in multi_apps {
                    if any_collapsed {
                        self.expanded_groups.insert(app);
                    } else {
                        self.expanded_groups.remove(&app);
                    }
                }
                return NotifEvent::GroupToggled {
                    app: "全部应用".to_string(),
                    expanded: any_collapsed,
                };
            }
        }

        // 5. Group header buttons ("收起" / "清空此组")
        let hdrs = self.group_header_rects.clone();
        for (app, collapse_r, clear_g_r) in hdrs {
            if collapse_r.contains(x, y) {
                self.toggle_group(&app);
                return NotifEvent::GroupToggled { app, expanded: false };
            }
            if clear_g_r.contains(x, y) {
                let n = self.dismiss_group(&app);
                return NotifEvent::ClearedGroup { app, count: n };
            }
        }

        // 6. Card close button (`×`)
        let action_rects = self.card_action_rects.clone();
        for (id, close_r, _, _) in action_rects {
            if close_r.contains(x, y) {
                if let Some(app) = self.dismiss(id, accent) {
                    return NotifEvent::Dismissed { id, app };
                }
            }
        }

        NotifEvent::None
    }

    pub fn on_wheel(&mut self, x: f32, y: f32, delta_dip: f32) -> bool {
        if self.last_list_rect.contains(x, y) {
            self.scroll.scroll_by(delta_dip);
            return true;
        }
        false
    }
}

#[cfg(any(test,windows))]
fn distinct_title<'a>(app: &str, title: &'a str) -> Option<&'a str> {
    let t = title.trim();
    (!t.is_empty() && t != app.trim()).then_some(t)
}

#[cfg(windows)]
fn body_layout(
    factory: &windows::Win32::Graphics::DirectWrite::IDWriteFactory,
    font: &windows::Win32::Graphics::DirectWrite::IDWriteTextFormat,
    body: &str,
    rect: RectF,
) -> windows::core::Result<Vec<(String, f32)>> {
    use windows::Win32::Graphics::DirectWrite::*;
    // DirectWrite 对显式换行不会自动在上一段末尾加省略号，先测实际行高。
    let mut chars = body.trim_end().chars();
    let mut sample: String = chars.by_ref().take(2048).collect();
    if chars.next().is_some() { sample.push('…'); }
    let wide: Vec<_> = sample.encode_utf16().collect();
    let mut metrics = DWRITE_TEXT_METRICS::default();
    let mut count = 0;
    let mut lines;
    unsafe {
        let layout = factory.CreateTextLayout(&wide, font, rect.w, 131072.)?;
        layout.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
        layout.GetMetrics(&mut metrics)?;
        lines = vec![DWRITE_LINE_METRICS::default(); metrics.lineCount as usize];
        layout.GetLineMetrics(Some(&mut lines), &mut count)?;
    }
    let mut output: Vec<(String, f32)> = Vec::new();
    let mut room = rect.h;
    let mut start = 0;
    for l in lines.iter().take(count as usize) {
        if room + 0.01 < l.height && let Some((last, _)) = output.last_mut() {
            if !last.ends_with('…') { last.push('…'); }
            break;
        }
        let end = (start + l.length as usize).min(wide.len());
        let mut text = String::from_utf16_lossy(&wide[start..end]);
        text.truncate(text.trim_end().len());
        output.push((text, l.height));
        room -= l.height;
        start = end;
    }
    Ok(output)
}

#[cfg(windows)]
impl crate::widgets::d2d::LumaCanvas {
    pub(super) fn notification_label(&self, text: &str, rect: RectF, style: TextStyle, color: Rgba) {
        let normalized = text.contains(['\r','\n']).then(|| text.split_whitespace().collect::<Vec<_>>().join(" "));
        let label = self.fit_label(normalized.as_deref().unwrap_or(text), rect.w, style);
        self.draw_text(&label, rect, style, color);
    }

    pub(super) fn draw_notification_body(&self, body: &str, rect: RectF, color: Rgba) {
        if body.is_empty() || rect.w <= 0. || rect.h < 15. || color.a <= 0.002 { return; }
        let Ok(lines) = body_layout(&self.dwrite, &self.fmt_caption, body, rect) else {
            self.notification_label(body, rect, TextStyle::Caption, color);
            return;
        };
        let mut y = rect.y;
        for (line, height) in lines {
            let area = RectF::new(rect.x, y, rect.w, height);
            if line.ends_with('…') {
                self.notification_label(&line, area, TextStyle::Caption, color);
            } else {
                self.draw_text(&line, area, TextStyle::Caption, color);
            }
            y += height;
        }
    }

    /// Renders the full physics-driven app-grouped `LumaNotificationCenter` inside `bounds`.
    pub fn draw_notification_center(
        &self,
        bounds: RectF,
        nc: &mut LumaNotificationCenter,
        cursor: Option<(f32, f32)>,
        palette: &LumaPalette,
        radius: f32,
        alpha: f32,
    ) {
        self.draw_notification_center_with_ink(bounds, nc, cursor, palette, radius, alpha, None);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_notification_center_with_ink(
        &self,
        bounds: RectF,
        nc: &mut LumaNotificationCenter,
        cursor: Option<(f32, f32)>,
        palette: &LumaPalette,
        radius: f32,
        alpha: f32,
        ink: Option<&crate::RipplePool>,
    ) {
        self.draw_notification_center_with_images(bounds, nc, cursor, palette, radius, alpha, ink, &|_| None);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_notification_center_with_images(
        &self,
        bounds: RectF,
        nc: &mut LumaNotificationCenter,
        cursor: Option<(f32, f32)>,
        palette: &LumaPalette,
        radius: f32,
        alpha: f32,
        ink: Option<&crate::RipplePool>,
        bitmap: &dyn Fn(u64) -> Option<windows::Win32::Graphics::Direct2D::ID2D1Bitmap1>,
    ) {
        if alpha <= 0.01 || bounds.w < 120.0 || bounds.h < 140.0 {
            return;
        }
        nc.last_bounds = bounds;
        nc.last_radius = radius;
        nc.group_header_rects.clear();
        nc.card_action_rects.clear();
        nc.last_toggle_all_rect = RectF::default();
        for item in &mut nc.items {
            item.last_rect = RectF::default();
        }

        // 勿扰状态跟随当前强调色。
        let dnd_t = nc.dnd_tint.value.clamp(0.0, 1.0);
        let dnd_wash = palette.accent;
        let panel_bg = palette
            .sidebar_bg
            .lerp(palette.sidebar_bg.lerp(dnd_wash, 0.10), dnd_t)
            .mul_alpha(alpha);
        self.fill_rounded(bounds, radius, panel_bg);
        if let Some(pool) = ink {
            self.draw_ink_layer(pool, palette, alpha, crate::RippleLayer::Base);
        }
        let border_col = palette
            .card_border
            .lerp(dnd_wash.with_alpha(0.45), dnd_t)
            .mul_alpha(alpha);
        self.stroke_rounded(bounds, radius, 1.0, border_col);

        self.draw_line(
            bounds.x + radius,
            bounds.y + 1.0,
            bounds.right() - radius,
            bounds.y + 1.0,
            1.0,
            Rgba::new(1.0, 1.0, 1.0, if palette.is_dark { 0.14 } else { 0.65 } * alpha),
        );

        let pad = 14.0;
        let hdr_y = bounds.y + 12.0;

        // 2. Header: Animated pendulum bell / DND crescent moon + Title + Elastic Total Count Badge
        let icon_cx = bounds.x + pad + 11.0;
        let icon_cy = hdr_y + 13.0;
        if dnd_t > 0.04 {
            crate::icons::d2d::draw_focus_moon_icon(
                self,
                icon_cx,
                icon_cy,
                16.0,
                dnd_t,
                dnd_wash.mul_alpha(alpha * dnd_t),
                palette.text_secondary.mul_alpha(alpha * dnd_t),
            );
        }
        if dnd_t < 0.96 {
            let bell_a = alpha * (1.0 - dnd_t);
            let ang = nc.bell_swing.value.clamp(-0.55, 0.55);
            let swing_dx = ang.sin() * 6.0;
            let bell_col = palette.accent.mul_alpha(bell_a);
            let dome = RectF::new(icon_cx - 6.0 + swing_dx * 0.45, icon_cy - 6.5, 12.0, 10.5);
            self.fill_rounded(dome, 5.5, bell_col.mul_alpha(0.24));
            self.stroke_rounded(dome, 5.5, 1.6, bell_col);
            self.draw_line(
                icon_cx - 7.5 + swing_dx * 0.7,
                icon_cy + 4.2,
                icon_cx + 7.5 + swing_dx * 0.7,
                icon_cy + 4.2,
                1.6,
                bell_col,
            );
            let clap = RectF::new(icon_cx - 2.0 + swing_dx * 1.15, icon_cy + 5.2, 4.0, 3.2);
            self.fill_rounded(clap, 1.6, bell_col);
        }

        self.draw_text(
            "通知中心",
            RectF::new(bounds.x + pad + 26.0, hdr_y + 2.0, 84.0, 22.0),
            TextStyle::Heading,
            palette.text_primary.mul_alpha(alpha),
        );

        let active_cnt = nc.active_count();
        if active_cnt > 0 {
            let sc = nc.badge_scale.value.clamp(0.75, 1.45);
            let bw = 24.0 * sc;
            let bh = 18.0 * sc;
            let bcx = bounds.x + pad + 114.0;
            let bcy = hdr_y + 13.0;
            let br = RectF::new(bcx - bw * 0.5, bcy - bh * 0.5, bw, bh);
            self.fill_rounded(br, bh * 0.5, palette.accent.with_alpha(0.20 * alpha));
            self.stroke_rounded(br, bh * 0.5, 1.0, palette.accent.with_alpha(0.65 * alpha));
            self.draw_text_centered(
                &active_cnt.to_string(),
                br,
                TextStyle::Badge,
                palette.accent.mul_alpha(alpha),
            );
        }

        // Header right controls: Clear All + DND Q-bounce Toggle
        let dnd_sw_r = RectF::new(bounds.right() - pad - 42.0, hdr_y + 2.0, 42.0, 22.0);
        let dnd_lbl_r = RectF::new(dnd_sw_r.x - 34.0, hdr_y + 4.0, 30.0, 18.0);
        nc.last_dnd_rect = RectF::new(dnd_lbl_r.x - 4.0, hdr_y, 80.0, 26.0);
        self.draw_text(
            "勿扰",
            dnd_lbl_r,
            TextStyle::Caption,
            if nc.dnd { dnd_wash } else { palette.text_secondary }.mul_alpha(alpha),
        );
        let dnd_hov = if cursor.map(|(cx, cy)| nc.last_dnd_rect.contains(cx, cy)).unwrap_or(false) {
            1.0
        } else {
            0.0
        };
        self.draw_toggle(
            dnd_sw_r,
            palette,
            nc.dnd_toggle.value(),
            nc.dnd_toggle.stretch(),
            dnd_hov,
            alpha,
        );

        let clear_r = RectF::new(dnd_lbl_r.x - 74.0, hdr_y + 1.0, 66.0, 24.0);
        nc.last_clear_rect = if active_cnt > 0 { clear_r } else { RectF::default() };
        if active_cnt > 0 {
            let ch = nc.clear_hover.value.clamp(0.0, 1.0);
            let cbg = palette
                .card_bg
                .lerp(palette.danger.with_alpha(0.18), ch)
                .mul_alpha(alpha);
            let cbd = palette
                .card_border
                .lerp(palette.danger.with_alpha(0.55), ch)
                .mul_alpha(alpha);
            let cfg = palette
                .text_secondary
                .lerp(palette.danger, ch)
                .mul_alpha(alpha);
            self.fill_rounded(clear_r, 7.0, cbg);
            self.stroke_rounded(clear_r, 7.0, 1.0, cbd);
            self.draw_text_centered("全部清除", clear_r, TextStyle::Badge, cfg);
        }

        // 3. Clean App-Group Summary Bar (replaces useless Read/Unread tabs!)
        let sub_y = hdr_y + 32.0;
        let groups = nc.build_app_groups();
        let app_cnt = groups.iter().filter(|g| g.active_count > 0).count();
        let has_multi = groups.iter().any(|g| g.active_count > 1);
        let any_collapsed = groups.iter().any(|g| g.active_count > 1 && !g.expanded);

        self.draw_text(
            &if active_cnt > 0 {
                format!("按应用分组 · {app_cnt} 个应用 · 右键卡片可快捷操作")
            } else {
                "按应用分组 · 暂无通知".to_string()
            },
            RectF::new(bounds.x + pad, sub_y + 2.0, bounds.w - pad * 2.0 - 82.0, 18.0),
            TextStyle::Caption,
            palette.text_muted.mul_alpha(alpha),
        );

        if has_multi {
            let ta_r = RectF::new(bounds.right() - pad - 76.0, sub_y, 76.0, 20.0);
            nc.last_toggle_all_rect = ta_r;
            let thov = cursor.map(|(cx, cy)| ta_r.contains(cx, cy)).unwrap_or(false);
            self.fill_rounded(
                ta_r,
                6.0,
                palette
                    .card_bg
                    .lerp(palette.accent.with_alpha(0.18), if thov { 1.0 } else { 0.0 })
                    .mul_alpha(alpha),
            );
            self.stroke_rounded(ta_r, 6.0, 0.8, palette.card_border.mul_alpha(alpha));
            self.draw_text_centered(
                if any_collapsed { "全部展开" } else { "全部折叠" },
                ta_r,
                TextStyle::Badge,
                palette.text_secondary.mul_alpha(alpha),
            );
        }

        self.draw_line(
            bounds.x + pad,
            sub_y + 25.0,
            bounds.right() - pad,
            sub_y + 25.0,
            1.0,
            palette.card_border.mul_alpha(alpha * 0.65),
        );

        // 4. Scrollable App-Grouped Notification Viewport
        let list_y = sub_y + 30.0;
        let list_rect = RectF::new(
            bounds.x + 4.0,
            list_y,
            bounds.w - 8.0,
            (bounds.bottom() - list_y - 10.0).max(60.0),
        );
        nc.last_list_rect = list_rect;
        self.push_clip(list_rect);

        let sy = nc.scroll.offset();

        // Empty state with serene floating halo
        let empty_a = nc.empty_spring.value.clamp(0.0, 1.0) * alpha;
        if empty_a > 0.02 {
            let bob = (nc.elapsed * 2.1).sin() * 4.5;
            let cx = list_rect.x + list_rect.w * 0.5;
            let cy = list_rect.y + list_rect.h * 0.44 + bob;
            let halo_pulse = 0.5 + 0.5 * (nc.elapsed * 2.6).sin();
            let halo_r = 28.0 + halo_pulse * 8.0;
            let halo_col = palette.accent;
            self.fill_rounded(
                RectF::new(cx - halo_r, cy - halo_r, halo_r * 2.0, halo_r * 2.0),
                halo_r,
                halo_col.with_alpha((0.06 + halo_pulse * 0.05) * empty_a),
            );
            self.stroke_rounded(
                RectF::new(cx - 22.0, cy - 22.0, 44.0, 44.0),
                22.0,
                1.2,
                halo_col.with_alpha(0.32 * empty_a),
            );
            if nc.dnd {
                crate::icons::d2d::draw_focus_moon_icon(
                    self,
                    cx,
                    cy,
                    20.0,
                    1.0,
                    dnd_wash.mul_alpha(empty_a),
                    palette.text_muted.mul_alpha(empty_a),
                );
            } else {
                self.draw_line(cx - 7.0, cy + 0.5, cx - 2.0, cy + 5.5, 2.2, palette.accent.mul_alpha(empty_a));
                self.draw_line(cx - 2.0, cy + 5.5, cx + 8.0, cy - 5.5, 2.2, palette.accent.mul_alpha(empty_a));
            }
            let title = if nc.dnd { "勿扰模式已开启" } else { "暂无新通知" };
            let sub = if nc.dnd {
                "专注期间新消息将静默归档"
            } else {
                "有新的系统或应用通知时会显示在这里"
            };
            self.draw_text_centered(
                title,
                RectF::new(list_rect.x + 16.0, cy + 32.0, list_rect.w - 32.0, 22.0),
                TextStyle::BodyBold,
                palette.text_primary.mul_alpha(empty_a),
            );
            self.draw_text_centered(
                sub,
                RectF::new(list_rect.x + 16.0, cy + 54.0, list_rect.w - 32.0, 18.0),
                TextStyle::Caption,
                palette.text_secondary.mul_alpha(empty_a),
            );
        }

        let card_x = bounds.x + pad;
        let card_w = bounds.w - pad * 2.0;

        for g in groups {
            // Unified in-place App Group Container when expanded!
            if g.expanded && g.active_count > 1 {
                if let (Some(&first_i), Some(&last_i)) = (g.indices.first(), g.indices.last()) {
                    let top_y = list_rect.y + nc.items[first_i].y_spring.value - sy - 28.0;
                    let bot_y = list_rect.y + nc.items[last_i].y_spring.value - sy + nc.items[last_i].height_spring.value.max(0.0) + 6.0;
                    if bot_y >= list_rect.y - 20.0 && top_y <= list_rect.bottom() + 20.0 {
                        let frame_r = RectF::new(card_x - 4.0, top_y, card_w + 8.0, (bot_y - top_y).max(36.0));
                        self.fill_rounded(frame_r, radius, palette.window_bg.mul_alpha(alpha * 0.45));
                        self.stroke_rounded(frame_r, radius, 0.9, palette.card_border.mul_alpha(alpha * 0.72));

                        let hdr_y = top_y + 4.0;
                        self.notification_label(
                            &format!("{} · {} 条通知", g.app, g.active_count),
                            RectF::new(card_x + 4.0, hdr_y + 1.0, card_w - 134.0, 18.0),
                            TextStyle::Caption,
                            palette.text_secondary.mul_alpha(alpha),
                        );
                        let clr_g_r = RectF::new(card_x + card_w - 118.0, hdr_y, 56.0, 20.0);
                        let col_r = RectF::new(card_x + card_w - 56.0, hdr_y, 56.0, 20.0);
                        let chov = cursor.map(|(cx, cy)| clr_g_r.contains(cx, cy)).unwrap_or(false);
                        let fhov = cursor.map(|(cx, cy)| col_r.contains(cx, cy)).unwrap_or(false);
                        self.fill_rounded(
                            clr_g_r,
                            6.0,
                            palette
                                .card_bg
                                .lerp(palette.danger.with_alpha(0.20), if chov { 1.0 } else { 0.0 })
                                .mul_alpha(alpha),
                        );
                        self.draw_text_centered(
                            "清空",
                            clr_g_r,
                            TextStyle::Badge,
                            if chov { palette.danger } else { palette.text_muted }.mul_alpha(alpha),
                        );
                        self.fill_rounded(
                            col_r,
                            6.0,
                            palette
                                .card_bg
                                .lerp(palette.accent.with_alpha(0.22), if fhov { 1.0 } else { 0.0 })
                                .mul_alpha(alpha),
                        );
                        self.stroke_rounded(col_r, 6.0, 0.8, palette.card_border.mul_alpha(alpha));
                        self.draw_text_centered("收起", col_r, TextStyle::Badge, palette.text_primary.mul_alpha(alpha));
                        nc.group_header_rects.push((g.app.clone(), col_r, clr_g_r));
                    }
                }
            }

            let mut first_active_drawn = false;
            for &idx in &g.indices {
                let is_tucked = !g.expanded && g.active_count > 1 && !nc.items[idx].dismissing && first_active_drawn;
                if !nc.items[idx].dismissing && !first_active_drawn {
                    first_active_drawn = true;
                }
                if is_tucked {
                    continue;
                }

                let stack_count = if !g.expanded && g.active_count > 1 && !nc.items[idx].dismissing {
                    g.active_count
                } else {
                    1
                };
                let is_being_dragged = nc
                    .dragging
                    .map(|d| d.id == nc.items[idx].id && d.dragging_h)
                    .unwrap_or(false);

                let item = &mut nc.items[idx];
                let card_y = list_rect.y + item.y_spring.value - sy;
                let card_h_raw = item.height_spring.value.max(0.0);
                if card_h_raw < 2.0 {
                    continue;
                }
                let stack_peek = if stack_count >= 3 {
                    14.0
                } else if stack_count == 2 {
                    8.0
                } else {
                    0.0
                };
                let card_h = (card_h_raw - stack_peek).max(20.0);
                if card_y + card_h_raw < list_rect.y - 20.0 || card_y > list_rect.bottom() + 20.0 {
                    continue;
                }

                let enter_t = item.enter_spring.value.clamp(0.0, 1.15);
                let enter_dx = item.enter_x.value;
                let swipe_dx = item.swipe_x.value;
                // CRITICAL FIX: While actively holding & dragging, NEVER fade to 0! Keep >= 0.58 opacity until released!
                let swipe_fade = if is_being_dragged {
                    (1.0 - (swipe_dx.abs() / 560.0)).max(0.58)
                } else if item.dismissing {
                    (1.0 - (swipe_dx.abs() / 260.0)).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                let ca = (enter_t.min(1.0) * swipe_fade * alpha).clamp(0.0, 1.0);
                if ca <= 0.01 {
                    continue;
                }

                let hov_t = item.hover_spring.value.clamp(0.0, 1.0);
                let tone_col = item.tone.accent(palette.accent);
                let strip_col = match item.tone {
                    NotifTone::Info => palette.text_muted.with_alpha(0.55),
                    _ => tone_col,
                };
                let card_rad = (radius - 1.0).max(8.0);

                // Subtle frosted glass depth-peek cards (6px gradual fade + hairline border, no solid stepped slabs)
                let glass_base = if palette.is_dark {
                    Rgba::from_u8(255, 255, 255, 14)
                } else {
                    palette.card_bg.with_alpha(0.65)
                };
                if stack_count >= 3 && swipe_dx.abs() < 40.0 {
                    let back2 = RectF::new(card_x + enter_dx * 0.5 + 12.0, card_y + card_h - 6.0, card_w - 24.0, 14.0);
                    self.fill_rounded(back2, card_rad - 2.0, glass_base.mul_alpha(ca * 0.45));
                    self.stroke_rounded(back2, card_rad - 2.0, 0.75, palette.card_border.mul_alpha(ca * 0.30));
                }
                if stack_count >= 2 && swipe_dx.abs() < 60.0 {
                    let back1 = RectF::new(card_x + enter_dx * 0.75 + 6.0, card_y + card_h - 8.0, card_w - 12.0, 14.0);
                    self.fill_rounded(back1, card_rad - 1.0, glass_base.mul_alpha(ca * 0.72));
                    self.stroke_rounded(back1, card_rad - 1.0, 0.75, palette.card_border.mul_alpha(ca * 0.45));
                }

                // CRITICAL FIX: Red delete reveal slot ONLY appears during active user drag (`is_being_dragged`), NEVER on entrance!
                if is_being_dragged && swipe_dx > 8.0 && !item.dismissing {
                    let reveal_t = ((swipe_dx - 8.0) / 84.0).clamp(0.0, 1.0);
                    let slot_r = RectF::new(card_x, card_y, card_w, card_h);
                    self.fill_rounded(slot_r, card_rad, palette.danger.with_alpha((0.12 + 0.24 * reveal_t) * alpha));
                    self.stroke_rounded(slot_r, card_rad, 1.0, palette.danger.with_alpha(0.55 * reveal_t * alpha));
                    let hint = if swipe_dx > 86.0 { "松开消除" } else { "右滑消除 →" };
                    self.draw_text(
                        hint,
                        RectF::new(card_x + 14.0, card_y + card_h * 0.5 - 9.0, 96.0, 18.0),
                        TextStyle::Badge,
                        palette.danger.mul_alpha((0.5 + 0.5 * reveal_t) * alpha),
                    );
                }

                let scale_inset = (1.0 - enter_t.min(1.0)) * 8.0;
                let lift_dy = -hov_t * 1.5;
                let cr = RectF::new(
                    card_x + enter_dx + swipe_dx + scale_inset,
                    card_y + lift_dy + scale_inset * 0.35,
                    (card_w - scale_inset * 2.0).max(40.0),
                    card_h,
                );
                item.last_rect = cr;

                // Frosted glass card surface + delicate top rim + proximity reveal + tone hover border
                let base_glass_alpha = if palette.is_dark { 0.72 } else { 0.86 };
                let cbg = palette
                    .card_bg
                    .lerp(palette.card_hover, hov_t * 0.90)
                    .mul_alpha(ca * (base_glass_alpha + 0.14 * hov_t));
                let cbd = palette
                    .card_border
                    .mul_alpha(0.65)
                    .lerp(tone_col.with_alpha(0.68), hov_t * 0.72)
                    .mul_alpha(ca);
                self.fill_rounded(cr, card_rad, cbg);
                // Delicate top specular highlight rim (matches luma-ui flyout glass language)
                let rim_col = if palette.is_dark {
                    Rgba::new(1.0, 1.0, 1.0, (0.055 + 0.04 * hov_t) * ca)
                } else {
                    Rgba::new(1.0, 1.0, 1.0, (0.35 + 0.15 * hov_t) * ca)
                };
                self.draw_line(
                    cr.x + card_rad,
                    cr.y + 0.75,
                    cr.right() - card_rad,
                    cr.y + 0.75,
                    0.75,
                    rim_col,
                );
                self.stroke_rounded(cr, card_rad, 0.85, cbd);
                self.draw_proximity_reveal(cr, card_rad, palette, ca, false);

                // Slim proportional left status bar (2.0 DIP wide, neutral for Info, vivid for semantic tones)
                let bar_h = (cr.h - 28.0).max(14.0);
                let bar_r = RectF::new(cr.x + 4.5, cr.y + (cr.h - bar_h) * 0.5, 2.0, bar_h);
                self.fill_rounded(bar_r, 1.0, strip_col.mul_alpha(ca * (0.62 + 0.38 * hov_t)));

                // App icon badge
                let badge_r = RectF::new(cr.x + 14.0, cr.y + 12.0, 28.0, 28.0);
                self.fill_rounded(badge_r, 8.0, tone_col.with_alpha(0.18 * ca));
                self.stroke_rounded(badge_r, 8.0, 1.0, tone_col.with_alpha(0.45 * ca));
                self.draw_text_centered(&item.app_badge, badge_r, TextStyle::BodyBold, tone_col.mul_alpha(ca));

                let tx = badge_r.right() + 10.0;
                let tw = (cr.right() - tx - 14.0).max(0.0);
                let mut expand_button = RectF::default();
                let meta_right = cr.right() - 32.;
                let meta_max = (meta_right - tx).max(0.) * 0.58;
                let meta_left = if stack_count > 1 {
                    let label = format!("共 {stack_count} 条 · 展开");
                    let width = (self.measure_text_width(&label, TextStyle::Caption).ceil() + 12.).min(meta_max);
                    let r = RectF::new(meta_right - width, cr.y + 6., width, 21.);
                    expand_button = r;
                    if cursor.is_some_and(|(x,y)| r.contains(x,y)) {
                        self.fill_rounded(r, 5., palette.text_primary.with_alpha(0.055 * ca * hov_t));
                    }
                    let label = self.fit_label(&label, (width - 6.).max(0.), TextStyle::Caption);
                    self.draw_text_centered(&label, r, TextStyle::Caption, palette.text_muted.mul_alpha(ca));
                    r.x
                } else {
                    let time = if item.expanded { "未打开" } else { &item.time_label };
                    let width = self.measure_text_width(time, TextStyle::Caption).ceil().min(meta_max);
                    self.notification_label(time, RectF::new(meta_right - width, cr.y + 9., width, 16.),
                        TextStyle::Caption, palette.text_muted.mul_alpha(ca));
                    meta_right - width
                };
                self.notification_label(&item.app, RectF::new(tx, cr.y + 9., (meta_left - tx - 6.).max(0.), 16.),
                    TextStyle::Caption, tone_col.lerp(palette.text_secondary, 0.35).mul_alpha(ca));

                // Hover-revealed close button (`×`)
                let close_r = RectF::new(cr.right() - 28.0, cr.y + 7.0, 20.0, 20.0);
                if hov_t > 0.08 {
                    let close_hov = cursor.map(|(cx, cy)| close_r.contains(cx, cy)).unwrap_or(false);
                    self.fill_rounded(
                        close_r,
                        6.0,
                        if close_hov {
                            palette.danger.with_alpha(0.26 * ca * hov_t)
                        } else {
                            palette.card_bg.mul_alpha(ca * hov_t * 0.85)
                        },
                    );
                    self.draw_close_icon(
                        close_r.x + close_r.w * 0.5,
                        close_r.y + close_r.h * 0.5,
                        4.2,
                        if close_hov { palette.danger } else { palette.text_secondary }.mul_alpha(ca * hov_t),
                    );
                }

                let title = distinct_title(&item.app, &item.title);
                if let Some(text) = title {
                    self.notification_label(text, RectF::new(tx, cr.y + 25., tw, 19.),
                        TextStyle::BodyBold, palette.text_primary.mul_alpha(ca));
                }
                let content_h = cr.h - banner::extra_height(item.actions.len(), item.thumbnail_key.is_some());
                let body_top = if title.is_some() { 45. } else { 26. };
                let body_end = if item.progress.is_some() { 63. } else { content_h - 8. };
                self.draw_notification_body(&item.body, RectF::new(tx, cr.y + body_top, tw, body_end - body_top),
                    palette.text_secondary.mul_alpha(ca));

                // Live animated progress bar with sweeping specular shimmer
                if let Some(prog) = item.progress {
                    let pr = RectF::new(tx, cr.y + 67.0, tw - 42.0, 6.0);
                    self.fill_rounded(pr, 3.0, palette.card_bg.mul_alpha(ca));
                    let fw = (pr.w * prog.clamp(0.02, 1.0)).max(6.0);
                    let fill_r = RectF::new(pr.x, pr.y, fw, pr.h);
                    self.fill_rounded(fill_r, 3.0, tone_col.mul_alpha(ca));
                    let shimmer_phase = (nc.elapsed * 0.85) % 1.4;
                    let sx = fill_r.x + shimmer_phase * fill_r.w - 18.0;
                    let sr = RectF::new(
                        sx.clamp(fill_r.x, fill_r.right()),
                        fill_r.y,
                        20.0_f32.min((fill_r.right() - sx).max(0.0)),
                        fill_r.h,
                    );
                    if sr.w > 2.0 {
                        self.fill_rounded(sr, 3.0, Rgba::new(1.0, 1.0, 1.0, 0.45 * ca));
                    }
                    self.draw_text(
                        &format!("{:.0}%", prog * 100.0),
                        RectF::new(pr.right() + 6.0, cr.y + 62.0, 36.0, 16.0),
                        TextStyle::Badge,
                        tone_col.mul_alpha(ca),
                    );
                }

                if LumaNotificationCenter::content_fits(item) {
                    if let Some(key) = item.thumbnail_key {
                        banner::draw_thumbnail(self, cr, item.actions.len(), bitmap(key).as_ref(), palette, ca);
                    }
                    let buttons = banner::action_rects(cr, item.actions.len());
                    banner::draw_actions(self, buttons, &item.actions, palette, ca, |index| {
                        let key = (item.id, index);
                        (nc.action_feedback.hover_amount(key), nc.action_feedback.press_amount(key))
                    });
                }
                if !item.dismissing {
                    nc.card_action_rects.push((
                        item.id,
                        if hov_t > 0.08 { close_r } else { RectF::default() },
                        expand_button,
                        RectF::default(),
                    ));
                }
            }
        }

        self.draw_particles(&nc.particles);
        if let Some(pool) = ink {
            self.draw_ink_layer(pool, palette, alpha, crate::RippleLayer::Top);
        }
        self.pop_clip();
        if let Some(pool) = ink {
            self.draw_ink_layer(pool, palette, alpha, crate::RippleLayer::Overlay);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_notification_title_frees_a_line() {
        assert_eq!(distinct_title("Antigravity", "Antigravity "), None);
        assert_eq!(distinct_title("A", ""), None);
        assert_eq!(distinct_title("A", "a"), Some("a"));
        assert_eq!(distinct_title("A", "A · 进度"), Some("A · 进度"));
    }

    #[cfg(windows)]
    #[test]
    fn notification_body_trims_last_visible_line_only() -> windows::core::Result<()> {
        use windows::Win32::Graphics::DirectWrite::*;
        use windows::core::w;
        let factory: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        let font = unsafe { factory.CreateTextFormat(w!("Microsoft YaHei UI"), None,
            DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, 11.5, w!("zh-CN"))? };
        for (text, truncated) in [("第一行\n第二行", false), ("第一行\n第二行\n第三行", true),
            ("清单 193\nAnd Continue with a long notification beyond the available width", true)] {
            let lines = body_layout(&factory, &font, text, RectF::new(0., 0., 110., 38.))?;
            assert_eq!(lines.len(), 2);
            assert!(!lines[0].0.ends_with('…'));
            assert_eq!(lines[1].0.ends_with('…'), truncated);
            assert!(lines.iter().map(|line| line.1).sum::<f32>() <= 38.);
        }
        Ok(())
    }

    #[test]
    fn notification_progress_follows_accent_but_alerts_preserve_their_color() {
        let violet = Rgba::from_u8(135, 83, 214, 255);
        let amber = Rgba::from_u8(212, 151, 32, 255);
        for tone in [NotifTone::Info, NotifTone::Progress] {
            assert_eq!(tone.accent(violet), violet);
            assert_eq!(tone.accent(amber), amber);
        }
        for tone in [NotifTone::Success, NotifTone::Urgent, NotifTone::Warning, NotifTone::Message] {
            assert_eq!(tone.accent(violet), tone.accent(amber));
        }
    }

    #[test]
    fn app_grouping_keeps_each_app_together_in_place() {
        let mut nc = LumaNotificationCenter::new_with_demo_data();
        assert_eq!(nc.active_count(), 7);
        let groups = nc.build_app_groups();
        assert_eq!(groups.len(), 4);
        assert_eq!(groups[0].app, "微信");
        assert_eq!(groups[0].active_count, 3);
        assert!(!groups[0].expanded);
        assert_eq!(groups[1].app, "Luma Files");
        assert_eq!(groups[1].active_count, 2);

        // Expand WeChat in place -> order of groups stays identical!
        assert!(nc.toggle_group("微信"));
        let groups2 = nc.build_app_groups();
        assert_eq!(groups2[0].app, "微信");
        assert!(groups2[0].expanded);
        assert_eq!(groups2[1].app, "Luma Files");
    }

    #[test]
    fn entrance_never_modifies_swipe_x_and_clear_all_prunes() {
        let mut nc = LumaNotificationCenter::new_empty();
        let accent = Rgba::from_u8(96, 165, 250, 255);
        let id = nc.push_notification("测试", "测", "新消息", "内容", NotifTone::Urgent, Some("查看"), None);
        assert_eq!(nc.items[0].swipe_x.value, 0.0);
        assert!(nc.items[0].enter_x.value > 20.0);

        nc.replay_entrance();
        assert_eq!(nc.items[0].swipe_x.value, 0.0);

        assert_eq!(nc.clear_all(), 1);
        for _ in 0..90 {
            nc.tick(0.016, accent);
        }
        assert!(nc.items.iter().all(|i| i.id != id));
    }

    #[test]
    fn dnd_and_group_dismiss_work() {
        let mut nc = LumaNotificationCenter::new_with_demo_data();
        assert!(nc.toggle_dnd());
        assert!(nc.dnd);
        let cleared = nc.dismiss_group("微信");
        assert_eq!(cleared, 3);
        assert_eq!(nc.active_count(), 4);
    }

    #[test]
    fn notification_action_buttons_pair_by_card_index_and_content() {
        let mut nc = LumaNotificationCenter::new_empty();
        let accent = Rgba::from_u8(10, 90, 210, 255);
        nc.last_bounds = RectF::new(0., 0., 380., 600.);
        nc.last_list_rect = RectF::new(0., 80., 380., 510.);
        let (id, _) = nc.upsert_notification(1, "截图", "图", "已截图", "", "", NotifTone::Info, None, None);
        let item = &mut nc.items[0];
        assert_eq!(LumaNotificationCenter::target_card_height(item, 1), 78.);
        item.actions = vec!["编辑".into(), "另存为".into()];
        item.thumbnail_key = Some(19);
        let h = LumaNotificationCenter::target_card_height(item, 1);
        assert_eq!(h, 234.);
        assert_eq!(LumaNotificationCenter::target_card_height(item, 2), h + 8.);
        item.last_rect = RectF::new(10., 100., 360., h);
        let buttons = banner::action_rects(item.last_rect, 2);
        let y = buttons[0].y + 15.;
        for (index, button) in buttons.into_iter().enumerate() {
            let x = button.x + 20.;
            assert_eq!(nc.press_surface(x, y).unwrap().1.w, button.w);
            assert!(nc.on_pointer_down(x, y));
            assert!(!nc.is_dragging());
            assert_eq!(nc.on_pointer_up(x, y, accent), NotifEvent::Action { id, index });
            assert_eq!(nc.active_count(), 1);
        }
        nc.on_pointer_down(80., y);
        assert_eq!(nc.on_pointer_up(260., y, accent), NotifEvent::None);
        nc.on_pointer_down(80., y);
        nc.items[0].thumbnail_key = Some(20);
        assert_eq!(nc.on_pointer_up(80., y, accent), NotifEvent::None);
        nc.on_pointer_down(80., y);
        nc.items[0].actions[0] = "查看".into();
        assert_eq!(nc.on_pointer_up(80., y, accent), NotifEvent::None);
        nc.on_pointer_down(80., 200.);
        assert!(matches!(nc.on_pointer_up(80., 200., accent), NotifEvent::Opened { id: opened, .. } if opened == id));
        nc.on_pointer_down(80., y);
        nc.upsert_notification(1, "截图", "图", "另一张截图", "", "", NotifTone::Info, None, None);
        assert_eq!(nc.on_pointer_up(80., y, accent), NotifEvent::None);
        assert!(nc.items[0].actions.is_empty() && nc.items[0].thumbnail_key.is_none());
        nc.last_list_rect.h = y - nc.last_list_rect.y - 1.;
        assert!(!nc.on_pointer_down(80., y));
    }

    #[test]
    fn notification_body_close_and_expand_are_independent_paired_actions() {
        let mut nc = LumaNotificationCenter::new_empty();
        let accent = Rgba::from_u8(10, 90, 210, 255);
        nc.last_bounds = RectF::new(0., 0., 380., 600.);
        nc.last_list_rect = RectF::new(0., 80., 380., 510.);
        let _ = nc.upsert_notification(1, "Mail", "M", "First", "A", "", NotifTone::Info, None, None);
        let (id, _) = nc.upsert_notification(2, "Mail", "M", "Second", "B", "", NotifTone::Info, None, None);
        nc.items.iter_mut().find(|i| i.id == id).unwrap().last_rect = RectF::new(10., 100., 360., 82.);
        nc.card_action_rects.push((id, RectF::new(330., 110., 22., 22.), RectF::new(240., 110., 70., 18.), RectF::default()));
        assert_eq!(nc.press_surface(340., 120.).unwrap().1.w, 22.);
        assert_eq!(nc.press_surface(250., 120.).unwrap().1.w, 70.);
        assert_eq!(nc.press_surface(100., 150.).unwrap().1.w, 360.);
        assert!(nc.press_surface(100., 190.).is_none());
        assert_eq!(nc.on_pointer_up(340., 120., accent), NotifEvent::None);
        nc.on_pointer_down(340., 120.);
        assert_eq!(nc.on_pointer_up(100., 150., accent), NotifEvent::None);
        nc.on_pointer_down(100., 150.);
        assert_eq!(nc.on_pointer_up(340., 120., accent), NotifEvent::None);
        nc.on_pointer_down(100., 150.);
        nc.cancel_pointer();
        assert_eq!(nc.on_pointer_up(100., 150., accent), NotifEvent::None);
        nc.on_pointer_down(100., 150.);
        assert!(matches!(nc.on_pointer_up(100., 150., accent), NotifEvent::Opened { id: opened, .. } if opened == id));
        nc.show_details(id);
        assert!(nc.items.iter().any(|i| i.id == id && i.expanded && !i.dismissing));
        nc.on_pointer_down(250., 120.);
        assert!(matches!(nc.on_pointer_up(250., 120., accent), NotifEvent::GroupToggled { expanded: true, .. }));
        assert_eq!(nc.active_count(), 2);
        nc.on_pointer_down(340., 120.);
        assert!(matches!(nc.on_pointer_up(340., 120., accent), NotifEvent::Dismissed { id: closed, .. } if closed == id));
        assert_eq!(nc.active_count(), 1);
    }

    #[test]
    fn upsert_notification_updates_in_place_without_duplicating_cards() {
        let mut nc = LumaNotificationCenter::new_empty();
        let (id1, is_new1) = nc.upsert_notification(
            9001,
            "VS Code",
            "V",
            "Build",
            "Progress 20%",
            "刚刚",
            NotifTone::Info,
            None,
            None,
        );
        assert!(is_new1);
        assert_eq!(nc.active_count(), 1);

        let (_id2, is_new2) = nc.upsert_notification(
            9002,
            "微信",
            "微",
            "Alice",
            "Hi",
            "刚刚",
            NotifTone::Message,
            None,
            None,
        );
        assert!(is_new2);
        assert_eq!(nc.active_count(), 2);

        // Updating identity 9001 must NOT create a 3rd card, must update body in place and promote to top
        let (id1_again, is_new_again) = nc.upsert_notification(
            9001,
            "VS Code",
            "V",
            "Build",
            "Progress 100%",
            "刚刚",
            NotifTone::Success,
            None,
            None,
        );
        assert!(!is_new_again);
        assert_eq!(id1_again, id1);
        assert_eq!(nc.active_count(), 2);
        assert_eq!(nc.items[0].id, id1);
        assert_eq!(nc.items[0].body, "Progress 100%");
    }

}

//! 独立文件菜单的快捷栏、滚动列表、标记和级联菜单。
use crate::{
    ClickEffectStyle, RectF, RippleLayer, ScrollBar, ScrollMetrics, icons::LumaIcon,
    menu::LumaMenuVisualTokens, scrollbar::SCROLLBAR_HIT, theme::Rgba,
};
pub use shell_core::anim::PopupOriginAnim;

pub const GAP: f32 = 6.;
const WIDTH: f32 = 282.;
const QUICK: [(LumaIcon, &str); 4] = [
    (LumaIcon::Cut, "剪切"),
    (LumaIcon::Copy, "复制"),
    (LumaIcon::Rename, "重命名"),
    (LumaIcon::Delete, "删除"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileSlot {
    Quick(usize),
    Row(usize),
    Tag(usize),
    Clear,
    Child(usize),
}

#[derive(Default)]
pub struct FileRow<'a> {
    pub label: String,
    pub hint: &'static str,
    pub separator: bool,
    pub disabled: bool,
    pub active: bool,
    pub danger: bool,
    pub icon: Option<LumaIcon>,
    pub fallback: &'static str,
    pub bitmap: Option<&'a (u32, u32, Vec<u8>)>,
}

// 按下晕染的扩散进度与衰减倍率，默认完整显示供旧调用方保持按下反馈。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FileMenuPress {
    pub progress: f32,
    pub fade: f32,
}

impl Default for FileMenuPress {
    fn default() -> Self {
        Self { progress: 1., fade: 1. }
    }
}

impl FileMenuPress {
    // 按下期间按动画进度扩散，保持不透明。
    pub fn held(progress: f32) -> Self {
        Self { progress: if progress.is_finite() { progress.clamp(0., 1.) } else { 0. }, fade: 1. }
    }

    // 松手或关闭时固定扩散终点，仅衰减可见度。
    pub fn released(fade: f32) -> Self {
        Self { progress: 1., fade: if fade.is_finite() { fade.clamp(0., 1.) } else { 0. } }
    }
}

const ROW_GAP: f32 = 2.;

#[derive(Default)]
pub struct FileMenu<'a> {
    pub rows: Vec<FileRow<'a>>,
    pub plain_width: Option<f32>,
    /// 工具栏下拉按按钮边缘对齐，普通菜单仍跟随指针。
    pub dropdown_right: Option<bool>,
    pub children: Vec<String>,
    pub child_marks: Vec<&'static str>,
    pub child_separators: Vec<bool>,
    pub tags: Vec<Rgba>,
    pub multi_selection: bool,
    pub tags_above_items: bool,
    pub fixed_rows: usize,
    pub press_anim: FileMenuPress,
}

pub struct ScreenMenu {
    pub x: i32,
    pub y: i32,
    pub width: f32,
    pub height: f32,
    pub root: (i32, i32),
    pub left: bool,
    pub layout: FileMenuLayout,
}

#[derive(Clone, Copy)]
pub struct FileMenuSize {
    pub width: f32,
    pub height: f32,
    pub child_width: f32,
}

impl FileMenuSize {
    pub fn child_span(self) -> f32 {
        if self.child_width > 0. {
            self.child_width + GAP
        } else {
            0.
        }
    }
    // 按指定边界限制绘制面积并选择子菜单可用宽度。
    pub fn pinned(mut self, root: i32, y: i32, left: i32, right: i32, bottom: i32, scale: f32) -> Self {
        let scale = scale.max(1.);
        let pixels = bottom.saturating_sub(y).max(1) as f32;
        self.height = self.height.min(pixels / scale);
        if (self.height * scale).ceil() > pixels {
            self.height = (self.height - 0.01).max(0.);
        }
        if self.child_width > 0. {
            let room_left = root.saturating_sub(left);
            let room_right = right.saturating_sub(root).saturating_sub((self.width * scale).ceil() as i32);
            let span_px = (self.child_span() * scale).ceil().min(room_left.max(room_right).max(0) as f32);
            self.child_width = (span_px / scale - GAP).max(0.);
        }
        self
    }

    // 保持主面板位置固定并将子菜单翻到空间充足的一侧。
    pub fn placement(self, root: i32, left: i32, right: i32, scale: f32) -> (i32, bool) {
        let span = (self.child_span() * scale).round() as i32;
        let room = right - root - (self.width * scale).ceil() as i32;
        if span > 0 && room < span && root - left > room {
            ((root - span).max(left), true)
        } else {
            (root, false)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FileRowColumns {
    pub icon: RectF,
    pub title: RectF,
    pub hint: RectF,
}

const ROW_ICON_X: f32 = 6.;
const ROW_ICON_SIZE: f32 = 16.;
const ROW_TITLE_X: f32 = 28.;
const ROW_TITLE_GAP: f32 = 8.;
const ROW_RIGHT_PAD: f32 = 10.;

// 根据 hint 文本估算快捷键列宽，字形标记保持与旧版一致的窄列。
pub fn hint_column_width(hint: &str) -> f32 {
    let mut chars = hint.chars();
    let first = chars.next();
    if first.is_none() {
        return 0.;
    }
    if first.is_some_and(|c| !c.is_ascii()) && chars.next().is_none() {
        return 18.;
    }
    let units: f32 = hint.chars().map(|c| match c {
        ' ' => 3.2,
        'i' | 'l' | 'I' | '!' | '.' | ',' | ':' | ';' | '\'' => 3.6,
        'm' | 'w' | 'M' | 'W' => 7.8,
        c if c.is_ascii_uppercase() => 6.8,
        c if c.is_ascii() => 6.0,
        _ => 9.0,
    }).sum();
    (units + 10.).clamp(30., 96.)
}

// 计算统一行槽内图标列、标题列和右对齐快捷键列，窄宽度下优先收缩快捷键列避免重叠。
pub fn file_row_columns(rect: RectF, hint: &str) -> FileRowColumns {
    let cy = rect.y + rect.h * 0.5;
    let icon = RectF::new(rect.x + ROW_ICON_X, cy - ROW_ICON_SIZE * 0.5, ROW_ICON_SIZE, ROW_ICON_SIZE);
    let title_x = rect.x + ROW_TITLE_X;
    let content_right = (rect.right() - ROW_RIGHT_PAD).max(title_x);
    let gap = if hint.is_empty() { 0. } else { ROW_TITLE_GAP };
    let max_hint = (content_right - title_x - gap).max(0.);
    let hint_w = hint_column_width(hint).min(max_hint);
    let hint_rect = if hint.is_empty() || hint_w <= 0. {
        RectF::new(content_right, rect.y, 0., rect.h)
    } else {
        RectF::new(content_right - hint_w, rect.y, hint_w, rect.h)
    };
    let title_right = if hint.is_empty() {
        content_right
    } else if hint_w <= 0. {
        content_right
    } else {
        (hint_rect.x - gap).max(title_x)
    };
    let title = RectF::new(title_x, rect.y, (title_right - title_x).max(0.), rect.h);
    FileRowColumns { icon, title, hint: hint_rect }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FileMenuRipple {
    pub slot: FileSlot,
    pub origin: (f32, f32),
    pub rect: RectF,
    pub clip: RectF,
    pub progress: f32,
    pub fade: f32,
}

#[derive(Clone, Copy)]
struct Slot {
    id: FileSlot,
    rect: RectF,
    clip: RectF,
    enabled: bool,
}

#[derive(Default)]
pub struct FileMenuLayout {
    slots: Vec<Slot>,
    navigation: Vec<(FileSlot, f32)>,
    lines: Vec<RectF>,
    child_lines: Vec<RectF>,
    body: RectF,
    tag_top: f32,
    main: RectF,
    pub main_bounds: RectF,
    child: RectF,
    child_alpha: f32,
    alpha: f32,
    pub max_scroll: f32,
    pub child_max_scroll: f32,
    pub child_bounds: RectF,
    scroll: f32,
    child_scroll: f32,
    can_scroll: [bool; 2],
}

#[derive(Clone, Debug, Default)]
pub struct FileMenuBars {
    bars: [ScrollBar; 2],
    metrics: [ScrollMetrics; 2],
    tracks: [RectF; 2],
    hot: Option<bool>,
    layers: [RectF; 3],
    glide: [Option<crate::SlideIndicator>;2],
    growth:Option<crate::SlideIndicator>,
    session:Option<u64>,
}

impl FileMenuBars {
    // 迟到的扩展只延展下沿，绘制和点击共用裁切区域。
    pub fn highlight_sample(&self, child: bool) -> Option<(f32, f32, f32)> {
        let g = self.glide[child as usize].as_ref()?;
        Some((g.pos.value, g.pos.target, g.extent.value))
    }

    pub fn animate_layout(&mut self,l:&mut FileMenuLayout,session:u64,motion:u8) {
        if self.session!=Some(session) {
            self.session=Some(session);
            self.growth=None;
            self.glide=[None,None];
        }
        let h=l.main_bounds.h;
        let spring=self.growth.get_or_insert_with(||crate::SlideIndicator::new(h,0.));
        if motion==0 || h<spring.pos.value {spring.snap(h,0.);} else {spring.set_target(h,0.);}
        let limit=l.main_bounds.y+spring.pos.value.min(h);
        if limit>=l.main.bottom(){return;}
        l.main.h=(limit-l.main.y).max(0.);
        for s in &mut l.slots {
            if !matches!(s.id,FileSlot::Child(_)){
                s.clip=intersect(s.clip,l.main);
                if s.clip.h<=0.{s.enabled=false;}
            }
        }
    }
    pub fn track_rows(&mut self,l:&FileMenuLayout,point:(f32,f32),motion:u8){
        for side in 0..2 {
            let child=side==1;
            let bounds=if child{l.child_bounds}else{l.main_bounds};
            if bounds.h<=0. || motion==0 {self.glide[side]=None;continue;}
            let hit=l.slots.iter().find(|s|s.enabled && match s.id {
                FileSlot::Row(_)=>!child,FileSlot::Child(_)=>child,_=>false,
            } && s.clip.contains(point.0,point.1));
            if let Some(s)=hit.filter(|_|!self.dragging()){
                let y=s.rect.y-bounds.y;
                self.glide[side].get_or_insert_with(||crate::SlideIndicator::new(y,0.)).set_target(y,1.);
            } else if let Some(g) = &mut self.glide[side] {
                // 行间隙不产生新命中，也不会在每次跨行时熄灭滑块。
                let between = l.slots.iter().any(|s| s.enabled && match s.id {
                    FileSlot::Row(_) => !child, FileSlot::Child(_) => child, _ => false,
                } && point.0 >= s.clip.x && point.0 <= s.clip.right()
                    && (s.clip.bottom()..=s.clip.bottom()+ROW_GAP).contains(&point.1));
                if !between { g.set_target(g.pos.target, 0.); }
            }
        }
    }

    // 两级菜单使用独立的滚动距离、可见裁切和抓取状态。
    pub fn sync(&mut self, layout: &FileMenuLayout) {
        let root = layout.main_bounds;
        let child = layout.child_bounds;
        let corridor = if child.w > 0. && child.h > 0. {
            let x = if child.x < root.x { child.right() } else { root.right() };
            RectF::new(x, child.y, GAP, child.h)
        } else { RectF::default() };
        self.layers = [root, child, corridor];
        for i in 0..2 {
            let metrics = layout.metrics(i);
            self.metrics[i] = metrics;
            self.tracks[i] = if layout.can_scroll[i] && metrics.is_scrollable() {
                intersect(metrics.hit_rect(), if i == 0 { layout.main } else { layout.child })
            } else { RectF::default() };
            if self.tracks[i].w <= 0. || self.tracks[i].h <= 0. {
                if self.hot == Some(i == 1) { self.hot = None; }
                self.bars[i].release();
                self.bars[i].leave();
            }
        }
    }

    pub fn within_layer_or_gap(&self, x: f32, y: f32) -> bool {
        self.layers.iter().any(|r| r.w > 0. && r.h > 0. && r.contains(x, y))
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<bool> {
        self.tracks.iter().rposition(|r| r.w > 0. && r.h > 0. && r.contains(x, y)
            && x < r.right() && y < r.bottom()).map(|i| i == 1)
    }

    pub fn hot(&self) -> bool { self.hot.is_some() }
    pub fn dragging(&self) -> bool { self.dragging_child().is_some() }
    pub fn dragging_child(&self) -> Option<bool> {
        self.bars.iter().position(ScrollBar::dragging).map(|i| i == 1)
    }

    pub fn press(&mut self, x: f32, y: f32) -> Option<(bool, f32)> {
        let hit = self.hit(x, y);
        self.hot = hit;
        let child = hit?;
        self.release();
        let i = child as usize;
        self.bars[i].press(self.metrics[i], x, y).map(|pos| (child, pos))
    }

    pub fn pointer(&mut self, x: f32, y: f32) -> Option<(bool, f32)> {
        self.hot = self.hit(x, y);
        let mut offset = None;
        for i in 0..2 {
            if self.tracks[i].w > 0. && self.tracks[i].h > 0.
                && let Some(pos) = self.bars[i].move_to(self.metrics[i], x, y)
            {
                offset = Some((i == 1, pos));
            }
        }
        offset
    }

    pub fn release(&mut self) {
        for bar in &mut self.bars { bar.release(); }
    }

    pub fn leave(&mut self) {
        self.hot = None;
        for bar in &mut self.bars { bar.leave(); }
    }

    pub fn tick(&mut self, dt: f32) -> bool {
        let mut active=self.bars[0].tick(dt) | self.bars[1].tick(dt);
        let dt = crate::menu::frame_delta(dt);
        for g in self.glide.iter_mut().flatten() {
            active |= crate::menu::step_highlight(&mut g.pos, dt) | g.extent.step(dt);
        }
        if let Some(g) = &mut self.growth {
            g.pos.stiffness = 900.;
            g.pos.damping = 60.;
            active |= g.tick(dt);
        }
        active
    }

    pub fn is_animating(&self) -> bool { self.bars.iter().any(ScrollBar::is_animating) || self.glide.iter().chain(std::iter::once(&self.growth)).flatten().any(crate::SlideIndicator::is_animating) }
}

fn intersect(a: RectF, b: RectF) -> RectF {
    let x = a.x.max(b.x);
    let y = a.y.max(b.y);
    RectF::new(
        x,
        y,
        (a.right().min(b.right()) - x).max(0.),
        (a.bottom().min(b.bottom()) - y).max(0.),
    )
}

impl FileMenuLayout {
    fn metrics(&self, layer: usize) -> ScrollMetrics {
        if layer == 0 {
            ScrollMetrics::vertical(self.body, self.max_scroll, self.scroll)
        } else {
            ScrollMetrics::vertical(self.child_bounds.inset(0., 8.), self.child_max_scroll, self.child_scroll)
        }
    }

    fn push(&mut self, id: FileSlot, rect: RectF, viewport: RectF, enabled: bool) {
        if enabled {
            let (list, current, max) = match id {
                FileSlot::Row(_) => (self.body, self.scroll, self.max_scroll),
                FileSlot::Child(_) => (self.child_bounds.inset(0., 8.), self.child_scroll, self.child_max_scroll),
                _ => (rect, self.scroll, self.max_scroll),
            };
            // 导航需滚完整行，末尾留白不属于点击热区。
            let gap = if matches!(id, FileSlot::Row(_) | FileSlot::Child(_)) { ROW_GAP } else { 0. };
            let delta = (rect.y - list.y).min(0.) + (rect.bottom() + gap - list.bottom()).max(0.);
            self.navigation.push((id, (current + delta).clamp(0., max)));
        }
        let clip = intersect(rect, viewport);
        if clip.w > 0. && clip.h > 0. {
            self.slots.push(Slot {
                id,
                rect,
                clip,
                enabled,
            });
        }
    }

    pub fn hits(&self) -> impl Iterator<Item = (FileSlot, RectF)> + '_ {
        self.slots
            .iter()
            .filter(|s| s.enabled)
            .map(|s| (s.id, s.clip))
    }

    pub fn keyboard_rows(&self) -> impl Iterator<Item = (FileSlot, f32)> + '_ {
        self.navigation.iter().copied()
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<FileSlot> {
        self.hits()
            .find(|(_, r)| r.contains(x, y))
            .map(|(id, _)| id)
    }
}

impl FileMenu<'_> {
    fn list_height(&self, t: LumaMenuVisualTokens) -> f32 {
        self.rows.len() as f32 * t.item_height
            + self.rows.iter().filter(|r| r.separator).count() as f32 * t.separator_height
    }
    fn footer(&self) -> f32 {
        if self.tags.is_empty() { 0. } else { 36. }
    }

    fn header(&self) -> f32 {
        if self.plain_width.is_some() { 8. } else { 46. }
    }

    fn child_content(&self, t: LumaMenuVisualTokens) -> f32 {
        let breaks = self.child_separators.iter().take(self.children.len()).skip(1).filter(|&&s| s).count();
        self.children.len() as f32 * t.item_height + breaks as f32 * t.separator_height
    }

    pub fn measure(&self, work_height: f32) -> FileMenuSize {
        let t = LumaMenuVisualTokens::dark_default();
        let height = self.header() + 8. + self.footer() + self.list_height(t).max(t.item_height);
        FileMenuSize {
            width: self.plain_width.unwrap_or(WIDTH),
            height: height.min((work_height - 16.).max(130.)),
            child_width: if self.children.is_empty() { 0. } else { 248. },
        }
    }

    // 将按下点解析到唯一可见槽位，关闭中仍保留槽位供晕染随层透明度衰减。
    pub fn press_ripple(
        &self, layout: &FileMenuLayout, pressed: Option<(f32, f32)>,
        press: FileMenuPress, motion: u8,
    ) -> Option<FileMenuRipple> {
        if motion == 0 || !press.progress.is_finite() || !press.fade.is_finite()
            || press.fade <= 0.002
        {
            return None;
        }
        let (x, y) = pressed?;
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        let slot = layout.slots.iter().rev().find(|s| s.clip.contains(x, y))?;
        let available = match slot.id {
            FileSlot::Quick(i) => i < QUICK.len() && !(i == 2 && self.multi_selection),
            FileSlot::Row(i) => self.rows.get(i).is_some_and(|row| !row.disabled),
            FileSlot::Tag(i) => i < self.tags.len(),
            FileSlot::Clear => true,
            FileSlot::Child(i) => i < self.children.len(),
        };
        if !available {
            return None;
        }
        Some(FileMenuRipple {
            slot: slot.id,
            origin: (x, y),
            rect: slot.rect,
            clip: slot.clip,
            progress: press.progress.clamp(0., 1.),
            fade: press.fade.clamp(0., 1.),
        })
    }

    // 屏幕坐标使用物理像素，面板和命中使用同一局部 DIP 坐标。
    #[allow(clippy::too_many_arguments)]
    pub fn on_screen(
        &self, work: [i32; 4], dpi: u32, anchor: (i32, i32), previous: Option<(i32, i32)>,
        scroll: f32, child_scroll: f32, anim: &PopupOriginAnim, child_anim: &PopupOriginAnim, motion: u8,
    ) -> ScreenMenu {
        let scale = dpi.max(96) as f32 / 96.;
        let pad = (8. * scale).ceil() as i32;
        let (l, t, r, b) = (work[0] + pad, work[1] + pad, work[2] - pad, work[3] - pad);
        let pixels = |dip: f32| (dip * scale).ceil() as i32;
        let mut size = self.measure((work[3] - work[1]) as f32 / scale);
        size.width = size.width.min((r - l).max(1) as f32 / scale);
        let (w, h) = (pixels(size.width), pixels(size.height));
        let previous = if let Some(right) = self.dropdown_right {
            let above = anchor.1 - pixels(31.);
            let below_room = b - anchor.1;
            let above_room = above - t;
            let upward = below_room < h && above_room > below_room;
            let room = if upward { above_room } else { below_room }.max(1);
            size.height = size.height.min(room as f32 / scale);
            let y = if upward { above - h.min(room) } else { anchor.1 };
            Some((if right { anchor.0 - w } else { anchor.0 }, y))
        } else { previous };
        let (px, py) = previous.unwrap_or_else(|| {
            let x = if anchor.0 + w > r { anchor.0 - w } else { anchor.0 };
            (x, anchor.1)
        });
        let root_x = px.clamp(l, (r - w).max(l));
        let locked = previous.is_some();
        let root_y = if locked { py.clamp(t, (b - 1).max(t)) } else { py.clamp(t, (b - h).max(t)) };
        if locked {
            // 已展示的菜单保持顶部不动，补项超高时转为滚动，避免已有热区位移。
            let cap = (b - root_y).max(1) as f32 / scale;
            if size.height > cap { size.height = (cap - 0.01).max(0.); }
        }
        size = size.pinned(root_x, t, l, r, b, scale);
        let (x, left) = size.placement(root_x, l, r, scale);
        let child_h = if size.child_width > 0. {
            pixels(16. + self.child_content(LumaMenuVisualTokens::dark_default()))
        } else { 0 };
        let y = if locked { root_y } else { root_y.min((b - child_h).max(t)) };
        let mut anim = *anim;
        anim.origin_x = (anchor.0 - x) as f32 / scale;
        anim.origin_y = (anchor.1 - y) as f32 / scale;
        let layout = self.layout_in(size, (0., (root_y - y) as f32 / scale), left,
            scroll, child_scroll, &anim, child_anim, motion, Some((b - y).max(1) as f32 / scale));
        let height = layout.main_bounds.bottom().max(layout.child_bounds.bottom());
        ScreenMenu { x, y, width: size.width + size.child_span(), height,
            root: (root_x, root_y), left, layout }
    }

    pub fn layout(
        &self,
        size: FileMenuSize,
        origin: (f32, f32),
        left: bool,
        scroll: f32,
        child_scroll: f32,
        anim: &PopupOriginAnim,
        child_anim: &PopupOriginAnim,
        motion: u8,
    ) -> FileMenuLayout {
        self.layout_in(size, origin, left, scroll, child_scroll, anim, child_anim, motion, None)
    }

    #[allow(clippy::too_many_arguments)]
    fn layout_in(
        &self, size: FileMenuSize, origin: (f32, f32), left: bool,
        scroll: f32, child_scroll: f32, anim: &PopupOriginAnim, child_anim: &PopupOriginAnim,
        motion: u8, screen_bottom: Option<f32>,
    ) -> FileMenuLayout {
        let t = LumaMenuVisualTokens::dark_default();
        let x = origin.0 + if left { size.child_span() } else { 0. };
        let y = origin.1;
        let (w, h) = (size.width, size.height);
        let (ax, ay, aw, ah, a) = anim.animated_rect(x, y, w, h, motion);
        let main = RectF::new(ax, ay, aw, ah);
        let offset = if self.tags_above_items { self.footer() } else { 0. };
        let body = RectF::new(x + 2., y + self.header() + offset, w - 4., (h - self.header() - 8. - self.footer()).max(0.));
        let max_scroll = (self.list_height(t) - body.h).max(0.);
        let right_gap = if self.fixed_rows != 0 || max_scroll > 0. { SCROLLBAR_HIT } else { 0. };
        let mut out = FileMenuLayout {
            can_scroll: [anim.opening && a > 0.002, false],
            main_bounds: RectF::new(x, y, w, h),
            main,
            body,
            tag_top: if self.tags_above_items { y + self.header() + 2. } else { body.bottom() + 8. },
            alpha: a,
            max_scroll,
            scroll: scroll.clamp(0., max_scroll),
            ..Default::default()
        };
        if a <= 0.002 {
            return out;
        }
        let bw = (w - 32.) / 4.;
        let quick_count = if self.plain_width.is_some() { 0 } else { QUICK.len() };
        for i in 0..quick_count {
            out.push(
                FileSlot::Quick(i),
                RectF::new(x + 10. + i as f32 * (bw + 4.), y + 8., bw, 28.),
                main,
                anim.opening && (i != 2 || !self.multi_selection),
            );
        }
        if self.plain_width.is_none() {
            out.lines.push(RectF::new(x + 10., y + 41., w - 20., 1.));
        }
        let mut anchor = body.y;
        let mut child_limit = screen_bottom.unwrap_or(h);
        let mut anchor_found = false;
        let mut top = body.y - out.scroll;
        for (i, row) in self.rows.iter().enumerate() {
            if row.separator {
                out.lines.push(intersect(
                    RectF::new(x + 10., top + t.separator_height / 2., w - 20., 1.),
                    body,
                ));
                top += t.separator_height;
            }
            if row.active {
                anchor = (top + t.item_height / 2.).clamp(body.y, body.bottom());
                anchor_found = true;
            }
            out.push(
                FileSlot::Row(i),
                RectF::new(x + 6., top, w - 12. - right_gap, t.item_height - ROW_GAP),
                intersect(main, body),
                anim.opening && !row.disabled,
            );
            top += t.item_height;
            // 二级菜单锚定到已有分组，后续追加的行不挤动其热区。
            if screen_bottom.is_none() && anchor_found && i + 1 >= self.fixed_rows && self.fixed_rows != 0 {
                let limit = top + out.scroll - body.y + 54. + self.footer();
                child_limit = child_limit.min(limit);
                anchor_found = false;
            }
        }
        if !self.tags.is_empty() {
            let ty = out.tag_top;
            let divider = if self.tags_above_items { ty + 29. } else { ty - 6. };
            out.lines.push(RectF::new(x + 10., divider, w - 20., 1.));
            let mut tx = x + 54.;
            for i in 0..self.tags.len() {
                out.push(
                    FileSlot::Tag(i),
                    RectF::new(tx - 2., ty + 2., 18., 20.),
                    main,
                    anim.opening,
                );
                tx += 22.;
            }
            out.push(
                FileSlot::Clear,
                RectF::new(tx + 2., ty, x + w - 10. - tx, 24.),
                main,
                anim.opening,
            );
        }
        if size.child_width > 0. {
            let sw = size.child_width;
            let sx = if left { origin.0 } else { x + w + GAP };
            let content = self.child_content(t);
            let sh = (16. + content).min(child_limit);
            let min_y = if screen_bottom.is_some() { 0. } else { y };
            let sy = (anchor - t.item_height / 2.).clamp(min_y, min_y + (child_limit - sh).max(0.));
            let ox = if left { sx + sw } else { sx };
            let (cx, cy, cw, ch, ca) =
                child_anim.animated_rect_from(sx, sy, sw, sh, ox, anchor, motion);
            out.child_bounds = RectF::new(sx, sy, sw, sh);
            out.child = RectF::new(cx, cy, cw, ch);
            out.child_alpha = ca.min(a);
            let viewport = out.child_bounds.inset(0., 8.);
            out.child_max_scroll =
                (content - viewport.h).max(0.);
            out.child_scroll = child_scroll.clamp(0., out.child_max_scroll);
            if out.child_alpha > 0.002 {
                out.can_scroll[1] = anim.opening && child_anim.opening;
                let gap = if out.child_max_scroll > 0. { SCROLLBAR_HIT } else { 0. };
                let mut offset = viewport.y - out.child_scroll;
                for i in 0..self.children.len() {
                    if i != 0 && self.child_separators.get(i) == Some(&true) {
                        out.child_lines.push(intersect(
                            RectF::new(sx + 10., offset + t.separator_height * 0.5, (sw - 20. - gap).max(0.), 1.),
                            viewport,
                        ));
                        offset += t.separator_height;
                    }
                    let top = offset;
                    offset += t.item_height;
                    out.push(
                        FileSlot::Child(i),
                        RectF::new(sx + 6., top, (sw - 12. - gap).max(0.), t.item_height - ROW_GAP),
                        intersect(viewport, out.child),
                        anim.opening && child_anim.opening,
                    );
                }
            }
        }
        out
    }
}

#[cfg(windows)]
mod draw {
    use super::*;
    use crate::motion::ClickRipple;
    use crate::{LumaCanvas, LumaPalette, TextStyle};
    use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D1_GRADIENT_STOP};
    use windows::Win32::Graphics::Direct2D::{
        D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2,
        D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES, D2D1_ROUNDED_RECT, ID2D1RadialGradientBrush,
        ID2D1RenderTarget,
    };

    // 为按下晕染创建柔和径向画刷，供菜单叠加画布复用。
    fn menu_ripple_brush(target: &ID2D1RenderTarget, dark: bool) -> Option<ID2D1RadialGradientBrush> {
        let stops: &[D2D1_GRADIENT_STOP] = if dark {
            &[
                D2D1_GRADIENT_STOP { position: 0.0, color: D2D1_COLOR_F { r: 0.94, g: 0.97, b: 1.0, a: 0.55 } },
                D2D1_GRADIENT_STOP { position: 0.52, color: D2D1_COLOR_F { r: 0.88, g: 0.94, b: 1.0, a: 0.28 } },
                D2D1_GRADIENT_STOP { position: 0.82, color: D2D1_COLOR_F { r: 0.90, g: 0.95, b: 1.0, a: 0.08 } },
                D2D1_GRADIENT_STOP { position: 1.0, color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.0 } },
            ]
        } else {
            &[
                D2D1_GRADIENT_STOP { position: 0.0, color: D2D1_COLOR_F { r: 0.16, g: 0.22, b: 0.34, a: 0.30 } },
                D2D1_GRADIENT_STOP { position: 0.52, color: D2D1_COLOR_F { r: 0.16, g: 0.22, b: 0.34, a: 0.16 } },
                D2D1_GRADIENT_STOP { position: 0.82, color: D2D1_COLOR_F { r: 0.16, g: 0.22, b: 0.34, a: 0.05 } },
                D2D1_GRADIENT_STOP { position: 1.0, color: D2D1_COLOR_F { r: 0.16, g: 0.22, b: 0.34, a: 0.0 } },
            ]
        };
        unsafe {
            let zero = D2D1_ELLIPSE::default().point;
            let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                center: zero,
                gradientOriginOffset: zero,
                radiusX: 160.0,
                radiusY: 160.0,
            };
            let collection = target.CreateGradientStopCollection(stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP).ok()?;
            target.CreateRadialGradientBrush(&props, None, &collection).ok()
        }
    }

    impl LumaCanvas {
        // 复用字体并仅在指针有效时为当前菜单目标创建一对径向画刷。
        pub fn file_overlay(&self, target: ID2D1RenderTarget, p: &LumaPalette,
            cursor: (f32, f32), interactive: bool,
        ) -> Option<Self> {
            let brush =
                unsafe { target.CreateSolidColorBrush(&Rgba::new(0., 0., 0., 1.).to_d2d(), None) }
                    .ok()?;
            let mut overlay = Self {
                factory: self.factory.clone(),
                dwrite: self.dwrite.clone(),
                target,
                brush,
                hwnd_target: None,
                reveal_border_dark: None,
                reveal_border_light: None,
                reveal_fill_dark: None,
                reveal_fill_light: None,
                ripple_dark: None,
                ripple_light: None,
                water_fill_brush: None,
                water_soft_brush: None,
                dock_light: Default::default(),
                clip_layer: None,
                cursor_pos: None,
                reveal_radius: 0.,
                reveal_intensity: 0.,
                fmt_title: self.fmt_title.clone(),
                fmt_heading: self.fmt_heading.clone(),
                fmt_body: self.fmt_body.clone(),
                fmt_body_bold: self.fmt_body_bold.clone(),
                fmt_caption: self.fmt_caption.clone(),
                type_layouts: Default::default(),
                fmt_badge: self.fmt_badge.clone(),
                icon_cache: Default::default(),
                pending_icons: Default::default(),
            };
            overlay.ripple_dark = menu_ripple_brush(&overlay.target, true);
            overlay.ripple_light = menu_ripple_brush(&overlay.target, false);
            overlay.set_file_reveal(cursor, interactive);
            if overlay.cursor_pos.is_some() {
                let pair = Self::reveal_brushes(&overlay.target, p.is_dark);
                if p.is_dark {
                    (overlay.reveal_border_dark, overlay.reveal_fill_dark) = pair;
                } else {
                    (overlay.reveal_border_light, overlay.reveal_fill_light) = pair;
                }
            }
            Some(overlay)
        }

        pub fn draw_file_menu(
            &self,
            menu: &FileMenu<'_>,
            layout: &FileMenuLayout,
            palette: &LumaPalette,
            hover: (f32, f32),
            pressed: Option<(f32, f32)>,
            hover_amount: impl Fn(RectF, bool) -> f32,
        ) {
            let mut bars = FileMenuBars::default();
            bars.sync(layout);
            self.draw_file_menu_with_bars_press(
                menu, layout, &bars, palette, hover, pressed, menu.press_anim,
                crate::effective_motion_level(), hover_amount,
            );
        }

        // 带显式按下进度和动效等级的入口，供需要动画衰减的调用方驱动晕染。
        #[allow(clippy::too_many_arguments)]
        pub fn draw_file_menu_press(
            &self,
            menu: &FileMenu<'_>,
            layout: &FileMenuLayout,
            palette: &LumaPalette,
            hover: (f32, f32),
            pressed: Option<(f32, f32)>,
            press: FileMenuPress,
            motion: u8,
            hover_amount: impl Fn(RectF, bool) -> f32,
        ) {
            let mut bars = FileMenuBars::default();
            bars.sync(layout);
            self.draw_file_menu_with_bars_press(
                menu, layout, &bars, palette, hover, pressed, press, motion, hover_amount,
            );
        }

        pub fn draw_file_menu_with_bars(
            &self,
            menu: &FileMenu<'_>,
            layout: &FileMenuLayout,
            bars: &FileMenuBars,
            palette: &LumaPalette,
            hover: (f32, f32),
            pressed: Option<(f32, f32)>,
            hover_amount: impl Fn(RectF, bool) -> f32,
        ) {
            self.draw_file_menu_with_bars_press(
                menu, layout, bars, palette, hover, pressed, menu.press_anim,
                crate::effective_motion_level(), hover_amount,
            );
        }

        #[allow(clippy::too_many_arguments)]
        pub fn draw_file_menu_with_bars_press(
            &self,
            menu: &FileMenu<'_>,
            layout: &FileMenuLayout,
            bars: &FileMenuBars,
            palette: &LumaPalette,
            hover: (f32, f32),
            pressed: Option<(f32, f32)>,
            press: FileMenuPress,
            motion: u8,
            hover_amount: impl Fn(RectF, bool) -> f32,
        ) {
            let t = LumaMenuVisualTokens::from_palette(palette);
            let interactive = layout.slots.iter().any(|s| s.enabled);
            let press_ripple = menu.press_ripple(layout, pressed, press, motion)
                .filter(|_| !bars.dragging());
            for child in [false, true] {
                let (panel, alpha, list, scroll, max_scroll) = if child {
                    (
                        layout.child,
                        layout.child_alpha,
                        layout.child_bounds.inset(0., 8.),
                        layout.child_scroll,
                        layout.child_max_scroll,
                    )
                } else {
                    (
                        layout.main,
                        layout.alpha,
                        layout.body,
                        layout.scroll,
                        layout.max_scroll,
                    )
                };
                if alpha <= 0.002 || panel.w <= 1. || panel.h <= 1. {
                    continue;
                }
                self.push_clip(panel);
                let frame = panel.inset(0.5, 0.5);
                self.draw_command_surface(frame,&t,alpha);
                let muted = t.text_muted.mul_alpha(alpha);
                let accent = t.accent.mul_alpha(alpha);
                let lines = if child { &layout.child_lines } else { &layout.lines };
                for &line in lines {
                    if line.h > 0. {
                        self.fill_rect(line, t.divider.mul_alpha(alpha));
                    }
                }
                if !child {
                    if !menu.tags.is_empty() {
                        self.draw_text_vcenter(
                            "标记",
                            RectF::new(list.x + 10., layout.tag_top, 42., 24.),
                            TextStyle::Caption,
                            muted,
                        );
                    }
                }
                let glide=bars.glide[child as usize].as_ref();
                if let Some(g)=glide && let Some(s)=layout.slots.iter().find(|s|match s.id {
                    FileSlot::Row(_)=>!child, FileSlot::Child(_)=>child,_=>false,
                }) {
                    let mut r=s.rect;
                    let origin=if child{layout.child_bounds.y}else{layout.main_bounds.y};
                    r.y=origin+g.pos.value;
                    let danger=!child && layout.slots.iter().any(|slot|matches!(slot.id,FileSlot::Row(i) if menu.rows[i].danger && (slot.rect.y-r.y).abs()<1.));
                    self.push_clip(list);
                    self.draw_command_highlight(r,&t,alpha*g.extent.value.clamp(0.,1.),press.progress*press.fade,danger);
                    self.pop_clip();
                }
                for slot in layout
                    .slots
                    .iter()
                    .filter(|s| matches!(s.id, FileSlot::Child(_)) == child)
                {
                    let inside = slot.enabled && !bars.dragging() && slot.clip.contains(hover.0, hover.1);
                    let down = inside
                        && press.fade >= 0.999
                        && pressed.is_some_and(|(x, y)| slot.clip.contains(x, y));
                    let hot = if slot.enabled {
                        hover_amount(slot.clip, inside).clamp(0., 1.)
                    } else {
                        0.
                    };
                    let active = matches!(slot.id,FileSlot::Row(i) if menu.rows[i].active);
                    let r=slot.rect;
                    self.push_clip(slot.clip);
                    let strength=if down {press.progress*press.fade} else {0.};
                    if matches!(slot.id,FileSlot::Row(_)|FileSlot::Child(_)) {
                        let danger=matches!(slot.id,FileSlot::Row(i) if menu.rows[i].danger);
                        let amount=if active && !inside {1.} else if glide.is_some(){0.} else {hot.max(strength)};
                        self.draw_command_highlight(r,&t,alpha*amount,strength,danger);
                    } else {
                        let amount=if matches!(slot.id,FileSlot::Quick(_)){0.45+0.55*hot}else{hot};
                        self.fill_rounded(r,6.,t.hover_bg.lerp(t.active_bg,strength).mul_alpha(alpha*amount));
                    }
                    if let Some(ripple) = press_ripple.filter(|ripple| ripple.slot == slot.id) {
                        self.draw_file_menu_ripple(r, ripple, palette, alpha, motion);
                    }
                    let fg = if slot.enabled || !interactive {
                        t.text_primary.mul_alpha(alpha)
                    } else {
                        muted
                    };
                    let cy = r.y + r.h / 2.;
                    match slot.id {
                        FileSlot::Quick(i) => {
                            let (icon, label) = QUICK[i];
                            self.draw_luma_icon(icon, r.x + 10., cy, 12., fg);
                            self.draw_text_vcenter(
                                label,
                                RectF::new(r.x + 20., r.y, r.w - 21., r.h),
                                TextStyle::Caption,
                                fg,
                            );
                        }
                        FileSlot::Row(i) => {
                            let row = &menu.rows[i];
                            let fg = if row.danger {
                                t.danger.mul_alpha(alpha)
                            } else {
                                fg
                            };
                            let columns = file_row_columns(r, row.hint);
                            let icon_rect = columns.icon;
                            if let Some(bmp) = row.bitmap.and_then(|(w, h, bytes)| {
                                if *w > 1024 || *h > 1024 {
                                    None
                                } else {
                                    self.create_bitmap_from_bgra(*w, *h, bytes)
                                }
                            }) {
                                self.draw_bitmap(&bmp, icon_rect, alpha);
                            } else if let Some(icon) = row.icon {
                                self.draw_luma_icon(icon, icon_rect.x + 8., cy, 15., fg);
                                if row.danger {
                                    self.draw_text_centered("×", icon_rect, TextStyle::Badge, fg);
                                }
                            } else {
                                self.draw_text_vcenter(
                                    row.fallback,
                                    icon_rect,
                                    TextStyle::Caption,
                                    if row.danger { fg } else { muted },
                                );
                            }
                            self.draw_text_vcenter(
                                &row.label,
                                columns.title,
                                TextStyle::Body,
                                fg,
                            );
                            if !row.hint.is_empty() {
                                self.draw_command_hint(
                                    row.hint,
                                    columns.hint,
                                    if row.danger { t.danger.mul_alpha(alpha * 0.85) } else { muted },
                                );
                            }
                        }
                        FileSlot::Tag(i) => {
                            self.fill_rounded(r.inset(2., 3.), 7., menu.tags[i].mul_alpha(alpha))
                        }
                        FileSlot::Clear => self.draw_text_vcenter(
                            "清除",
                            r.inset(4., 0.),
                            TextStyle::Caption,
                            accent,
                        ),
                        FileSlot::Child(i) => {
                            let mark = menu.child_marks.get(i).copied().filter(|s| !s.is_empty());
                            let columns = file_row_columns(r, mark.unwrap_or(""));
                            self.draw_text_vcenter(&menu.children[i], columns.title, TextStyle::Body, fg);
                            if let Some(mark) = mark {
                                self.draw_text_centered(mark, columns.hint, TextStyle::BodyBold, accent);
                            }
                        }
                    }
                    self.pop_clip();
                }
                let i = child as usize;
                bars.bars[i].draw_styled(self, layout.metrics(i), t.text_muted, t.accent, alpha);
                if scroll > 1. {
                    self.draw_text_centered(
                        "▲",
                        RectF::new(list.x, list.y - 3., list.w, 14.),
                        TextStyle::Badge,
                        accent,
                    );
                }
                if scroll + 1. < max_scroll {
                    self.draw_text_centered(
                        "▼",
                        RectF::new(list.x, list.bottom() - 11., list.w, 14.),
                        TextStyle::Badge,
                        accent,
                    );
                }
                self.pop_clip();
            }
        }

        // 把纯色画刷换成右对齐标题格式，绘制后恢复默认左对齐。
        // 在行槽圆角内从按下点扩散径向晕染，缺少径向画刷时退回 ClickRipple。
        fn draw_file_menu_ripple(
            &self, rect: RectF, ripple: FileMenuRipple, palette: &LumaPalette,
            alpha: f32, motion: u8,
        ) {
            if motion == 0 || ripple.fade <= 0.002 || alpha <= 0.002 || rect.w <= 1. || rect.h <= 1. {
                return;
            }
            let p = ripple.progress.clamp(0., 1.);
            let ease = 1. - (1. - p).powf(2.2);
            let reach = (rect.w * 0.85).max(rect.h * 1.2).max(24.);
            let radius = (12. + ease * reach).max(12.);
            let strength = if palette.is_dark { 0.52 } else { 0.32 };
            let opacity = (strength * ripple.fade.clamp(0., 1.) * alpha).clamp(0., 0.65);
            if opacity <= 0.002 {
                return;
            }
            let brush = if palette.is_dark { self.ripple_dark.as_ref() } else { self.ripple_light.as_ref() };
            if let Some(brush) = brush {
                let rr = D2D1_ROUNDED_RECT {
                    rect: rect.to_d2d(),
                    radiusX: 6.,
                    radiusY: 6.,
                };
                unsafe {
                    let mut center = D2D1_ELLIPSE::default().point;
                    center.X = ripple.origin.0;
                    center.Y = ripple.origin.1;
                    brush.SetCenter(center);
                    brush.SetRadiusX(radius.min(160.));
                    brush.SetRadiusY(radius.min(160.));
                    brush.SetOpacity(opacity);
                    self.target.FillRoundedRectangle(&rr, brush);
                }
                return;
            }
            let elapsed = (0.08 + p * 0.2).clamp(0., 2.0);
            let wave = ClickRipple {
                origin_x: ripple.origin.0,
                origin_y: ripple.origin.1,
                max_radius: radius.min(120.),
                elapsed_sec: elapsed,
                progress: p,
                held: true,
                release_elapsed: 0.,
                active: true,
                layer: RippleLayer::Overlay,
                clip_x: rect.x,
                clip_y: rect.y,
                clip_w: rect.w,
                clip_h: rect.h,
                clip_radius: 6.,
                style: ClickEffectStyle::LocalPool,
            };
            self.draw_ripple(&wave, Rgba::new(1., 1., 1., opacity));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn extension_growth_and_gap_crossing_are_continuous() {
        let layout = |height| {
            let r = RectF::new(0., 0., 210., height);
            let mut l = FileMenuLayout { main: r, main_bounds: r, body: r, ..Default::default() };
            for i in 0..3 {
                l.push(FileSlot::Row(i), RectF::new(5., 5. + 31. * i as f32, 200., 28.), r, true);
            }
            l
        };
        let mut bars = FileMenuBars::default();
        bars.animate_layout(&mut layout(65.), 1, 2);
        let mut expanded = layout(160.);
        bars.animate_layout(&mut expanded, 1, 2);
        assert_eq!(expanded.main.h, 65.);
        assert!(!expanded.slots[2].enabled);
        bars.track_rows(&expanded, (20., 15.), 2);
        bars.tick(0.016);
        bars.track_rows(&expanded, (20., 34.), 2);
        assert_eq!(bars.glide[0].as_ref().unwrap().extent.target, 1.);
        bars.track_rows(&expanded, (20., 45.), 2);
        bars.tick(0.016);
        assert!((5.01..36.).contains(&bars.glide[0].as_ref().unwrap().pos.value));
        bars.animate_layout(&mut expanded, 2, 2);
        assert_eq!(bars.growth.as_ref().unwrap().pos.value, 160.);
        assert!(bars.glide[0].is_none());
    }

    fn opened() -> PopupOriginAnim {
        let mut a = PopupOriginAnim::closed();
        a.opening = true;
        a.progress.snap(1.);
        a
    }

    fn appending_menu() -> FileMenu<'static> {
        FileMenu {
            rows: (0..6).map(|i| FileRow {
                active: i == 5, separator: i == 3, ..Default::default()
            }).collect(),
            fixed_rows: 6,
            tags_above_items: true,
            tags: vec![Rgba::new(1., 0., 0., 1.)],
            children: vec!["示例".to_string(); 42],
            ..Default::default()
        }
    }

    #[test]
    fn toolbar_dropdown_aligns_and_uses_the_larger_side_when_constrained() {
        let a = opened();
        for dpi in [96, 120, 144, 192] {
            let scale = dpi as f32 / 96.;
            let mut menu = FileMenu {
                plain_width: Some(218.), dropdown_right: Some(true),
                rows: (0..5).map(|_| FileRow::default()).collect(), ..Default::default()
            };
            let show = |m: &FileMenu<'_>, y, height, scroll| m.on_screen(
                [-1800, 0, 0, height], dpi, (-600, y), None, scroll, 0., &a, &a, 2);
            let down = show(&menu, 160, 1200, 0.);
            assert_eq!(down.root, (-600 - (218. * scale).ceil() as i32, 160));
            assert_eq!(down.layout.max_scroll, 0.);
            menu.dropdown_right = Some(false);
            let up = show(&menu, 1120, 1200, 0.);
            assert_eq!(up.root.0, -600);
            assert!(up.root.1 + (up.height * scale).round() as i32 <= 1120 - (31. * scale).ceil() as i32);
            assert_eq!(up.layout.max_scroll, 0.);
            menu.rows.extend((0..36).map(|_| FileRow::default()));
            let clipped = show(&menu, 110, 520, 0.);
            assert!(clipped.layout.max_scroll > 0.);
            assert_eq!(clipped.root, (-600, 110));
            let offset = clipped.layout.keyboard_rows().last().unwrap().1;
            assert_eq!(offset, clipped.layout.max_scroll);
            let end = show(&menu, 110, 520, offset);
            assert_eq!(end.layout.keyboard_rows().next().unwrap().1, 0.);
            assert_eq!(end.root, clipped.root);
            assert!(end.root.1 + (end.height * scale).round() as i32 <= 520);
        }
    }

    #[test]
    fn screen_menu_async_growth_keeps_hot_rows_and_scrolls() {
        let a = opened();
        for dpi in [96, 120, 144, 168, 192] {
            let scale = dpi as f32 / 96.;
            let mut menu = appending_menu();
            menu.children.clear();
            let display = [-2560, -1520, 0, -40];
            let at = |m: &FileMenu<'_>, prev| m.on_screen(display, dpi, (-50, -75), prev, 0., 0., &a, &a, 2);
            let first = at(&menu, None);
            let first_row = first.layout.hits().find(|(s, _)| *s == FileSlot::Row(0)).map(|(_, r)| r);
            menu.rows.extend((0..9).map(|_| FileRow::default()));
            let full = at(&menu, Some(first.root));
            assert_eq!(full.root, first.root);
            assert_eq!(full.layout.hits().find(|(s, _)| *s == FileSlot::Row(0)).map(|(_, r)| r), first_row);
            assert!(full.layout.max_scroll > 0.);
            assert!(full.layout.hits().all(|(s, _)| s != FileSlot::Row(14)));
            let below = full.y + (full.height * scale).ceil() as i32;
            assert!(below <= display[3]);
            menu.rows.extend((0..80).map(|_| FileRow::default()));
            let long = at(&menu, Some(full.root));
            assert_eq!(long.root, first.root);
            assert!(long.layout.max_scroll > full.layout.max_scroll);
            assert_eq!(long.layout.hits().find(|(s, _)| *s == FileSlot::Row(0)).map(|(_, r)| r), first_row);
        }
    }

    #[test]
    fn screen_menu_child_uses_monitor_above_and_below_short_parent() {
        let mut menu = appending_menu();
        menu.plain_width = Some(232.);
        menu.tags.clear();
        menu.children.truncate(17);
        menu.child_separators = vec![false, true, false, true];
        let a = opened();
        for point in [(-70, 990), (-1760, 80), (-800, 430)] {
            let screen = menu.on_screen([-1920, 40, 0, 1040], 144, point, None, 0., 0., &a, &a, 2);
            let l = &screen.layout;
            assert_eq!((l.max_scroll, l.child_max_scroll), (0., 0.));
            assert!(l.child_bounds.h > l.main_bounds.h);
            assert!(screen.x >= -1908 && screen.x + (screen.width * 1.5).ceil() as i32 <= -12);
            assert!(screen.y >= 52 && screen.y + (screen.height * 1.5).ceil() as i32 <= 1028);
            assert!(l.hits().all(|(s, _)| !matches!(s, FileSlot::Quick(_))));
            assert_eq!(l.hits().filter(|(s, _)| matches!(s, FileSlot::Child(_))).count(), 17);
            if point.0 == -70 {
                assert!(screen.left && screen.y < screen.root.1);
            }
            if point.0 == -1760 {
                assert!(!screen.left && l.child_bounds.bottom() > l.main_bounds.bottom());
            }
        }
    }

    #[test]
    fn screen_menu_keyboard_reveals_last_child_without_enabling_hidden_clicks() {
        let mut menu = appending_menu();
        menu.rows[2].disabled = true;
        let a = opened();
        let at = |offset| menu.on_screen([0, 0, 1280, 720], 120, (600, 510), None, 0., offset, &a, &a, 2);
        let open = at(0.);
        assert!(open.layout.keyboard_rows().all(|(id, _)| id != FileSlot::Row(2)));
        assert!(!open.layout.hits().any(|(id, _)| id == FileSlot::Child(41)));
        let offset = open.layout.keyboard_rows().find(|(id, _)| *id == FileSlot::Child(41)).unwrap().1;
        assert_eq!(offset, open.layout.child_max_scroll);
        let tail = at(offset);
        assert!(offset > 0. && tail.layout.hits().any(|(id, _)| id == FileSlot::Child(41)));
        assert_eq!(open.root, tail.root);
        assert_eq!(open.layout.main_bounds, tail.layout.main_bounds);
    }

    #[test]
    fn child_separators_scroll_without_adding_targets() {
        let mut m = appending_menu();
        let a = opened();
        let size = m.measure(400.);
        let frame = |menu: &FileMenu<'_>, y| menu.layout(size, (0.,0.), false, 0., y, &a, &a, 2);
        let plain = frame(&m, 0.);
        m.child_separators = vec![true,true,false,true];
        let view = frame(&m, 0.);
        assert_eq!(view.child_lines.len(), 2);
        assert!(view.child_max_scroll > plain.child_max_scroll);
        let first_line = view.child_lines[0];
        assert!(view.hits().all(|(slot,r)| !matches!(slot, FileSlot::Child(_)) ||
            r.bottom() <= first_line.y || r.y > first_line.y));
        let tail = frame(&m, f32::MAX);
        assert!(tail.hits().any(|(slot,_)| slot == FileSlot::Child(41)));
    }

    #[test]
    fn floating_file_menu_pinned_near_bottom_reaches_both_list_tails() {
        let a = opened();
        for scale in [1., 1.25, 1.5, 1.75, 2.] {
            let mut menu = appending_menu();
            let first = menu.measure(1024.);
            let y = 992 - (first.height * scale).ceil() as i32;
            let pin = |size: FileMenuSize| size.pinned(-630, y, -2040, -8, 992, scale);
            let before = menu.layout(pin(first), (0., 0.), true, 0., 31., &a, &a, 2);
            menu.rows.extend((0..90).map(|_| FileRow::default()));
            let size = pin(menu.measure(1024.));
            assert!(y + (size.height * scale).ceil() as i32 <= 992);
            let after = menu.layout(size, (0., 0.), true, 0., 31., &a, &a, 2);
            for (id, r) in before.hits() {
                assert_eq!(after.hits().find(|s| s.0 == id).unwrap().1, r);
            }
            assert!(after.max_scroll > 0. && after.child_max_scroll > 0.);
            let end = menu.layout(size, (0., 0.), true, f32::MAX, f32::MAX, &a, &a, 2);
            assert!(end.hits().any(|s| s.0 == FileSlot::Row(95)));
            assert!(end.hits().any(|s| s.0 == FileSlot::Child(41)));
            assert!(!end.hits().any(|s| s.0 == FileSlot::Row(0)));
        }
    }

    #[test]
    fn floating_file_menu_async_growth_keeps_send_to_and_original_hits() {
        let a = opened();
        let mut menu = appending_menu();
        for left in [false, true] {
            menu.rows.truncate(6);
            let before = menu.layout(menu.measure(900.), (0., 0.), left, 0., 62., &a, &a, 0);
            menu.rows.extend((0..8).map(|_| FileRow::default()));
            let after = menu.layout(menu.measure(900.), (0., 0.), left, 0., 62., &a, &a, 0);
            assert!(after.body.h > before.body.h);
            assert_eq!(after.child_bounds, before.child_bounds);
            for (id, r) in before.hits() {
                assert_eq!(after.hits().find(|s| s.0 == id).unwrap().1, r);
            }
        }
    }

    #[test]
    fn floating_file_menu_pinned_submenu_fits_narrow_negative_monitor() {
        let menu = appending_menu();
        let scale = 1.25;
        for root in [-555, -680] {
            let size = menu.measure(660.).pinned(root, -215, -860, -8, 440, scale);
            let (x, left) = size.placement(root, -860, -8, scale);
            let offset = if left { size.child_span() } else { 0. };
            assert_eq!(x + (offset * scale).round() as i32, root);
            assert!(x >= -860 && x + ((size.width + size.child_span()) * scale).ceil() as i32 <= -8);
            assert!(size.child_width > 0.);
        }
    }

    #[test]
    fn floating_file_menu_corridor_keeps_submenu_open_in_both_directions() {
        let mut menu = appending_menu();
        menu.children.truncate(2);
        let a = opened();
        for left in [false, true] {
            let view = menu.layout(menu.measure(700.), (0., 0.), left, 0., 0., &a, &a, 2);
            let mut bars = FileMenuBars::default();
            bars.sync(&view);
            let child = view.child_bounds;
            let x = if left { child.right() + GAP / 2. } else { child.x - GAP / 2. };
            assert!(bars.within_layer_or_gap(x, child.y + 2.));
            assert!(bars.within_layer_or_gap(child.x + 6., child.y + 6.));
            assert!(bars.within_layer_or_gap(view.main_bounds.x + 8., 8.));
            assert!(!bars.within_layer_or_gap(x, child.y - 4.));
            assert!(!bars.within_layer_or_gap(-1., child.y));
            assert!(bars.hit(x, child.y + 2.).is_none());
            assert!(view.hit(x, child.y + 2.).is_none());
            let mut closing = a;
            closing.opening = false;
            closing.progress.snap(0.4);
            let exiting = menu.layout(menu.measure(700.), (0., 0.), left, 0., 0., &a, &closing, 2);
            bars.sync(&exiting);
            assert!(bars.within_layer_or_gap(x, child.y + 2.));
            assert!(!exiting.hits().any(|(slot, _)| matches!(slot, FileSlot::Child(_))));
        }
    }

    #[test]
    fn floating_file_menu_drag_uses_independent_tracks_and_cancels_on_exit() {
        let mut menu = appending_menu();
        menu.rows.extend((0..60).map(|_| FileRow::default()));
        let size = menu.measure(290.);
        let a = opened();
        for left in [true, false] {
            let view = menu.layout(size, (0., 0.), left, 0., 0., &a, &a, 2);
            let mut bars = FileMenuBars::default();
            bars.sync(&view);
            for i in 0..2 {
                let track = bars.tracks[i];
                let (x, y) = (track.x + 6., track.y + 9.);
                assert!(track.h > 20.);
                assert_eq!(view.hit(x, y), None);
                assert_eq!(bars.hit(x, y), Some(i == 1));
                assert!(bars.press(x, y).is_some());
                assert_eq!(bars.dragging_child(), Some(i == 1));
                assert!(bars.hot());
                let (child, pos) = bars.pointer(x - 100., track.bottom() + 40.).unwrap();
                assert_eq!(child, i == 1);
                assert_eq!(pos, view.metrics(i).max());
                assert_eq!(bars.pointer(x, track.y - 40.).unwrap().1, 0.);
                bars.release();
                assert!(!bars.dragging());
            }
            let mut closing = opened();
            closing.opening = false;
            closing.progress.snap(0.55);
            let track = bars.tracks[1];
            assert!(bars.press(track.x + 6., track.y + 9.).is_some());
            let exiting = menu.layout(size, (0., 0.), left, 0., 0., &a, &closing, 2);
            bars.sync(&exiting);
            assert!(exiting.child_alpha > 0.);
            assert!(!bars.dragging());
            assert!(!bars.hot());
            assert!(bars.hit(track.x + 6., track.y + 9.).is_none());
            assert!(!exiting.hits().any(|(slot, _)| matches!(slot, FileSlot::Child(_))));
            bars.sync(&menu.layout(size, (0., 0.), left, 0., 0., &closing, &closing, 2));
            assert!(bars.tracks.iter().all(|r| r.w == 0.));
        }
    }

    #[test]
    fn floating_file_menu_clips_rows_and_blocks_hidden_controls() {
        let mut menu = FileMenu::default();
        menu.multi_selection = true;
        menu.tags.push(Rgba::new(1., 0., 0., 1.));
        menu.rows = (0..30)
            .map(|i| FileRow {
                disabled: i == 1,
                separator: i == 3,
                ..Default::default()
            })
            .collect();
        let size = menu.measure(264.);
        let a = opened();
        let l = menu.layout(size, (0., 0.), false, 15., 0., &a, &a, 0);
        assert!(l.max_scroll > 0.);
        assert!(
            l.hits()
                .any(|(id, r)| id == FileSlot::Row(0) && r.y == l.body.y && r.h < 20.)
        );
        assert!(!l.hits().any(|(id, _)| matches!(
            id,
            FileSlot::Quick(2) | FileSlot::Row(1) | FileSlot::Row(29)
        )));
        assert!(l.hits().any(|(id, _)| id == FileSlot::Tag(0)));
        assert!(l.hits().any(|(id, _)| id == FileSlot::Clear));
        let end = menu.layout(size, (0., 0.), false, f32::MAX, 0., &a, &a, 0);
        assert!(end.hits().any(|(id, _)| id == FileSlot::Row(29)));
        assert!(
            end.hits()
                .all(|(id, r)| end.hit(r.x + 1., r.y + 1.) == Some(id))
        );
        let mut closing = a;
        closing.opening = false;
        assert_eq!(
            menu.layout(size, (0., 0.), false, 0., 0., &closing, &a, 2)
                .hits()
                .count(),
            0
        );
    }

    #[test]
    fn text_commands_keep_tags_clear_of_the_first_row() {
        let mut menu = appending_menu();
        menu.plain_width = Some(WIDTH);
        let anim = opened();
        let frame = menu.layout(menu.measure(600.), (10., 24.), false, 0., 0., &anim, &anim, 2);
        assert!(!frame.hits().any(|(id, _)| matches!(id, FileSlot::Quick(_))));
        let tag = frame.hits().find(|(id, _)| *id == FileSlot::Tag(0)).unwrap().1;
        let first = frame.hits().find(|(id, _)| *id == FileSlot::Row(0)).unwrap().1;
        assert!(tag.bottom() <= first.y);
        assert!(tag.y >= 24. && first.y <= 24. + 8. + 36. + 1.);
    }

    #[test]
    fn submenu_remains_drawn_but_inert_during_parent_and_child_exit() {
        let menu = FileMenu {
            rows: vec![FileRow { active: true, ..Default::default() }],
            tags: vec![Rgba::new(1., 0., 0., 1.)], tags_above_items: true,
            children: vec!["子项".to_string()], ..Default::default()
        };
        let size = menu.measure(500.);
        let mut child = opened();
        child.opening = false;
        child.progress.snap(0.6);
        for closing in [false, true] {
            let mut main = opened();
            main.opening = !closing;
            let frame = menu.layout(size, (0., 0.), false, 0., 0., &main, &child, 2);
            assert!(frame.child_alpha > 0. && frame.child.w < size.child_width);
            assert!(frame.tag_top + 24. <= frame.body.y);
            assert!(!frame.hits().any(|(id, _)| matches!(id, FileSlot::Child(_))));
            assert_eq!(frame.hits().count() == 0, closing);
        }
    }

    #[test]
    fn floating_file_menu_flips_scrolls_and_clips_submenu() {
        let menu = FileMenu {
            rows: vec![FileRow {
                active: true,
                ..Default::default()
            }],
            children: vec!["编辑".to_string(); 40],
            ..Default::default()
        };
        let size = menu.measure(500.);
        let (x, left) = size.placement(-500, -1920, -8, 1.5);
        assert!(left);
        assert_eq!(x + (size.child_span() * 1.5).ceil() as i32, -500);
        assert_eq!(size.placement(-1870, -1920, -8, 1.5), (-1870, false));
        let a = opened();
        let mut b = a;
        b.progress.snap(0.25);
        let partial = menu.layout(size, (0., 0.), true, 0., 0., &a, &b, 2);
        assert!(partial.child.w < size.child_width);
        assert!(
            partial
                .hits()
                .any(|(id, _)| matches!(id, FileSlot::Child(_)))
        );
        assert!(
            partial
                .hits()
                .all(|(id, r)| !matches!(id, FileSlot::Child(_))
                    || (r.x >= partial.child.x && r.right() <= partial.child.right()))
        );
        let full = menu.layout(size, (0., 0.), true, 0., f32::MAX, &a, &b, 0);
        assert!(full.child_max_scroll > 0.);
        assert_eq!(full.max_scroll, 0.);
        assert!(
            full.hits()
                .any(|(id, r)| id == FileSlot::Child(39) && r.right() < size.child_span())
        );
        assert!(!full.hits().any(|(id, _)| id == FileSlot::Child(0)));
    }
}

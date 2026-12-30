use super::model::*;
use crate::inspect::{Sheet, Tab};
use crate::sample::{EndPlan, EndRisk, EndTarget};
use luma_ui::{
    ButtonTone, ListCellTone, ListRowIcon, ListViewHitKind, LumaCanvas, LumaCheckGrid,
    LumaDialog, LumaKeyValueGrid, LumaKeyValueItem, LumaListCell, LumaListColumn, LumaListRow,
    LumaListView, LumaMemoryCompositionBar, LumaMemorySegment, LumaMenu, LumaMenuItem,
    LumaNavRail, LumaPalette, LumaPerfSidebarItem, LumaSettingItem, LumaSettingList,
    LumaIcon, LumaSparkline, LumaTitleBar, LumaToastStack, LumaToolbarItem, NavRailHit, NavRailItem,
    PageTransition, ParticleBurst, RectF as R, Rgba, RippleLayer, RipplePool, SpringScroll,
    TextFieldState, TextStyle as Font, TitleBarButton, ToastTone, ToolbarIcon,
    set_global_motion_level,
};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Nav(TaskmgrPage),
    ToggleNavRail,
    TitleBtn(TitleBarButton),
    TitleDrag,
    Theme,
    Refresh,
    Pause,
    Search,
    SearchTextOp(u8),
    RunTextOp(u8),
    Clear,
    DetailSearch,
    Tree,
    GroupToggle,
    PerfSelect(usize),
    JumpPerfDevice(usize),
    PerfLogicalToggle,
    PerfGpuModeToggle,
    GpuSlotMenu(usize, usize),
    GpuSlotSet(usize, usize, usize),
    PickWindowStart,
    RunNewTask,
    End,
    EndTree,
    Suspend(bool),
    RestartProcess,
    Properties,
    Inspect(Tab),
    Branch(Key),
    GroupExpand(usize),
    Parent,
    Reveal,
    Locate(Key),
    SwitchTo,
    Efficiency(bool),
    Priority(u32),
    AffinityOpen,
    AffinityToggle(isize),
    AffinityApply,
    CreateDump,
    WaitChain,
    Folder,
    OnlineSearch(String),
    Copy,
    CopyPid,
    CopyPath,
    GoToDetails(u32),
    GoToServices(u32),
    AppHistoryClear,
    StartupToggle(usize),
    StartupFolder(usize),
    UserDisconnect(u32),
    UserLogoff(u32),
    ServiceStart(String),
    ServiceStop(String),
    ServiceRestart(String),
    OpenServicesMsc,
    SettingClick(usize, usize),
    DialogConfirm,
    DialogCancel,
    ToastClose(u64),
    Dismiss,
    Ignore,
    ColumnHeaderMenu,
    ResizeColumn(usize),
    HorizontalScrollBar,
    VerticalScrollBar,
    ToggleColumn(usize),
    ResetColumnWidths,
    ResourceValueMode(bool),
    Sort(usize),
    Row(Key),
    RowIdx(usize),
    Scroll,
}

#[derive(Debug, Clone)]
pub enum DialogState {
    EndTask(EndPlan),
    EndTree(EndPlan),
    RunNewTask,
    UserDisconnect(u32, String),
    UserLogoff(u32, String),
    WaitChain,
}

#[derive(Debug, Clone)]
pub struct AffinityModal {
    pub pid: u32,
    pub name: String,
    pub grid: LumaCheckGrid,
}

pub const GPU_ENGINE_NAMES: [&str; 7] = [
    "3D",
    "Copy",
    "Video Encode",
    "Video Decode",
    "Video Processing",
    "Compute",
    "GDI Render",
];

pub struct GpuChartSet {
    pub luid: u64,
    pub overall: LumaSparkline,
    pub engines: [LumaSparkline; 7],
    pub slots: [usize; 4],
    pub vram_dedicated: LumaSparkline,
    pub vram_shared: LumaSparkline,
}

#[derive(Debug, Clone, Copy)]
pub struct RubberBandOverscroll {
    pub offset_dip: f32,
    pub velocity: f32,
}

impl RubberBandOverscroll {
    pub const MAX_OFFSET_DIP: f32 = 32.0;

    pub const fn rest() -> Self {
        Self { offset_dip: 0.0, velocity: 0.0 }
    }

    pub fn reset(&mut self) {
        self.offset_dip = 0.0;
        self.velocity = 0.0;
    }

    pub fn is_animating(&self) -> bool {
        self.offset_dip.abs() >= 0.15 || self.velocity.abs() >= 0.5
    }

    pub fn push_impulse(&mut self, delta_dip: f32) {
        if luma_ui::motion::effective_motion_level() == 0 {
            self.reset();
            return;
        }
        let ratio = (self.offset_dip.abs() / Self::MAX_OFFSET_DIP).clamp(0.0, 1.0);
        let resist = (1.0 - ratio).powi(2);
        self.offset_dip = (self.offset_dip + delta_dip * 0.28 * resist)
            .clamp(-Self::MAX_OFFSET_DIP, Self::MAX_OFFSET_DIP);
        self.velocity = 0.0;
    }

    pub fn step(&mut self, dt_secs: f32) -> bool {
        if luma_ui::motion::effective_motion_level() == 0 {
            self.reset();
            return false;
        }
        if !self.is_animating() {
            self.reset();
            return false;
        }
        let mut remaining = dt_secs.clamp(0.001, 0.05);
        let k = 280.0f32;
        let c = 34.0f32;
        while remaining > 0.0 {
            let sub = remaining.min(0.004);
            let accel = -k * self.offset_dip - c * self.velocity;
            self.velocity += accel * sub;
            self.offset_dip = (self.offset_dip + self.velocity * sub)
                .clamp(-Self::MAX_OFFSET_DIP, Self::MAX_OFFSET_DIP);
            remaining -= sub;
        }
        if !self.is_animating() {
            self.reset();
            false
        } else {
            true
        }
    }
}

pub(crate) fn draw_list_view_elastic(
    c: &LumaCanvas,
    lv: &mut LumaListView,
    rect: R,
    p: &LumaPalette,
    cursor: Option<(f32, f32)>,
    alpha: f32,
    overscroll_dip: f32,
) -> Vec<luma_ui::ListViewHit> {
    if overscroll_dip.abs() > 0.05 {
        c.push_clip(rect);
        c.set_translation(0.0, overscroll_dip);
        let adj_cursor = cursor.map(|(mx, my)| (mx, my - overscroll_dip));
        let mut hits = c.draw_list_view(lv, rect, p, adj_cursor, alpha);
        c.set_translation(0.0, 0.0);
        c.pop_clip();
        for h in &mut hits {
            h.rect.y += overscroll_dip;
        }
        hits
    } else {
        c.draw_list_view(lv, rect, p, cursor, alpha)
    }
}

pub struct View {
    pub page: TaskmgrPage,
    pub page_transition: PageTransition,
    pub nav_rail: LumaNavRail,
    pub title_bar: LumaTitleBar,
    pub settings: TaskmgrSettings,

    pub table: Table,
    pub details_list: LumaListView,
    pub details_order: Vec<usize>,
    pub details_selected: Option<Key>,

    pub history: History,
    pub perf_device: usize,
    pub perf_sidebar_scroll: SpringScroll,
    pub perf_detail_scroll: SpringScroll,
    pub list_overscroll: RubberBandOverscroll,
    pub perf_sidebar_overscroll: RubberBandOverscroll,
    pub perf_detail_overscroll: RubberBandOverscroll,
    pub sheet_overscroll: RubberBandOverscroll,
    pub perf_side_rect: R,
    pub perf_detail_rect: R,
    pub cpu_logical_view: bool,
    pub gpu_split_view: bool,
    pub core_charts: Vec<LumaSparkline>,
    pub disk_active_charts: Vec<LumaSparkline>,
    pub disk_charts: Vec<LumaSparkline>,
    pub disk_total_chart: LumaSparkline,
    pub net_charts: Vec<LumaSparkline>,
    pub gpu_charts: Vec<GpuChartSet>,
    pub gpu_peak_chart: LumaSparkline,

    pub app_history: Vec<AppHistoryEntry>,
    pub app_history_list: LumaListView,
    app_history_acc: HashMap<String, (f64, u64, Option<String>)>,

    pub startups: Vec<StartupEntry>,
    pub startup_list: LumaListView,
    pub startup_selected: Option<usize>,
    pub startups_loading: bool,
    pub startups_loaded: bool,
    pub startup_enter_at: Option<std::time::Instant>,
    pub startup_first_frame_logged: bool,
    pub startup_icons_logged: bool,

    pub users: Vec<UserSessionEntry>,
    pub user_list: LumaListView,
    pub user_selected: Option<u32>,

    pub services: Vec<ServiceEntry>,
    pub service_list: LumaListView,
    pub service_selected: Option<String>,
    pub services_loaded: bool,

    pub setting_list: LumaSettingList,

    pub search: TextFieldState,
    pub dark: bool,
    pub paused: bool,
    pub interval: u32,
    pub cursor: Option<(f32, f32)>,
    toolbar_motion:luma_ui::toolbar::ToolbarMotion,
    pub pressed: Option<Action>,
    pressed_key: Option<Key>,

    pub luma_menu: LumaMenu,
    pub menu_target_key: Option<Key>,
    pub dialog: LumaDialog,
    pub dialog_state: Option<DialogState>,
    pub affinity: Option<AffinityModal>,
    pub toasts: LumaToastStack,
    pub sheet: Option<Sheet>,

    pub hits: Vec<(R, Action)>,
    pub collapsed_groups: HashSet<usize>,
    pub proc_group_rows: Vec<Option<Key>>,
    pub suspended_keys: HashSet<Key>,
    pub picking_window: bool,
    pub ripples: RipplePool,
    pub particles: ParticleBurst,
    track: Option<(R, R, f32)>,
    drag_offset: Option<f32>,
    last_w: f32,
    last_h: f32,
}

pub fn palette(dark: bool) -> LumaPalette {
    LumaPalette::for_dark_mode(dark)
}

#[test]
fn task_manager_accent_tracks_shared_light_and_dark_tokens() {
    for dark in [false, true] {
        let expected = LumaPalette::for_dark_mode(dark);
        let ui = palette(dark);
        assert_eq!(ui.accent, expected.accent);
        assert_eq!(ui.accent_soft, expected.accent_soft);
        assert_eq!(ui.accent_hover, expected.accent_hover);
    }
}

fn clipped_hit(rect: R, top: f32, bottom: f32) -> Option<R> {
    let y = rect.y.max(top);
    let h = rect.bottom().min(bottom) - y;
    (h > 0.).then_some(R::new(rect.x, y, rect.w, h))
}

impl Default for View {
    fn default() -> Self {
        let nav_items = vec![
            NavRailItem::new("proc", "进程", LumaIcon::ViewGrid),
            NavRailItem::new("perf", "性能", LumaIcon::Monitor),
            NavRailItem::new("hist", "应用历史", LumaIcon::Refresh),
            NavRailItem::new("boot", "启动应用", LumaIcon::Forward),
            NavRailItem::new("user", "用户", LumaIcon::ControlCenter),
            NavRailItem::new("detl", "详细信息", LumaIcon::MoreDots),
            NavRailItem::new("svcs", "服务", LumaIcon::ControlCenter),
            NavRailItem::new("sets", "设置", LumaIcon::Settings),
        ];
        let mut nav_rail = LumaNavRail::new(nav_items);
        nav_rail.expanded = true;

        let details_cols: [(&str, &str, f32, f32, bool, bool); 44] = [
            // 基础与身份 (0..=4)
            ("name", "名称", 160., 110., true, false),
            ("pid", "PID", 64., 50., true, true),
            ("status", "状态", 74., 58., true, false),
            ("user", "用户名", 96., 70., true, false),
            ("session", "会话 ID", 66., 54., false, true),
            // CPU 与电源 (5..=9)
            ("cpu", "CPU", 64., 52., true, true),
            ("cpu_time", "CPU 时间", 82., 68., true, true),
            ("cpu_avg", "平均 CPU", 76., 62., false, true),
            ("cycles", "周期", 86., 68., false, true),
            ("power", "电源使用情况", 136., 124., true, false),
            // 内存与页面 (10..=17)
            ("ram", "工作集", 88., 68., true, true),
            ("peak_ram", "峰值工作集", 92., 72., false, true),
            ("ram_delta", "工作集增量", 88., 70., false, true),
            ("commit", "提交大小", 88., 68., true, true),
            ("pf", "页面错误", 84., 66., false, true),
            ("pf_delta", "PF 增量", 74., 60., false, true),
            ("paged_pool", "页面缓冲池", 88., 70., false, true),
            ("np_pool", "NP 池", 78., 62., false, true),
            // I/O 与磁盘 (18..=24)
            ("disk", "磁盘", 84., 66., true, true),
            ("io_read", "I/O 读取", 84., 66., false, true),
            ("io_write", "I/O 写入", 84., 66., false, true),
            ("io_other", "I/O 其他", 84., 66., false, true),
            ("io_read_b", "I/O 读取字节", 98., 76., false, true),
            ("io_write_b", "I/O 写入字节", 98., 76., false, true),
            ("io_other_b", "I/O 其他字节", 98., 76., false, true),
            // GPU 与图形 (25..=28)
            ("gpu", "GPU", 64., 52., true, true),
            ("gpu_engine", "GPU 引擎", 98., 74., true, false),
            ("gpu_ded", "专用 GPU 内存", 104., 80., false, true),
            ("gpu_shr", "共享 GPU 内存", 104., 80., false, true),
            // 句柄、对象与优先级 (29..=36)
            ("handles", "句柄", 64., 50., true, true),
            ("threads", "线程", 60., 48., true, true),
            ("user_obj", "USER 对象", 78., 62., false, true),
            ("gdi_obj", "GDI 对象", 74., 60., false, true),
            ("prio", "优先级", 78., 62., true, false),
            ("base_prio", "基础优先级", 82., 66., false, true),
            ("io_prio", "I/O 优先级", 80., 64., false, false),
            ("mem_prio", "内存优先级", 82., 66., false, true),
            // 安全、平台与路径 (37..=42)
            ("platform", "平台", 62., 50., false, false),
            ("elevated", "已提升", 62., 50., false, false),
            ("uac_virt", "UAC 虚拟化", 86., 68., false, false),
            ("integrity", "完整性级别", 82., 66., false, false),
            ("protected", "受保护", 66., 54., false, false),
            ("path", "映像路径", 220., 120., false, false),
            // 命令行 (43)
            ("cmdline", "命令行", 260., 120., false, false),
        ];
        let mut details_list = LumaListView::new(
            details_cols
                .into_iter()
                .map(|(id, title, w, min_w, vis, right)| {
                    let mut c = LumaListColumn::new(id, title, w)
                        .with_min_width(min_w)
                        .with_visible(vis);
                    if right {
                        c = c.right_aligned();
                    }
                    c
                })
                .collect(),
            vec![],
        );
        details_list.sort_col_idx = Some(5); // CPU 降序
        details_list.sort_asc = false;

        let app_history_list = LumaListView::new(
            vec![
                LumaListColumn::new("app", "名称", 34.).with_min_width(120.),
                LumaListColumn::new("cpu_t", "CPU 时间", 18.).with_min_width(80.),
                LumaListColumn::new("io", "网络 / I/O 流量", 20.).with_min_width(90.),
                LumaListColumn::new("metered", "按流量计费网络", 16.).with_min_width(80.),
                LumaListColumn::new("tile", "磁贴更新", 12.).with_min_width(64.),
            ],
            vec![],
        );

        let startup_list = LumaListView::new(
            vec![
                LumaListColumn::new("name", "名称", 24.).with_min_width(100.),
                LumaListColumn::new("pub", "发布者 / 来源", 16.).with_min_width(80.),
                LumaListColumn::new("state", "状态", 12.).with_min_width(64.),
                LumaListColumn::new("impact", "启动影响", 12.).with_min_width(64.),
                LumaListColumn::new("cmd", "命令行", 36.).with_min_width(120.),
            ],
            vec![],
        );

        let user_list = LumaListView::new(
            vec![
                LumaListColumn::new("user", "用户", 24.).with_min_width(90.),
                LumaListColumn::new("sid", "会话 ID", 10.).with_min_width(56.),
                LumaListColumn::new("state", "状态", 12.).with_min_width(64.),
                LumaListColumn::new("procs", "进程数", 10.).with_min_width(56.),
                LumaListColumn::new("cpu", "CPU", 12.).with_min_width(64.),
                LumaListColumn::new("ram", "内存", 16.).with_min_width(72.),
                LumaListColumn::new("io", "磁盘 / I/O", 16.).with_min_width(72.),
            ],
            vec![],
        );

        let service_list = LumaListView::new(
            vec![
                LumaListColumn::new("name", "名称", 22.).with_min_width(90.),
                LumaListColumn::new("pid", "PID", 8.).with_min_width(52.),
                LumaListColumn::new("desc", "描述", 34.).with_min_width(120.),
                LumaListColumn::new("state", "状态", 12.).with_min_width(64.),
                LumaListColumn::new("start", "启动类型", 12.).with_min_width(64.),
                LumaListColumn::new("grp", "组", 12.).with_min_width(64.),
            ],
            vec![],
        );

        let settings = TaskmgrSettings::default();
        let setting_list = Self::build_setting_list(&settings);

        Self {
            page: TaskmgrPage::Processes,
            page_transition: PageTransition::new(22.0),
            nav_rail,
            title_bar: LumaTitleBar::new("任务管理器", "TM"),
            settings,
            table: Table::default(),
            details_list,
            details_order: vec![],
            details_selected: None,
            history: History::default(),
            perf_device: 0,
            perf_sidebar_scroll: SpringScroll::new(),
            perf_detail_scroll: SpringScroll::new(),
            list_overscroll: RubberBandOverscroll::rest(),
            perf_sidebar_overscroll: RubberBandOverscroll::rest(),
            perf_detail_overscroll: RubberBandOverscroll::rest(),
            sheet_overscroll: RubberBandOverscroll::rest(),
            perf_side_rect: R::new(0., 0., 0., 0.),
            perf_detail_rect: R::new(0., 0., 0., 0.),
            cpu_logical_view: false,
            gpu_split_view: true,
            core_charts: vec![],
            disk_active_charts: vec![],
            disk_charts: vec![],
            disk_total_chart: LumaSparkline::new("磁盘总速率", "MiB/s", 60, 0., 1.)
                .with_accent(Rgba::from_u8(84, 174, 50, 255)),
            net_charts: vec![],
            gpu_charts: vec![],
            gpu_peak_chart: LumaSparkline::new("GPU 总利用率", "%", 60, 0., 100.)
                .with_accent(Rgba::from_u8(168, 85, 247, 255)),
            app_history: vec![],
            app_history_list,
            app_history_acc: HashMap::new(),
            startups: vec![],
            startup_list,
            startup_selected: None,
            startups_loading: false,
            startups_loaded: false,
            startup_enter_at: None,
            startup_first_frame_logged: false,
            startup_icons_logged: false,
            users: vec![],
            user_list,
            user_selected: None,
            services: vec![],
            service_list,
            service_selected: None,
            services_loaded: false,
            setting_list,
            search: TextFieldState::new(96),
            dark: true,
            paused: false,
            interval: 1000,
            cursor: None,
            toolbar_motion:Default::default(),
            pressed: None,
            pressed_key: None,
            luma_menu: LumaMenu::default(),
            menu_target_key: None,
            dialog: LumaDialog::default(),
            dialog_state: None,
            affinity: None,
            toasts: LumaToastStack::default(),
            sheet: None,
            hits: vec![],
            collapsed_groups: HashSet::new(),
            proc_group_rows: vec![],
            suspended_keys: HashSet::new(),
            picking_window: false,
            ripples: RipplePool::default(),
            particles: ParticleBurst::default(),
            track: None,
            drag_offset: None,
            last_w: 1180.,
            last_h: 760.,
        }
    }
}

impl View {
    fn build_setting_list(s: &TaskmgrSettings) -> LumaSettingList {
        let speed_idx = match s.interval_ms {
            0..=600 => 0,
            601..=1400 => 1,
            _ => 2,
        };
        LumaSettingList::new(vec![
            LumaSettingItem::segmented("theme", "主题", "选择任务管理器的外观",
                vec!["跟随 Luma".into(), "浅色".into(), "深色".into()],
                if s.follow_theme { 0 } else if s.dark { 2 } else { 1 })
                .decorated("外观与动效", LumaIcon::FocusMoon),
            LumaSettingItem::segmented("motion", "动效", "控制页面切换与滚动动画",
                vec!["减弱".into(), "标准".into(), "流畅".into()], s.motion_mode.min(2))
                .decorated("", LumaIcon::ControlCenter),
            LumaSettingItem::segmented("default_page", "起始页", "下次启动时打开",
                vec!["进程".into(), "性能".into(), "详细信息".into(), "服务".into()],
                match s.default_page { 1 => 1, 5 => 2, 6 => 3, _ => 0 })
                .decorated("启动与更新", LumaIcon::ViewGrid),
            LumaSettingItem::segmented("speed", "更新间隔", "间隔越长，采样开销越低",
                vec!["0.5 秒".into(), "1 秒".into(), "2 秒".into()], speed_idx)
                .decorated("", LumaIcon::Refresh),
            LumaSettingItem::toggle("group_by_type", "按类型分组", "分开显示应用、后台进程和系统进程", s.group_by_type)
                .decorated("进程与窗口", LumaIcon::Sort),
            LumaSettingItem::toggle("always_on_top", "窗口置顶", "让任务管理器保持在其他窗口上方", s.always_on_top)
                .decorated("", LumaIcon::Up),
            LumaSettingItem::toggle("hide_min", "最小化到托盘", "点击托盘图标恢复窗口", s.hide_when_minimized)
                .decorated("", LumaIcon::ShowDesktop),
        ])
    }

    pub fn sync_settings_ui(&mut self) {
        set_global_motion_level(self.settings.motion_mode as u8);
        self.setting_list.sync(Self::build_setting_list(&self.settings));
    }

    pub fn switch_page(&mut self, page: TaskmgrPage) {
        if self.page == page {
            return;
        }
        let dir = if page.index() >= self.page.index() { 1 } else { -1 };
        self.page = page;
        if page == TaskmgrPage::Startup {
            self.startup_enter_at = Some(std::time::Instant::now());
            self.startup_first_frame_logged = false;
            self.startup_icons_logged = false;
        }
        self.nav_rail.select(page.index(), R::new(8.0, 52.0, self.nav_rail.width_dip(), (self.last_h - 60.0).max(160.0)));
        self.page_transition.trigger(dir as f32);
        self.luma_menu.close();
        self.search.set_focused(false);
        self.rebuild_active_page_rows();
    }

    /// 仅当前页面显示命令行列时才采集进程命令行，避免无谓读取参数。
    pub fn wants_cmdline(&self) -> bool {
        let visible = |lv: &LumaListView| {
            lv.columns
                .iter()
                .find(|c| c.id == "cmdline")
                .is_some_and(|c| c.visible)
        };
        match self.page {
            TaskmgrPage::Processes => visible(&self.table.list),
            TaskmgrPage::Details => visible(&self.details_list),
            _ => false,
        }
    }

    pub fn push_toast(&mut self, title: &str, body: &str, tone: ToastTone) {
        self.toasts.push(title, body, tone, None, 3.2);
    }

    pub fn selected_index(&self) -> Option<usize> {
        self.table
            .index(self.table.selected?)
            .map(|i| self.table.order[i])
    }

    pub fn select_process_key(&mut self, key: Key) {
        self.table.selected = Some(key);
        self.details_selected = Some(key);
        self.table.list.selected_ids = vec![format!("{}-{}", key.pid, key.born)];
        self.details_list.selected_ids = vec![format!("det-{}", key.pid)];
    }

    pub fn parent(&self) -> Option<Key> {
        let i = self.selected_index()?;
        self.table.tree.parent[i].map(|idx| self.table.data.tasks[idx].key)
    }

    pub fn dismiss(&mut self) {
        self.cancel();
        self.hits.clear();
        self.luma_menu.close();
        self.menu_target_key = None;
        self.sheet = None;
        self.affinity = None;
        if self.dialog.is_visible() {
            self.dialog.close();
            self.dialog_state = None;
        }
    }

    pub fn open_run_dialog(&mut self) {
        self.luma_menu.close();
        self.dialog_state = Some(DialogState::RunNewTask);
        self.dialog.open_prompt(
            "运行新任务",
            "输入程序、文件夹、文档或命令行（如 cmd / notepad / wt）：",
            "例如 notepad.exe",
            "",
            "运行",
        );
        self.dialog.enable_prompt_editing_limit(32767);
    }

    pub fn open_run_context_menu(&mut self, origin: (f32, f32), has_clipboard: bool) {
        let items = self
            .dialog
            .prompt_input
            .as_ref()
            .map(|f| f.context_menu_items_with_undo("run_tf", has_clipboard))
            .unwrap_or_default();
        self.luma_menu.show(
            origin.0,
            origin.1,
            R::new(0., 0., self.last_w, self.last_h),
            "编辑",
            items,
        );
    }

    pub fn open_end_dialog(&mut self, plan: EndPlan, tree: bool) {
        let Some(root) = plan.targets.first().cloned() else {
            return;
        };
        let requires_ack = plan.requires_ack;
        let critical: Vec<&EndTarget> = plan
            .targets
            .iter()
            .filter(|t| t.risk == EndRisk::Critical)
            .collect();
        let has_explorer = plan.targets.iter().any(|t| t.risk == EndRisk::Explorer);
        let has_system = plan
            .targets
            .iter()
            .any(|t| t.risk == EndRisk::SystemComponent);
        let mut lines: Vec<String> = Vec::new();
        let title = if tree {
            let children = plan.targets.len().saturating_sub(1);
            lines.push(format!(
                "将结束「{}」(PID {}) 及其 {children} 个已核验子进程，共 {} 个进程。",
                root.name,
                root.key.pid,
                plan.targets.len()
            ));
            lines.push("未保存的数据将会丢失。".into());
            if plan.skipped > 0 {
                lines.push(format!(
                    "另有 {} 个子进程无法核验、受系统保护或属于其他会话，不会结束。",
                    plan.skipped
                ));
            }
            if has_explorer {
                lines.push("其中包含 Explorer，结束可能影响桌面、任务栏、开始菜单与文件操作。".into());
            }
            if has_system {
                lines.push("其中包含系统组件，结束可能影响相关系统功能与稳定性。".into());
            }
            if !critical.is_empty() {
                lines.push(
                    "以下关键进程将被结束，可能导致蓝屏、系统重启或未保存数据丢失：".into(),
                );
                for target in critical.iter().take(10) {
                    lines.push(format!("  {} (PID {})", target.name, target.key.pid));
                }
                if critical.len() > 10 {
                    lines.push(format!(
                        "  另有 {} 个关键进程，共 {} 个。",
                        critical.len() - 10,
                        critical.len()
                    ));
                }
            }
            if requires_ack {
                "结束关键进程树？"
            } else {
                "结束进程树？"
            }
        } else {
            match root.risk {
                EndRisk::Critical => {
                    lines.push(format!(
                        "即将结束关键系统进程「{}」(PID {})。",
                        root.name, root.key.pid
                    ));
                    lines.push("结束关键进程可能导致蓝屏、系统重启或未保存数据丢失。".into());
                    lines.push("必须勾选下方风险确认后才能执行，默认取消。".into());
                    "结束关键进程？"
                }
                EndRisk::Explorer => {
                    lines.push(format!(
                        "即将结束 Explorer「{}」(PID {})。",
                        root.name, root.key.pid
                    ));
                    lines.push(
                        "Explorer 是 Windows 桌面外壳，结束可能影响桌面、任务栏、开始菜单与文件操作。"
                            .into(),
                    );
                    lines.push("系统通常会尝试自动重启 Explorer；未保存的数据可能会丢失。".into());
                    "结束 Explorer 进程？"
                }
                EndRisk::SystemComponent => {
                    lines.push(format!(
                        "即将结束系统组件「{}」(PID {})。",
                        root.name, root.key.pid
                    ));
                    lines.push(
                        "结束该组件可能影响系统、桌面、任务栏或 Dock 的相关功能与稳定性。".into(),
                    );
                    lines.push("未保存的数据可能会丢失。".into());
                    "结束系统组件？"
                }
                EndRisk::Normal => {
                    lines.push(format!(
                        "确定要终止「{}」(PID {}) 吗？",
                        root.name, root.key.pid
                    ));
                    lines.push("未保存的数据将会丢失。".into());
                    "结束任务？"
                }
            }
        };
        let message = lines.join("\n");
        let confirm = if tree { "结束进程树" } else { "结束任务" };
        let ack_label = if tree {
            "我已了解关键进程的蓝屏、重启与数据丢失风险"
        } else {
            "我已了解蓝屏、重启或数据丢失风险，仍要结束"
        };
        self.dialog_state = Some(if tree {
            DialogState::EndTree(plan)
        } else {
            DialogState::EndTask(plan)
        });
        if requires_ack {
            self.dialog
                .open_guarded_ack(title, message, ack_label, confirm);
        } else {
            self.dialog.open_guarded(title, message, confirm);
        }
    }

    pub fn open_user_dialog(&mut self, session_id: u32, user: String, logoff: bool) {
        if logoff {
            self.dialog_state = Some(DialogState::UserLogoff(session_id, user.clone()));
            self.dialog.open_danger(
                "注销用户会话",
                format!("确定要注销会话 #{session_id}（{user}）吗？该会话内所有未保存工作将会丢失。"),
                "注销",
            );
        } else {
            self.dialog_state = Some(DialogState::UserDisconnect(session_id, user.clone()));
            self.dialog.open_danger(
                "断开用户会话",
                format!("确定要断开会话 #{session_id}（{user}）的连接吗？"),
                "断开连接",
            );
        }
    }

    pub fn open_process_menu(&mut self, key: Key, origin: (f32, f32)) {
        self.cancel();
        self.search.set_focused(false);
        self.select_process_key(key);
        let Some(task) = self.table.data.tasks.iter().find(|t| t.key == key) else {
            return;
        };
        let has_path = task.path.is_some();
        let allowed = task.allowed;
        let suspended = task.suspended || self.suspended_keys.contains(&key);
        let suspend_label = if suspended { "恢复进程" } else { "挂起进程" };
        let eff_label = if task.efficiency_mode {
            "关闭效率模式"
        } else {
            "开启效率模式"
        };
        let prio = task.priority;
        let prio_item = |val: u32, label: &str| {
            let text = if prio == val {
                format!("✓ {label}")
            } else {
                format!("   {label}")
            };
            LumaMenuItem::action_owned(format!("prio:{val}"), text, "")
        };

        let items = vec![
            LumaMenuItem::action_owned("switch_to", "切换到", ""),
            LumaMenuItem::separator(),
            LumaMenuItem::danger_owned("end", "结束任务", "Del"),
            LumaMenuItem::danger_owned("end_tree", "结束进程树", ""),
            LumaMenuItem::action_owned(
                if suspended { "suspend_off" } else { "suspend_on" },
                suspend_label,
                "",
            )
            .with_disabled(!allowed),
            LumaMenuItem::action_owned("restart_proc", "重新启动进程", "")
                .with_disabled(!allowed || !has_path),
            LumaMenuItem::separator(),
            LumaMenuItem::action_owned(
                if task.efficiency_mode { "eff_off" } else { "eff_on" },
                eff_label,
                "",
            )
            .with_disabled(!allowed),
            LumaMenuItem::submenu(
                "设置优先级",
                vec![
                    prio_item(0x0000_0100, "实时"),
                    prio_item(0x0000_0080, "高"),
                    prio_item(0x0000_8000, "高于正常"),
                    prio_item(0x0000_0020, "正常"),
                    prio_item(0x0000_4000, "低于正常"),
                    prio_item(0x0000_0040, "低"),
                ],
            )
            .with_disabled(!allowed),
            LumaMenuItem::action_owned("affinity", "设置相关性…", "").with_disabled(!allowed),
            LumaMenuItem::action_owned("dump", "创建内存转储文件", "").with_disabled(!allowed),
            LumaMenuItem::action_owned("wait_chain", "分析等待链", ""),
            LumaMenuItem::separator(),
            LumaMenuItem::action_owned("goto_details", "转到详细信息", ""),
            LumaMenuItem::action_owned("goto_services", "转到服务", ""),
            LumaMenuItem::action_owned("reveal", "在进程树中显示", ""),
            LumaMenuItem::action_owned("copy_pid", "复制 PID", ""),
            LumaMenuItem::action_owned("copy_path", "复制文件路径", "").with_disabled(!has_path),
            LumaMenuItem::action_owned("folder", "打开文件所在位置", "Ctrl+O").with_disabled(!has_path),
            LumaMenuItem::action_owned("search_online", "联机搜索", ""),
            LumaMenuItem::separator(),
            LumaMenuItem::action_owned("props", "进程属性", "Enter"),
        ];
        self.menu_target_key = Some(key);
        self.luma_menu.show(
            origin.0,
            origin.1,
            R::new(0., 0., self.last_w, self.last_h),
            format!("{} (PID {})", task.name, task.key.pid),
            items,
        );
    }

    pub fn open_startup_menu(&mut self, idx: usize, origin: (f32, f32)) {
        let Some(entry) = self.startups.get(idx) else {
            return;
        };
        self.startup_selected = Some(idx);
        let toggle_label = if entry.enabled { "禁用" } else { "启用" };
        let items = vec![
            LumaMenuItem::action_owned(format!("boot_toggle:{idx}"), toggle_label, ""),
            LumaMenuItem::action_owned(format!("boot_folder:{idx}"), "打开文件所在位置", ""),
            LumaMenuItem::action_owned(format!("boot_search:{}", entry.name), "联机搜索", ""),
        ];
        self.luma_menu.show(
            origin.0,
            origin.1,
            R::new(0., 0., self.last_w, self.last_h),
            entry.name.clone(),
            items,
        );
    }

    pub fn open_user_menu(&mut self, sid: u32, origin: (f32, f32)) {
        let Some(u) = self.users.iter().find(|u| u.session_id == sid) else {
            return;
        };
        self.user_selected = Some(sid);
        let items = vec![
            LumaMenuItem::action_owned(format!("user_disc:{sid}"), "断开连接", ""),
            LumaMenuItem::danger_owned(format!("user_logoff:{sid}"), "注销", ""),
        ];
        self.luma_menu.show(
            origin.0,
            origin.1,
            R::new(0., 0., self.last_w, self.last_h),
            format!("{} (会话 {})", u.user, sid),
            items,
        );
    }

    pub fn open_service_menu(&mut self, name: &str, origin: (f32, f32)) {
        let Some(svc) = self.services.iter().find(|s| s.name == name) else {
            return;
        };
        self.service_selected = Some(svc.name.clone());
        let mut items = vec![
            LumaMenuItem::action_owned(format!("svc_start:{}", svc.name), "启动", "")
                .with_disabled(svc.running),
            LumaMenuItem::action_owned(format!("svc_stop:{}", svc.name), "停止", "")
                .with_disabled(!svc.running),
            LumaMenuItem::action_owned(format!("svc_restart:{}", svc.name), "重新启动", "")
                .with_disabled(!svc.running),
            LumaMenuItem::separator(),
        ];
        if svc.pid > 0 {
            items.push(LumaMenuItem::action_owned(
                format!("svc_details:{}", svc.pid),
                "转到详细信息",
                "",
            ));
        }
        items.push(LumaMenuItem::action_owned(
            format!("svc_search:{}", svc.name),
            "联机搜索",
            "",
        ));
        items.push(LumaMenuItem::action_owned("open_services_msc", "打开服务管理器 (services.msc)", ""));
        self.luma_menu.show(
            origin.0,
            origin.1,
            R::new(0., 0., self.last_w, self.last_h),
            svc.display_name.clone(),
            items,
        );
    }

    pub fn open_gpu_slot_menu(&mut self, gpu_idx: usize, slot_idx: usize, origin: (f32, f32)) {
        self.cancel();
        let anchor = self
            .hits
            .iter()
            .rev()
            .find_map(|(r, a)| {
                (*a == Action::GpuSlotMenu(gpu_idx, slot_idx)).then_some((r.x, r.bottom() + 4.0))
            })
            .unwrap_or(origin);
        let cur = self
            .gpu_charts
            .get(gpu_idx)
            .and_then(|g| g.slots.get(slot_idx).copied())
            .unwrap_or(slot_idx.min(6));
        let items: Vec<LumaMenuItem> = GPU_ENGINE_NAMES
            .iter()
            .enumerate()
            .map(|(ei, &label)| {
                let txt = if ei == cur {
                    format!("✓ {label}")
                } else {
                    format!("   {label}")
                };
                LumaMenuItem::action_owned(format!("gpu_slot:{gpu_idx}:{slot_idx}:{ei}"), txt, "")
            })
            .collect();
        self.luma_menu.show(
            anchor.0,
            anchor.1,
            R::new(0., 0., self.last_w, self.last_h),
            "选择 GPU 引擎",
            items,
        );
    }

    pub fn open_search_context_menu(&mut self, origin: (f32, f32), has_clipboard: bool) {
        self.cancel();
        self.search.set_focused(true);
        let items = self.search.context_menu_items("search_tf", has_clipboard);
        self.luma_menu.show(
            origin.0,
            origin.1,
            R::new(0., 0., self.last_w, self.last_h),
            "文本编辑",
            items,
        );
    }

    pub fn open_column_header_menu(&mut self, origin: (f32, f32)) {
        self.cancel();
        self.menu_target_key = None;
        let is_proc = self.page == TaskmgrPage::Processes;
        let is_details_page = self.page == TaskmgrPage::Details;
        let show_pct = self.table.show_percent_values;
        let Some(lv) = self.active_list_mut() else {
            return;
        };
        let is_details = is_details_page && lv.columns.len() >= 44;
        let mut items: Vec<LumaMenuItem> = if is_details {
            let groups: [(&str, std::ops::Range<usize>); 8] = [
                ("基础与身份", 1..5),
                ("CPU 与电源", 5..10),
                ("内存与页面", 10..18),
                ("I/O 与磁盘", 18..25),
                ("GPU 与图形", 25..29),
                ("句柄与优先级", 29..37),
                ("安全与映像", 37..43),
                ("命令行", 43..44),
            ];
            groups
                .into_iter()
                .map(|(title, range)| {
                    let sub = range
                        .filter_map(|ci| {
                            let col = lv.columns.get(ci)?;
                            let label = if col.visible {
                                format!("✓ {}", col.title)
                            } else {
                                format!("   {}", col.title)
                            };
                            Some(LumaMenuItem::action_owned(format!("col_toggle:{ci}"), label, ""))
                        })
                        .collect();
                    LumaMenuItem::submenu(title, sub)
                })
                .collect()
        } else {
            lv.columns
                .iter()
                .enumerate()
                .skip(if is_proc { 1 } else { 0 })
                .map(|(ci, col)| {
                    let label = if col.visible {
                        format!("✓ {}", col.title)
                    } else {
                        format!("   {}", col.title)
                    };
                    LumaMenuItem::action_owned(format!("col_toggle:{ci}"), label, "")
                })
                .collect()
        };
        items.push(LumaMenuItem::separator());
        if is_proc {
            items.push(LumaMenuItem::submenu(
                "资源值(V)",
                vec![
                    LumaMenuItem::action_owned(
                        "res_val:0",
                        if !show_pct { "✓ 数值" } else { "   数值" },
                        "",
                    ),
                    LumaMenuItem::action_owned(
                        "res_val:1",
                        if show_pct { "✓ 百分比" } else { "   百分比" },
                        "",
                    ),
                ],
            ));
        }
        items.push(LumaMenuItem::action_owned("col_reset_widths", "重置列宽", ""));
        self.luma_menu.show(
            origin.0,
            origin.1,
            R::new(0., 0., self.last_w, self.last_h),
            "选择显示的列",
            items,
        );
    }

    pub fn menu_action_from_id(&self, id: &str) -> Option<Action> {
        if let Some(rest) = id.strip_prefix("col_toggle:") {
            rest.parse::<usize>().ok().map(Action::ToggleColumn)
        } else if id == "col_reset_widths" {
            Some(Action::ResetColumnWidths)
        } else if id == "res_val:0" {
            Some(Action::ResourceValueMode(false))
        } else if id == "res_val:1" {
            Some(Action::ResourceValueMode(true))
        } else if id == "switch_to" {
            Some(Action::SwitchTo)
        } else if id == "end" {
            Some(Action::End)
        } else if id == "end_tree" {
            Some(Action::EndTree)
        } else if id == "suspend_on" {
            Some(Action::Suspend(true))
        } else if id == "suspend_off" {
            Some(Action::Suspend(false))
        } else if id == "restart_proc" {
            Some(Action::RestartProcess)
        } else if id == "eff_on" {
            Some(Action::Efficiency(true))
        } else if id == "eff_off" {
            Some(Action::Efficiency(false))
        } else if let Some(rest) = id.strip_prefix("prio:") {
            rest.parse::<u32>().ok().map(Action::Priority)
        } else if id == "affinity" {
            Some(Action::AffinityOpen)
        } else if id == "dump" {
            Some(Action::CreateDump)
        } else if id == "wait_chain" {
            Some(Action::WaitChain)
        } else if id == "goto_details" {
            self.menu_target_key.map(|k| Action::GoToDetails(k.pid))
        } else if id == "goto_services" {
            self.menu_target_key.map(|k| Action::GoToServices(k.pid))
        } else if id == "reveal" {
            Some(Action::Reveal)
        } else if id == "copy_pid" {
            Some(Action::CopyPid)
        } else if id == "copy_path" {
            Some(Action::CopyPath)
        } else if id == "folder" {
            Some(Action::Folder)
        } else if id == "search_online" {
            self.table
                .current()
                .map(|t| Action::OnlineSearch(t.name.clone()))
        } else if id == "props" {
            Some(Action::Properties)
        } else if let Some(rest) = id.strip_prefix("boot_toggle:") {
            rest.parse::<usize>().ok().map(Action::StartupToggle)
        } else if let Some(rest) = id.strip_prefix("boot_folder:") {
            rest.parse::<usize>().ok().map(Action::StartupFolder)
        } else if let Some(q) = id.strip_prefix("boot_search:") {
            Some(Action::OnlineSearch(q.to_string()))
        } else if let Some(rest) = id.strip_prefix("user_disc:") {
            rest.parse::<u32>().ok().map(Action::UserDisconnect)
        } else if let Some(rest) = id.strip_prefix("user_logoff:") {
            rest.parse::<u32>().ok().map(Action::UserLogoff)
        } else if let Some(name) = id.strip_prefix("svc_start:") {
            Some(Action::ServiceStart(name.to_string()))
        } else if let Some(name) = id.strip_prefix("svc_stop:") {
            Some(Action::ServiceStop(name.to_string()))
        } else if let Some(name) = id.strip_prefix("svc_restart:") {
            Some(Action::ServiceRestart(name.to_string()))
        } else if let Some(pid) = id.strip_prefix("svc_details:") {
            pid.parse::<u32>().ok().map(Action::GoToDetails)
        } else if let Some(q) = id.strip_prefix("svc_search:") {
            Some(Action::OnlineSearch(q.to_string()))
        } else if id == "open_services_msc" {
            Some(Action::OpenServicesMsc)
        } else if let Some(rest) = id.strip_prefix("gpu_slot:") {
            let parts: Vec<usize> = rest.split(':').filter_map(|s| s.parse().ok()).collect();
            (parts.len() == 3).then(|| Action::GpuSlotSet(parts[0], parts[1], parts[2]))
        } else if id == "run_tf:cut" {
            Some(Action::RunTextOp(0))
        } else if id == "run_tf:copy" {
            Some(Action::RunTextOp(1))
        } else if id == "run_tf:paste" {
            Some(Action::RunTextOp(2))
        } else if id == "run_tf:select_all" {
            Some(Action::RunTextOp(3))
        } else if id == "run_tf:clear" {
            Some(Action::RunTextOp(4))
        } else if id == "run_tf:undo" {
            Some(Action::RunTextOp(5))
        } else if id == "run_tf:redo" {
            Some(Action::RunTextOp(6))
        } else if id == "search_tf:cut" {
            Some(Action::SearchTextOp(0))
        } else if id == "search_tf:copy" {
            Some(Action::SearchTextOp(1))
        } else if id == "search_tf:paste" {
            Some(Action::SearchTextOp(2))
        } else if id == "search_tf:select_all" {
            Some(Action::SearchTextOp(3))
        } else if id == "search_tf:clear" {
            Some(Action::SearchTextOp(4))
        } else {
            None
        }
    }

    pub fn keyboard_menu(&mut self) {
        if let Some(key) = self.table.selected {
            let origin = self
                .hits
                .iter()
                .find_map(|(r, a)| (*a == Action::Row(key)).then_some((r.x + 120., r.y + r.h * 0.6)))
                .unwrap_or((160., 220.));
            self.cursor = None;
            self.open_process_menu(key, origin);
        }
    }

    pub fn inspect(&mut self, tab: Tab) {
        if self.sheet.is_none() {
            let Some(task) = self.table.current() else {
                return;
            };
            self.sheet = Some(Sheet::new(task));
        }
        if let Some(s) = &mut self.sheet {
            s.switch(tab);
        }
        self.cancel();
        self.hits.clear();
        self.luma_menu.close();
        self.search.set_focused(false);
    }

    pub fn receive(&mut self, sample: Sample) {
        self.history.push(&sample);
        self.sync_perf_charts(&sample);
        self.accumulate_app_history(&sample);

        let selected_key = self.table.selected;
        let mut sample = sample;
        let live_keys: HashSet<Key> = sample.tasks.iter().map(|t| t.key).collect();
        self.suspended_keys.retain(|k| live_keys.contains(k));
        for t in &mut sample.tasks {
            t.suspended = self.suspended_keys.contains(&t.key);
        }
        self.table.data = sample;
        self.users = crate::sample::list_user_sessions(&self.table.data.tasks);

        self.rebuild_active_page_rows();

        if let Some(target) = self.menu_target_key {
            if !self.table.data.tasks.iter().any(|t| t.key == target) {
                self.luma_menu.close();
                self.menu_target_key = None;
            }
        }
        if self.table.selected.is_none() && selected_key.is_some() {
            self.luma_menu.close();
        }
        if let Some(sheet) = &mut self.sheet {
            let key = sheet.task.key;
            let live = self.table.data.tasks.iter().find(|t| t.key == key);
            sheet.update(live);
            if sheet.exited {
                self.luma_menu.close();
            }
        }
    }

    fn sync_perf_charts(&mut self, s: &Sample) {
        let cores = &s.perf.per_core_cpu;
        if self.core_charts.len() != cores.len() {
            self.core_charts = (0..cores.len())
                .map(|i| LumaSparkline::new(format!("CPU {i}"), "%", 60, 0., 100.))
                .collect();
        }
        for (chart, &val) in self.core_charts.iter_mut().zip(cores.iter()) {
            chart.push_sample(val);
        }

        if self.disk_active_charts.len() != s.perf.disks.len() {
            self.disk_active_charts = s
                .perf
                .disks
                .iter()
                .map(|_| {
                    LumaSparkline::new("活动时间", "%", 60, 0., 100.)
                        .with_accent(Rgba::from_u8(84, 174, 50, 255))
                })
                .collect();
        }
        for (chart, disk) in self.disk_active_charts.iter_mut().zip(s.perf.disks.iter()) {
            chart.push_sample(disk.active_pct as f32);
        }

        if self.disk_charts.len() != s.perf.disks.len() {
            self.disk_charts = s
                .perf
                .disks
                .iter()
                .map(|_| {
                    LumaSparkline::new("磁盘传输速率", "MiB/s", 60, 0., 1.)
                        .with_accent(Rgba::from_u8(84, 174, 50, 255))
                        .with_secondary_curve(Rgba::from_u8(152, 212, 92, 255))
                })
                .collect();
        }
        for (chart, disk) in self.disk_charts.iter_mut().zip(s.perf.disks.iter()) {
            let r_mib = (disk.read_bps / MIB) as f32;
            let w_mib = (disk.write_bps / MIB) as f32;
            chart.max_val = chart.max_val.max(r_mib.max(w_mib));
            chart.push_dual_sample(r_mib, w_mib);
            chart.max_val = (chart.peak() * 1.15).max(0.5);
        }

        if self.net_charts.len() != s.perf.nets.len() {
            self.net_charts = s
                .perf
                .nets
                .iter()
                .map(|n| {
                    LumaSparkline::new(n.name.clone(), "Kbps", 60, 0., 100.)
                        .with_accent(Rgba::from_u8(90, 169, 255, 255))
                        .with_secondary_curve(Rgba::from_u8(157, 117, 245, 255))
                })
                .collect();
        }
        for (chart, net) in self.net_charts.iter_mut().zip(s.perf.nets.iter()) {
            let rx = (net.rx_bps * 8.0 / 1000.0) as f32;
            let tx = (net.tx_bps * 8.0 / 1000.0) as f32;
            chart.max_val = chart.max_val.max(rx.max(tx));
            chart.push_dual_sample(rx, tx);
            chart.max_val = (chart.peak() * 1.15).max(100.0);
        }

        if self.gpu_charts.iter().map(|c| c.luid).ne(s.perf.gpus.iter().map(|g| g.luid)) {
            let gpu_col = Rgba::from_u8(168, 85, 247, 255);
            let mem_col = Rgba::from_u8(157, 117, 245, 255);
            self.gpu_charts = s
                .perf
                .gpus
                .iter()
                .map(|g| {
                    let ded_gb = (g.vram_dedicated_mb as f32 / 1024.0).max(0.5);
                    let shr_gb = (g.vram_shared_mb as f32 / 1024.0).max(0.5);
                    GpuChartSet {
                        luid: g.luid,
                        overall: LumaSparkline::new(g.name.clone(), "%", 60, 0., 100.).with_accent(gpu_col),
                        engines: [
                            LumaSparkline::new("3D", "%", 60, 0., 100.).with_accent(gpu_col).with_title_dropdown(true),
                            LumaSparkline::new("Copy", "%", 60, 0., 100.).with_accent(gpu_col).with_title_dropdown(true),
                            LumaSparkline::new("Video Encode", "%", 60, 0., 100.).with_accent(gpu_col).with_title_dropdown(true),
                            LumaSparkline::new("Video Decode", "%", 60, 0., 100.).with_accent(gpu_col).with_title_dropdown(true),
                            LumaSparkline::new("Video Processing", "%", 60, 0., 100.).with_accent(gpu_col).with_title_dropdown(true),
                            LumaSparkline::new("Compute", "%", 60, 0., 100.).with_accent(gpu_col).with_title_dropdown(true),
                            LumaSparkline::new("GDI Render", "%", 60, 0., 100.).with_accent(gpu_col).with_title_dropdown(true),
                        ],
                        slots: [0, 1, 2, 3],
                        vram_dedicated: LumaSparkline::new("专用 GPU 内存", "GB", 60, 0., ded_gb).with_accent(mem_col),
                        vram_shared: LumaSparkline::new("共享 GPU 内存", "GB", 60, 0., shr_gb).with_accent(mem_col),
                    }
                })
                .collect();
        }
        for (set, gpu) in self.gpu_charts.iter_mut().zip(s.perf.gpus.iter()) {
            set.overall.push_optional(gpu.util_pct);
            for (ch, &v) in set.engines.iter_mut().zip(gpu.engines.iter()) {
                ch.push_optional(v);
            }
            for (chart, total, used) in [
                (&mut set.vram_dedicated, gpu.vram_dedicated_mb, gpu.dedicated_bytes),
                (&mut set.vram_shared, gpu.vram_shared_mb, gpu.shared_bytes),
            ] {
                chart.max_val = (total as f32 / 1024.).max(1. / 1024.);
                chart.push_optional(used.map(|v| v as f32 / 1073741824.));
            }
        }

        // 顶栏磁盘总吞吐（所有物理磁盘读+写之和）
        let total_disk_mib: f32 = s
            .perf
            .disks
            .iter()
            .map(|d| ((d.read_bps + d.write_bps) / MIB) as f32)
            .sum();
        self.disk_total_chart.max_val = self.disk_total_chart.max_val.max(total_disk_mib);
        self.disk_total_chart.push_sample(total_disk_mib);
        self.disk_total_chart.max_val = (self.disk_total_chart.peak() * 1.15).max(0.5);

        self.gpu_peak_chart.push_optional(s.perf.busiest_gpu());
    }

    fn accumulate_app_history(&mut self, s: &Sample) {
        let mut current: HashMap<String, (f64, u64, Option<String>)> = HashMap::new();
        for t in &s.tasks {
            if t.group == ProcessGroup::App || t.cpu_total_secs > 0.2 {
                let e = current.entry(t.name.clone()).or_insert((0.0, 0, None));
                e.0 += t.cpu_total_secs;
                e.1 = e.1.saturating_add(t.io_total_bytes);
                if e.2.is_none() {
                    e.2 = t.path.as_ref().map(|p| p.to_string_lossy().into_owned());
                }
            }
        }
        for (k, v) in current {
            let entry = self.app_history_acc.entry(k).or_insert((0.0, 0, None));
            entry.0 = entry.0.max(v.0);
            entry.1 = entry.1.max(v.1);
            if entry.2.is_none() && v.2.is_some() {
                entry.2 = v.2;
            }
        }
        let mut list: Vec<AppHistoryEntry> = self
            .app_history_acc
            .iter()
            .map(|(name, (cpu_secs, io_bytes, path))| AppHistoryEntry {
                name: name.clone(),
                path: path.clone(),
                cpu_secs: *cpu_secs,
                io_bytes: *io_bytes,
                metered_bytes: 0,
                tile_updates: 0,
            })
            .collect();
        list.sort_by(|a, b| b.cpu_secs.partial_cmp(&a.cpu_secs).unwrap_or(std::cmp::Ordering::Equal));
        self.app_history = list;
    }

    pub fn rebuild_active_page_rows(&mut self) {
        let q = self.search.text.trim().to_lowercase();
        let cpu_str = percent(self.table.data.cpu);
        let mem_str = self
            .table
            .data
            .memory
            .map(|(u, a)| {
                format!(
                    "{:.0}% ({:.1}/{:.1} GB)",
                    if a > 0 { u as f64 * 100. / a as f64 } else { 0.0 },
                    u as f64 / GIB,
                    a as f64 / GIB
                )
            })
            .unwrap_or_else(|| "—".into());
        let io = self.table.data.io();

        // Always keep table.refresh updated for tree/properties
        self.table.refresh(&q);
        // Update column sub_titles with live totals (Win10/11 Process table style)
        if self.table.list.columns.len() >= 15 {
            self.table.list.columns[0].sub_title = Some(format!("{} 个进程", self.table.order.len()));
            self.table.list.columns[7].sub_title = Some(cpu_str.clone());
            self.table.list.columns[8].sub_title = Some(
                self.table
                    .data
                    .memory_pct()
                    .map(|p| format!("{p:.0}%"))
                    .unwrap_or_else(|| "—".into()),
            );
            let total_disk_bps: f64 = self.table.data.perf.disks.iter().map(|d| d.read_bps + d.write_bps).sum();
            let disk_sub = if total_disk_bps > 0.0 {
                speed(Some(total_disk_bps))
            } else {
                speed(io.map(|(r, w)| r + w))
            };
            self.table.list.columns[9].sub_title = Some(disk_sub);
            let total_net_bps: f64 = self.table.data.perf.nets.iter().map(|n| n.rx_bps + n.tx_bps).sum();
            self.table.list.columns[10].sub_title = Some(net_speed(total_net_bps));
            self.table.list.columns[11].sub_title = Some(gpu_percent(self.table.data.perf.busiest_gpu()));
        }

        let _ = &mem_str;
        self.title_bar.subtitle = None;

        // If group_by_type is active and tree view is off on Processes page, build grouped rows
        if self.page == TaskmgrPage::Processes && self.settings.group_by_type && !self.table.tree.active {
            let mut grouped: [Vec<usize>; 3] = [Vec::new(), Vec::new(), Vec::new()];
            for &idx in &self.table.order {
                let g = match self.table.data.tasks[idx].group {
                    ProcessGroup::App => 0,
                    ProcessGroup::Background => 1,
                    ProcessGroup::Windows => 2,
                };
                grouped[g].push(idx);
            }
            let mut rows = Vec::new();
            let mut row_keys: Vec<Option<Key>> = Vec::new();
            for (g_idx, grp_indices) in grouped.iter().enumerate() {
                if grp_indices.is_empty() {
                    continue;
                }
                let grp_enum = match g_idx {
                    0 => ProcessGroup::App,
                    1 => ProcessGroup::Background,
                    _ => ProcessGroup::Windows,
                };
                let collapsed = self.collapsed_groups.contains(&g_idx);
                let grp_cpu: f64 = grp_indices.iter().filter_map(|&i| self.table.data.tasks[i].cpu).sum();
                let grp_ram: u64 = grp_indices.iter().filter_map(|&i| self.table.data.tasks[i].ram).sum();
                let total_ram = self.table.data.memory.map(|(_, all)| all).unwrap_or(0);
                let show_pct = self.table.show_percent_values;
                let grp_ram_txt = if show_pct && total_ram > 0 {
                    format!("{:.1}%", grp_ram as f64 * 100.0 / total_ram as f64)
                } else {
                    size(Some(grp_ram))
                };
                let hdr_row = LumaListRow::new(
                    format!("grp-{g_idx}"),
                    vec![
                        LumaListCell::text(format!("{} ({})", grp_enum.label(), grp_indices.len()))
                            .with_tone(ListCellTone::Accent),
                        LumaListCell::text(""),
                        LumaListCell::text(""),
                        LumaListCell::text(""),
                        LumaListCell::text(""),
                        LumaListCell::text(""),
                        LumaListCell::text(""),
                        LumaListCell::text(format!("{grp_cpu:.1}%")).with_tone(ListCellTone::Secondary),
                        LumaListCell::text(grp_ram_txt).with_tone(ListCellTone::Secondary),
                        LumaListCell::text(""),
                        LumaListCell::text(""),
                        LumaListCell::text(""),
                        LumaListCell::text(""),
                        LumaListCell::text(""),
                        LumaListCell::text(""),
                    ],
                )
                .as_group_header(true)
                .with_expand_state(Some(!collapsed));
                rows.push(hdr_row);
                row_keys.push(None);

                if !collapsed {
                    for &task_idx in grp_indices {
                        let t = &self.table.data.tasks[task_idx];
                        let r = t.row_with_mode(total_ram, show_pct).with_indent(1);
                        rows.push(r);
                        row_keys.push(Some(t.key));
                    }
                }
            }
            self.table.list.rows = rows;
            self.proc_group_rows = row_keys;
            self.table.list.selected_ids.clear();
            if let Some(sel_k) = self.table.selected {
                if let Some(pos) = self.proc_group_rows.iter().position(|k| *k == Some(sel_k)) {
                    self.table.list.select_row(pos, false);
                }
            }
        } else {
            self.proc_group_rows = self
                .table
                .order
                .iter()
                .map(|&i| Some(self.table.data.tasks[i].key))
                .collect();
        }

        // Details page rows (44 real-data columns)
        self.details_order = (0..self.table.data.tasks.len())
            .filter(|&i| self.table.data.tasks[i].matches(&q))
            .collect();
        let d_col = self.details_list.sort_col_idx.unwrap_or(5);
        let d_asc = self.details_list.sort_asc;
        let tasks = &self.table.data.tasks;
        self.details_order.sort_unstable_by(|&a, &b| {
            let (ta, tb) = (&tasks[a], &tasks[b]);
            let fcmp = |x: f64, y: f64| x.partial_cmp(&y).unwrap_or(std::cmp::Ordering::Equal);
            let io_a = ta.read.unwrap_or(0.0) + ta.write.unwrap_or(0.0);
            let io_b = tb.read.unwrap_or(0.0) + tb.write.unwrap_or(0.0);
            let ord = match d_col {
                0 => ta.name.to_lowercase().cmp(&tb.name.to_lowercase()),
                1 => ta.key.pid.cmp(&tb.key.pid),
                2 => (ta.suspended, ta.efficiency_mode).cmp(&(tb.suspended, tb.efficiency_mode)),
                3 => ta.user.to_lowercase().cmp(&tb.user.to_lowercase()),
                4 => ta.session_id.cmp(&tb.session_id),
                5 => fcmp(ta.cpu.unwrap_or(-1.0), tb.cpu.unwrap_or(-1.0)),
                6 => fcmp(ta.cpu_total_secs, tb.cpu_total_secs),
                7 => fcmp(ta.cpu_avg.unwrap_or(-1.0), tb.cpu_avg.unwrap_or(-1.0)),
                8 => ta.cycles.unwrap_or(0).cmp(&tb.cycles.unwrap_or(0)),
                9 => fcmp(ta.cpu.unwrap_or(0.0) + io_a / 1e6, tb.cpu.unwrap_or(0.0) + io_b / 1e6),
                10 => ta.ram.unwrap_or(0).cmp(&tb.ram.unwrap_or(0)),
                11 => ta.peak_ram.unwrap_or(0).cmp(&tb.peak_ram.unwrap_or(0)),
                12 => ta.ram_delta.unwrap_or(i64::MIN).cmp(&tb.ram_delta.unwrap_or(i64::MIN)),
                13 => ta.commit_bytes.unwrap_or(0).cmp(&tb.commit_bytes.unwrap_or(0)),
                14 => ta.page_faults.unwrap_or(0).cmp(&tb.page_faults.unwrap_or(0)),
                15 => ta.page_faults_delta.unwrap_or(i64::MIN).cmp(&tb.page_faults_delta.unwrap_or(i64::MIN)),
                16 => ta.paged_pool.unwrap_or(0).cmp(&tb.paged_pool.unwrap_or(0)),
                17 => ta.nonpaged_pool.unwrap_or(0).cmp(&tb.nonpaged_pool.unwrap_or(0)),
                18 => fcmp(io_a, io_b),
                19 => ta.io_read_ops.unwrap_or(0).cmp(&tb.io_read_ops.unwrap_or(0)),
                20 => ta.io_write_ops.unwrap_or(0).cmp(&tb.io_write_ops.unwrap_or(0)),
                21 => ta.io_other_ops.unwrap_or(0).cmp(&tb.io_other_ops.unwrap_or(0)),
                22 => ta.io_read_bytes.unwrap_or(0).cmp(&tb.io_read_bytes.unwrap_or(0)),
                23 => ta.io_write_bytes.unwrap_or(0).cmp(&tb.io_write_bytes.unwrap_or(0)),
                24 => ta.io_other_bytes.unwrap_or(0).cmp(&tb.io_other_bytes.unwrap_or(0)),
                25 => fcmp(ta.gpu_pct.unwrap_or(-1.0) as f64, tb.gpu_pct.unwrap_or(-1.0) as f64),
                26 => ta.gpu_engine.cmp(&tb.gpu_engine),
                27 => ta.gpu_dedicated_bytes.unwrap_or(0).cmp(&tb.gpu_dedicated_bytes.unwrap_or(0)),
                28 => ta.gpu_shared_bytes.unwrap_or(0).cmp(&tb.gpu_shared_bytes.unwrap_or(0)),
                29 => ta.handles.unwrap_or(0).cmp(&tb.handles.unwrap_or(0)),
                30 => ta.threads.cmp(&tb.threads),
                31 => ta.user_objects.unwrap_or(0).cmp(&tb.user_objects.unwrap_or(0)),
                32 => ta.gdi_objects.unwrap_or(0).cmp(&tb.gdi_objects.unwrap_or(0)),
                33 => ta.priority.cmp(&tb.priority),
                34 => ta.base_priority.cmp(&tb.base_priority),
                35 => ta.io_priority.unwrap_or(0).cmp(&tb.io_priority.unwrap_or(0)),
                36 => ta.mem_priority.unwrap_or(0).cmp(&tb.mem_priority.unwrap_or(0)),
                37 => ta.platform_bits.unwrap_or(0).cmp(&tb.platform_bits.unwrap_or(0)),
                38 => ta.elevated.cmp(&tb.elevated),
                39 => ta.uac_virtualized.cmp(&tb.uac_virtualized),
                40 => ta.integrity_level.cmp(&tb.integrity_level),
                41 => ta.protected.cmp(&tb.protected),
                42 => ta.path.as_deref().cmp(&tb.path.as_deref()),
                43 => ta.cmdline_sort_key().cmp(&tb.cmdline_sort_key()),
                _ => ta.key.pid.cmp(&tb.key.pid),
            };
            let primary = if d_asc { ord } else { ord.reverse() };
            primary.then_with(|| ta.key.pid.cmp(&tb.key.pid))
        });
        self.details_list.rows = self
            .details_order
            .iter()
            .map(|&i| {
                let t = &self.table.data.tasks[i];
                let (status, status_tone) = if t.suspended {
                    ("已挂起", ListCellTone::Warning)
                } else if t.efficiency_mode {
                    ("效率模式", ListCellTone::Success)
                } else {
                    ("正在运行", ListCellTone::Normal)
                };
                let io_rate = t.read.unwrap_or(0.0) + t.write.unwrap_or(0.0);
                let (pwr, pwr_tone) = power_label(t.cpu, io_rate);
                let cpu_tone = match t.cpu {
                    Some(x) if x >= 50.0 => ListCellTone::Danger,
                    Some(x) if x >= 10.0 => ListCellTone::Warning,
                    Some(x) if x >= 1.0 => ListCellTone::Accent,
                    Some(_) => ListCellTone::Normal,
                    None => ListCellTone::Muted,
                };
                let opt_u64 = |v: Option<u64>| match v {
                    Some(n) => LumaListCell::text(n.to_string()),
                    None => LumaListCell::text("—").with_tone(ListCellTone::Muted),
                };
                let opt_u32 = |v: Option<u32>| match v {
                    Some(n) => LumaListCell::text(n.to_string()),
                    None => LumaListCell::text("—").with_tone(ListCellTone::Muted),
                };
                let opt_size = |v: Option<u64>| {
                    let s = size(v);
                    if s == "—" {
                        LumaListCell::text(s).with_tone(ListCellTone::Muted)
                    } else {
                        LumaListCell::text(s)
                    }
                };
                let opt_bool = |v: Option<bool>, yes: &str, no: &str| match v {
                    Some(true) => LumaListCell::text(yes).with_tone(ListCellTone::Accent),
                    Some(false) => LumaListCell::text(no).with_tone(ListCellTone::Secondary),
                    None => LumaListCell::text("—").with_tone(ListCellTone::Muted),
                };
                let disk_cell = if t.read.is_some() || t.write.is_some() {
                    LumaListCell::text(speed(Some(io_rate)))
                } else {
                    LumaListCell::text("—").with_tone(ListCellTone::Muted)
                };
                let gpu_cell = match t.gpu_pct {
                    Some(g) if g >= 25.0 => LumaListCell::text(format!("{g:.1}%")).with_tone(ListCellTone::Warning),
                    Some(g) if g >= 1.0 => LumaListCell::text(format!("{g:.1}%")).with_tone(ListCellTone::Accent),
                    Some(g) => LumaListCell::text(format!("{g:.1}%")).with_tone(ListCellTone::Secondary),
                    None => LumaListCell::text("—").with_tone(ListCellTone::Muted),
                };
                let gpu_eng_cell = if t.gpu_engine.is_empty() {
                    LumaListCell::text("—").with_tone(ListCellTone::Muted)
                } else {
                    LumaListCell::text(&t.gpu_engine).with_tone(ListCellTone::Secondary)
                };
                let path_cell = match &t.path {
                    Some(p) => LumaListCell::text(p.display().to_string()).with_tone(ListCellTone::Muted),
                    None => LumaListCell::text("—").with_tone(ListCellTone::Muted),
                };
                let cmd_cell = match &t.cmdline {
                    CmdLine::Available(s) if !s.trim().is_empty() => {
                        LumaListCell::text(s).with_tone(ListCellTone::Secondary)
                    }
                    CmdLine::Unavailable => LumaListCell::text("不可用").with_tone(ListCellTone::Muted),
                    _ => LumaListCell::text("—").with_tone(ListCellTone::Muted),
                };
                LumaListRow::new(
                    format!("det-{}", t.key.pid),
                    vec![
                        // 0..=4 基础与身份
                        LumaListCell::text(&t.name),
                        LumaListCell::text(t.key.pid.to_string()).with_tone(ListCellTone::Secondary),
                        LumaListCell::text(status).with_tone(status_tone),
                        LumaListCell::text(if t.user.is_empty() { "系统" } else { &t.user }).with_tone(ListCellTone::Secondary),
                        LumaListCell::text(t.session_id.to_string()).with_tone(ListCellTone::Secondary),
                        // 5..=9 CPU 与电源
                        LumaListCell::text(percent(t.cpu)).with_tone(cpu_tone),
                        LumaListCell::text(format_cpu_time(t.cpu_total_secs)).with_tone(ListCellTone::Secondary),
                        LumaListCell::text(percent(t.cpu_avg)).with_tone(ListCellTone::Secondary),
                        LumaListCell::text(format_cycles(t.cycles)).with_tone(ListCellTone::Secondary),
                        LumaListCell::text(pwr).with_tone(pwr_tone),
                        // 10..=17 内存与页面
                        opt_size(t.ram),
                        opt_size(t.peak_ram),
                        LumaListCell::text(format_signed_bytes(t.ram_delta)).with_tone(ListCellTone::Secondary),
                        opt_size(t.commit_bytes),
                        opt_u64(t.page_faults),
                        LumaListCell::text(format_signed_i64(t.page_faults_delta)).with_tone(ListCellTone::Secondary),
                        opt_size(t.paged_pool),
                        opt_size(t.nonpaged_pool),
                        // 18..=24 I/O 与磁盘
                        disk_cell,
                        opt_u64(t.io_read_ops),
                        opt_u64(t.io_write_ops),
                        opt_u64(t.io_other_ops),
                        opt_size(t.io_read_bytes),
                        opt_size(t.io_write_bytes),
                        opt_size(t.io_other_bytes),
                        // 25..=28 GPU 与图形
                        gpu_cell,
                        gpu_eng_cell,
                        opt_size(t.gpu_dedicated_bytes),
                        opt_size(t.gpu_shared_bytes),
                        // 29..=36 句柄、对象与优先级
                        opt_u32(t.handles),
                        LumaListCell::text(t.threads.to_string()),
                        opt_u32(t.user_objects),
                        opt_u32(t.gdi_objects),
                        LumaListCell::text(priority_label(t.priority)).with_tone(ListCellTone::Secondary),
                        LumaListCell::text(t.base_priority.to_string()).with_tone(ListCellTone::Secondary),
                        LumaListCell::text(io_priority_label(t.io_priority)).with_tone(ListCellTone::Secondary),
                        opt_u32(t.mem_priority),
                        // 37..=42 安全、平台与路径
                        LumaListCell::text(match t.platform_bits {
                            Some(64) => "64 位",
                            Some(32) => "32 位",
                            _ => "—",
                        }).with_tone(ListCellTone::Secondary),
                        opt_bool(t.elevated, "是", "否"),
                        opt_bool(t.uac_virtualized, "已启用", "已禁用"),
                        LumaListCell::text(integrity_label(t.integrity_level)).with_tone(ListCellTone::Secondary),
                        opt_bool(t.protected, "是", "否"),
                        path_cell,
                        // 43 命令行
                        cmd_cell,
                    ],
                )
                .with_icon(if t.allowed { ListRowIcon::App } else { ListRowIcon::Service })
                .with_icon_path_opt(t.path.as_ref().map(|p| p.to_string_lossy().into_owned()))
            })
            .collect();
        self.details_list.selected_ids.clear();
        if let Some(sel) = self.details_selected {
            if let Some(pos) = self
                .details_order
                .iter()
                .position(|&i| self.table.data.tasks[i].key == sel)
            {
                self.details_list.select_row(pos, false);
            }
        }

        // App History rows
        self.app_history_list.rows = self
            .app_history
            .iter()
            .filter(|e| q.is_empty() || e.name.to_lowercase().contains(&q))
            .map(|e| {
                let mins = (e.cpu_secs / 60.0).floor() as u64;
                let secs = (e.cpu_secs % 60.0).floor() as u64;
                LumaListRow::new(
                    format!("ah-{}", e.name),
                    vec![
                        LumaListCell::text(&e.name),
                        LumaListCell::text(format!("{mins}:{secs:02}")),
                        LumaListCell::text(format!("{:.1} MiB", e.io_bytes as f64 / MIB)),
                        LumaListCell::text(format!("{:.1} MiB", e.metered_bytes as f64 / MIB))
                            .with_tone(ListCellTone::Secondary),
                        LumaListCell::text(e.tile_updates.to_string())
                            .with_tone(ListCellTone::Secondary),
                    ],
                )
                .with_icon(ListRowIcon::App)
                .with_icon_path_opt(e.path.clone())
            })
            .collect();

        // Startup rows
        self.startup_list.rows = self
            .startups
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                q.is_empty()
                    || e.name.to_lowercase().contains(&q)
                    || e.command.to_lowercase().contains(&q)
            })
            .map(|(i, e)| {
                LumaListRow::new(
                    format!("boot-{i}"),
                    vec![
                        LumaListCell::text(&e.name),
                        LumaListCell::text(format!("{} · {}", e.publisher, e.source_scope))
                            .with_tone(ListCellTone::Secondary),
                        LumaListCell::text(if e.enabled { "已启用" } else { "已禁用" }).with_tone(
                            if e.enabled {
                                ListCellTone::Success
                            } else {
                                ListCellTone::Muted
                            },
                        ),
                        LumaListCell::text(&e.impact).with_tone(ListCellTone::Secondary),
                        LumaListCell::text(&e.command).with_tone(ListCellTone::Muted),
                    ],
                )
                .with_icon(ListRowIcon::Startup)
                .with_icon_path_opt(extract_startup_icon_path(&e.command))
            })
            .collect();

        // Users rows
        self.user_list.rows = self
            .users
            .iter()
            .filter(|u| q.is_empty() || u.user.to_lowercase().contains(&q))
            .map(|u| {
                LumaListRow::new(
                    format!("usr-{}", u.session_id),
                    vec![
                        LumaListCell::text(&u.user),
                        LumaListCell::text(u.session_id.to_string())
                            .with_tone(ListCellTone::Secondary),
                        LumaListCell::text(&u.state).with_tone(ListCellTone::Success),
                        LumaListCell::text(u.proc_count.to_string()),
                        LumaListCell::text(format!("{:.1}%", u.cpu_pct)),
                        LumaListCell::text(size(Some(u.ram_bytes))),
                        LumaListCell::text(speed(Some(u.io_bps))),
                    ],
                )
                .with_icon(ListRowIcon::User)
            })
            .collect();

        // Services rows
        self.service_list.rows = self
            .services
            .iter()
            .filter(|s| {
                q.is_empty()
                    || s.name.to_lowercase().contains(&q)
                    || s.display_name.to_lowercase().contains(&q)
                    || s.pid.to_string().contains(&q)
            })
            .map(|s| {
                LumaListRow::new(
                    format!("svc-{}", s.name),
                    vec![
                        LumaListCell::text(&s.name),
                        LumaListCell::text(if s.pid > 0 {
                            s.pid.to_string()
                        } else {
                            "—".into()
                        })
                        .with_tone(ListCellTone::Secondary),
                        LumaListCell::text(&s.display_name).with_tone(ListCellTone::Secondary),
                        LumaListCell::text(&s.status).with_tone(if s.running {
                            ListCellTone::Success
                        } else {
                            ListCellTone::Muted
                        }),
                        LumaListCell::text(&s.start_type).with_tone(ListCellTone::Secondary),
                        LumaListCell::text(&s.group).with_tone(ListCellTone::Muted),
                    ],
                )
                .with_icon(ListRowIcon::Service)
            })
            .collect();
    }

    /// 复制当前列表选中行的全部可见列（Tab 分隔），用于 Ctrl+C。
    pub fn selected_row_copy_text(&self) -> Option<String> {
        let lv = match self.page {
            TaskmgrPage::Processes => &self.table.list,
            TaskmgrPage::Details => &self.details_list,
            TaskmgrPage::AppHistory => &self.app_history_list,
            TaskmgrPage::Startup => &self.startup_list,
            TaskmgrPage::Users => &self.user_list,
            TaskmgrPage::Services => &self.service_list,
            _ => return None,
        };
        let sel_id = lv.selected_ids.first()?;
        let row = lv.rows.iter().find(|r| &r.id == sel_id)?;
        let parts: Vec<String> = lv
            .columns
            .iter()
            .enumerate()
            .filter(|(_, c)| c.visible)
            .filter_map(|(ci, c)| {
                let txt = row.cells.get(ci).map(|cell| cell.text.as_str()).unwrap_or("—");
                Some(format!("{}: {}", c.title, txt))
            })
            .collect();
        if parts.is_empty() {
            None
        } else {
            Some(parts.join("\t"))
        }
    }

    pub fn active_list_mut(&mut self) -> Option<&mut LumaListView> {
        match self.page {
            TaskmgrPage::Processes => Some(&mut self.table.list),
            TaskmgrPage::Details => Some(&mut self.details_list),
            TaskmgrPage::AppHistory => Some(&mut self.app_history_list),
            TaskmgrPage::Startup => Some(&mut self.startup_list),
            TaskmgrPage::Users => Some(&mut self.user_list),
            TaskmgrPage::Services => Some(&mut self.service_list),
            _ => None,
        }
    }

    pub fn animating(&self) -> bool {
        (self.page == TaskmgrPage::Settings && self.setting_list.animating())
            || self.toolbar_motion.active()
            || self.table.list.is_animating()
            || self.perf_sidebar_scroll.is_animating()
            || self.perf_detail_scroll.is_animating()
            || self.list_overscroll.is_animating()
            || self.perf_sidebar_overscroll.is_animating()
            || self.perf_detail_overscroll.is_animating()
            || self.sheet_overscroll.is_animating()
            || self.details_list.is_animating()
            || self.app_history_list.is_animating()
            || self.startup_list.is_animating()
            || self.user_list.is_animating()
            || self.service_list.is_animating()
            || self.sheet.as_ref().is_some_and(|s| s.detail_list.is_animating())
            || self.page_transition.is_animating()
            || self.nav_rail.is_animating()
            || self.luma_menu.is_animating()
            || self.ripples.is_animating()
            || self.particles.is_animating()
            || self.dialog.is_visible()
            || !self.toasts.items.is_empty()
    }

    pub fn step(&mut self, dt: f32) -> bool {
        let mut active = false;
        active |= self.toolbar_motion.tick(dt);
        active |= self.table.list.tick(dt);
        if self.page == TaskmgrPage::Settings { active |= self.setting_list.tick(dt); }
        active |= self.perf_sidebar_scroll.spring.step(dt);
        active |= self.perf_detail_scroll.spring.step(dt);
        active |= self.list_overscroll.step(dt);
        active |= self.perf_sidebar_overscroll.step(dt);
        active |= self.perf_detail_overscroll.step(dt);
        active |= self.sheet_overscroll.step(dt);
        active |= self.details_list.tick(dt);
        active |= self.app_history_list.tick(dt);
        active |= self.startup_list.tick(dt);
        active |= self.user_list.tick(dt);
        active |= self.service_list.tick(dt);
        if let Some(s) = &mut self.sheet {
            active |= s.detail_list.tick(dt);
        }
        active |= self.page_transition.tick(dt);
        active |= self.nav_rail.tick(dt);
        active |= self.luma_menu.tick(dt);
        active |= self.ripples.tick(dt);
        active |= self.particles.tick(dt);
        active |= self.dialog.step(dt);
        active |= self.toasts.step(dt);
        active
    }

    pub fn wheel(&mut self, delta: f32) -> bool {
        if self.luma_menu.is_visible() {
            if let Some((mx, my)) = self.cursor {
                return self.luma_menu.handle_wheel(mx, my, -delta);
            }
        }
        if let Some(sheet) = &mut self.sheet {
            let steps = (-delta / 40.0).round() as i32;
            let raw = sheet.detail_list.scroll.target() - delta;
            let max_s = sheet.detail_list.scroll.max_scroll.max(0.0);
            let over = if raw < 0.0 { -raw } else if raw > max_s { max_s - raw } else { 0.0 };
            if steps != 0 {
                sheet.scroll(steps);
            }
            if over.abs() > 0.5 {
                self.sheet_overscroll.push_impulse(over);
            }
            return true;
        }
        if self.page == TaskmgrPage::Settings {
            return !self.dialog.is_visible() && self.setting_list.wheel(delta);
        }
        if self.page == TaskmgrPage::Performance {
            if self.cursor.is_some_and(|(mx, my)| self.perf_detail_rect.contains(mx, my)) {
                let raw = self.perf_detail_scroll.target() - delta;
                let max_s = self.perf_detail_scroll.max_scroll.max(0.0);
                let over = if raw < 0.0 { -raw } else if raw > max_s { max_s - raw } else { 0.0 };
                self.perf_detail_scroll.scroll_by(-delta);
                if over.abs() > 0.5 {
                    self.perf_detail_overscroll.push_impulse(over);
                }
            } else {
                let raw = self.perf_sidebar_scroll.target() - delta;
                let max_s = self.perf_sidebar_scroll.max_scroll.max(0.0);
                let over = if raw < 0.0 { -raw } else if raw > max_s { max_s - raw } else { 0.0 };
                self.perf_sidebar_scroll.scroll_by(-delta);
                if over.abs() > 0.5 {
                    self.perf_sidebar_overscroll.push_impulse(over);
                }
            }
            return true;
        }
        if let Some(lv) = self.active_list_mut() {
            let raw = lv.scroll.target() - delta;
            let max_s = lv.scroll.max_scroll.max(0.0);
            let over = if raw < 0.0 { -raw } else if raw > max_s { max_s - raw } else { 0.0 };
            lv.scroll.scroll_by(-delta);
            if over.abs() > 0.5 {
                self.list_overscroll.push_impulse(over);
            }
            return true;
        }
        false
    }

    pub fn drag(&mut self, y: f32) -> bool {
        let Some((bar, thumb, span)) = self.track else {
            return false;
        };
        let offset = self.drag_offset.unwrap_or_else(|| {
            let v = if thumb.contains(bar.x + 1., y) {
                y - thumb.y
            } else {
                thumb.h * 0.5
            };
            self.drag_offset = Some(v);
            v
        });
        let ratio = ((y - bar.y - offset) / span).clamp(0., 1.);
        if let Some(lv) = self.active_list_mut() {
            let max = lv.scroll.max_scroll;
            lv.scroll.jump_to(ratio * max);
        }
        true
    }

    pub fn cancel(&mut self) {
        self.setting_list.release();
        self.dialog.cancel_pointer();
        self.toolbar_motion.press(None);
        self.pressed = None;
        self.pressed_key = None;
        self.track = None;
        self.drag_offset = None;
        self.ripples.release_all();
        if let Some(lv) = self.active_list_mut() {
            lv.end_column_resize();
            lv.end_hscroll_drag();
            lv.end_vscroll_drag();
        }
    }

    pub fn hover(&mut self, p: Option<(f32, f32)>) {
        self.cursor = p;
        self.toolbar_motion.hover(if self.dialog.is_visible() || self.sheet.is_some(){None}else{p});
        if self.page == TaskmgrPage::Settings && self.setting_list.pointer(p, false) { return; }
        if let Some((mx, my)) = p {
            if let Some(lv) = self.active_list_mut() {
                if lv.update_column_resize(mx)
                    || lv.update_hscroll_drag(mx)
                    || lv.update_vscroll_drag(mx, my)
                {
                    return;
                }
            }
            if self.luma_menu.is_visible() {
                self.luma_menu.update_hover(mx, my);
            }
        } else if let Some(lv) = self.active_list_mut() {
            lv.pointer_leave();
        }
    }

    pub fn action_at(&self, p: (f32, f32)) -> Option<Action> {
        if self.dialog.is_visible() {
            return Some(Action::Ignore);
        }
        self.hits
            .iter()
            .rev()
            .find_map(|(r, a)| r.contains(p.0, p.1).then(|| a.clone()))
    }

    pub fn press(&mut self, p: (f32, f32)) {
        if self.dialog.is_visible() {
            self.pressed = None;
            self.pressed_key = None;
            self.dialog.press(R::new(0., 0., self.last_w, self.last_h), p.0, p.1);
            return;
        }
        if self.page == TaskmgrPage::Settings && self.setting_list.pointer(Some(p), true) {
            self.pressed = None;
            return;
        }
        let hit = self
            .hits
            .iter()
            .rev()
            .find(|(r, _)| r.contains(p.0, p.1))
            .cloned();
        if self.sheet.is_none(){self.toolbar_motion.press(Some(p));}
        self.pressed = hit.as_ref().map(|(_, a)| a.clone());
        self.pressed_key = match &self.pressed {
            Some(Action::Row(k)) => Some(*k),
            _ => None,
        };
        if let Some((hr, ref act)) = hit {
            if !matches!(
                act,
                Action::TitleDrag
                    | Action::Scroll
                    | Action::ResizeColumn(_)
                    | Action::HorizontalScrollBar
                    | Action::VerticalScrollBar
                    | Action::Ignore
            ) {
                let max_r = (hr.w * hr.w + hr.h * hr.h).sqrt().max(26.0);
                self.ripples.trigger_layered(
                    p.0,
                    p.1,
                    max_r,
                    RippleLayer::Top,
                    hr.x,
                    hr.y,
                    hr.w,
                    hr.h,
                    7.0,
                );
                if matches!(
                    act,
                    Action::End | Action::EndTree | Action::RunNewTask | Action::PickWindowStart
                ) {
                    let pal = palette(self.dark);
                    let col = if matches!(act, Action::End | Action::EndTree) {
                        pal.danger
                    } else {
                        pal.accent
                    };
                    self.particles.emit_rect(hr.x, hr.y, hr.w, hr.h, col.r, col.g, col.b);
                }
            }
        } else {
            self.ripples.trigger_layered(
                p.0,
                p.1,
                160.0,
                RippleLayer::Base,
                0.0,
                0.0,
                self.last_w,
                self.last_h,
                0.0,
            );
        }
        if let Some(Action::ResizeColumn(ci)) = self.pressed {
            if let Some(lv) = self.active_list_mut() {
                lv.begin_column_resize(ci, p.0);
            }
            return;
        }
        if self.pressed == Some(Action::HorizontalScrollBar) {
            if let Some(lv) = self.active_list_mut() {
                lv.begin_hscroll_drag(p.0);
            }
            return;
        }
        if self.pressed == Some(Action::VerticalScrollBar) {
            if let Some(lv) = self.active_list_mut() {
                lv.begin_vscroll_drag(p.0, p.1);
            }
            return;
        }
        if self.pressed == Some(Action::Scroll) {
            self.drag(p.1);
        }
    }

    pub fn release(&mut self, p: (f32, f32)) -> Option<Action> {
        self.setting_list.release();
        self.ripples.release_all();
        if self.dialog.is_visible() {
            // 与绘制共用对话框的命中和按下状态，松开时只处理同一按钮。
            let vp = R::new(0., 0., self.last_w, self.last_h);
            return match self.dialog.release(vp, p.0, p.1) {
                Some(luma_ui::DialogHit::Confirm) => Some(Action::DialogConfirm),
                Some(luma_ui::DialogHit::Cancel) => Some(Action::DialogCancel),
                _ => None,
            };
        }
        let resized = self
            .active_list_mut()
            .is_some_and(|lv| lv.end_column_resize() || lv.end_hscroll_drag() || lv.end_vscroll_drag());
        let drag = self.track.take().is_some();
        self.drag_offset = None;
        self.toolbar_motion.press(None);
        let was = self.pressed.take();
        let was_key = self.pressed_key.take();
        if drag || resized {
            return None;
        }
        let now = self.action_at(p);
        if was.as_ref().is_some_and(|w| Some(w) == now.as_ref()) {
            return now;
        }
        if let (Some(k), Some(Action::Row(now_k))) = (was_key, &now) {
            if k == *now_k {
                return now;
            }
        }
        None
    }

    pub fn move_selection(&mut self, step: i32) {
        if self.page == TaskmgrPage::Processes {
            let len = self.proc_group_rows.len();
            if len == 0 {
                return;
            }
            let cur = self
                .table
                .selected
                .and_then(|k| self.proc_group_rows.iter().position(|x| *x == Some(k)))
                .unwrap_or(0);
            let next = (cur as isize + step as isize).clamp(0, len as isize - 1) as usize;
            if let Some(Some(k)) = self.proc_group_rows.get(next) {
                self.select_process_key(*k);
            }
        } else if self.page == TaskmgrPage::Details {
            let len = self.details_order.len();
            if len == 0 {
                return;
            }
            let cur = self
                .details_selected
                .and_then(|k| {
                    self.details_order
                        .iter()
                        .position(|&i| self.table.data.tasks[i].key == k)
                })
                .unwrap_or(0);
            let next = (cur as isize + step as isize).clamp(0, len as isize - 1) as usize;
            let k = self.table.data.tasks[self.details_order[next]].key;
            self.details_selected = Some(k);
            self.table.select(Some(k));
            self.details_list.select_row(next, false);
        }
    }

    pub fn draw(&mut self, c: &mut LumaCanvas, w: f32, h: f32) {
        self.last_w = w;
        self.last_h = h;
        let p = palette(self.dark);
        self.hits.clear();
        self.track = None;
        let overlay_open = self.sheet.is_some()
            || self.affinity.is_some()
            || self.luma_menu.is_visible()
            || self.dialog.is_visible();
        c.set_proximity_reveal(if overlay_open { None } else { self.cursor });

        c.fill_rect(R::new(0., 0., w, h), p.window_bg);

        // 1. 顶部无边框 LumaTitleBar + Process Explorer 风格迷你实时性能监视条
        let title_r = R::new(8.0, 6.0, (w - 16.0).max(200.0), 38.0);
        let tb_layout = c.draw_title_bar(title_r, &self.title_bar, self.cursor, &p, 1.0);
        self.hits.push((tb_layout.bar_rect, Action::TitleDrag));
        self.hits.push((tb_layout.minimize_rect, Action::TitleBtn(TitleBarButton::Minimize)));
        self.hits.push((tb_layout.maximize_rect, Action::TitleBtn(TitleBarButton::MaximizeRestore)));
        self.hits.push((tb_layout.close_rect, Action::TitleBtn(TitleBarButton::Close)));
        self.draw_titlebar_mini_meters(c, &p, title_r, tb_layout.minimize_rect.x);

        // 2. 左侧 LumaNavRail
        let body_top = title_r.bottom() + 8.0;
        let body_h = (h - body_top - 8.0).max(160.0);
        let rail_w = self.nav_rail.width_dip();
        let rail_r = R::new(8.0, body_top, rail_w, body_h);
        let rail_hits = c.draw_nav_rail(rail_r, &mut self.nav_rail, &p, 1.0);
        for (r, rh) in rail_hits {
            match rh {
                NavRailHit::ToggleExpand => self.hits.push((r, Action::ToggleNavRail)),
                NavRailHit::Item(idx) => {
                    if let Some(&pg) = TaskmgrPage::ALL.get(idx) {
                        self.hits.push((r, Action::Nav(pg)));
                    }
                }
            }
        }

        // 3. 右侧主内容区
        let content_x = rail_r.right() + 10.0;
        let content_w = (w - content_x - 10.0).max(260.0);
        let content_r = R::new(content_x, body_top, content_w, body_h);

        let page_top = if self.page == TaskmgrPage::Settings {
            body_top
        } else {
            self.draw_toolbar_strip(c, &p, R::new(content_x, body_top, content_w, 38.0));
            body_top + 46.
        };
        let page_h = (content_r.bottom() - page_top).max(120.0);
        let offset_y = self.page_transition.offset_y();
        let page_alpha = self.page_transition.opacity();
        let page_r = R::new(content_x, page_top + offset_y, content_w, page_h);

        c.push_clip(R::new(content_x, page_top, content_w, page_h));
        match self.page {
            TaskmgrPage::Processes => self.draw_processes_page(c, &p, page_r, page_alpha),
            TaskmgrPage::Performance => self.draw_performance_page(c, &p, page_r, page_alpha),
            TaskmgrPage::AppHistory => self.draw_app_history_page(c, &p, page_r, page_alpha),
            TaskmgrPage::Startup => self.draw_startup_page(c, &p, page_r, page_alpha),
            TaskmgrPage::Users => self.draw_users_page(c, &p, page_r, page_alpha),
            TaskmgrPage::Details => self.draw_details_page(c, &p, page_r, page_alpha),
            TaskmgrPage::Services => self.draw_services_page(c, &p, page_r, page_alpha),
            TaskmgrPage::Settings => self.draw_settings_page(c, &p, page_r, page_alpha),
        }
        c.pop_clip();

        if overlay_open {
            c.set_proximity_reveal(self.cursor);
        }

        // 4. 属性详情页 Modal
        if self.sheet.is_some() {
            self.sheet_draw(c, &p, w, h);
        }

        // 5. CPU 相关性模态框 (LumaCheckGrid)
        if let Some(aff) = &self.affinity {
            let modal_w = 420.0f32.min(w - 40.0);
            let rows = aff.grid.items.len().div_ceil(4).max(1);
            let modal_h = (130.0 + rows as f32 * 32.0).min(h - 40.0);
            let mr = R::new((w - modal_w) * 0.5, (h - modal_h) * 0.5, modal_w, modal_h);
            self.hits.push((R::new(0., 0., w, h), Action::Dismiss));
            self.hits.push((mr, Action::Ignore));
            c.fill_rect(R::new(0., 0., w, h), Rgba::from_u8(0, 0, 0, 140));
            let grid_r = R::new(mr.x, mr.y, mr.w, mr.h - 48.0);
            c.draw_check_grid(grid_r, &aff.grid, &p, 1.0);
            if let Some(hit_idx) = self.cursor.and_then(|(mx, my)| aff.grid.hit_test(grid_r, mx, my)) {
                let hr = if hit_idx < 0 {
                    aff.grid.select_all_rect(grid_r)
                } else {
                    aff.grid.item_rect(grid_r, hit_idx as usize)
                };
                self.hits.push((hr, Action::AffinityToggle(hit_idx)));
            }
            let ok_r = R::new(mr.right() - 196.0, mr.bottom() - 40.0, 90.0, 32.0);
            let cancel_r = R::new(mr.right() - 98.0, mr.bottom() - 40.0, 84.0, 32.0);
            c.draw_button(ok_r, "确定", ButtonTone::Primary, &p, 0., 0., 1.);
            c.draw_button(cancel_r, "取消", ButtonTone::Secondary, &p, 0., 0., 1.);
            self.hits.push((ok_r, Action::AffinityApply));
            self.hits.push((cancel_r, Action::Dismiss));
        }

        // 7. 统一模态对话框 (LumaDialog)
        if self.dialog.is_visible() {
            let vp = R::new(0., 0., w, h);
            if let Some((cx, cy)) = self.cursor {
                self.dialog.pointer_move(vp, cx, cy);
            }
            c.draw_dialog(vp, &self.dialog, self.cursor, &p);
        }

        // 6. 统一右键菜单 (LumaMenu)，输入框菜单需盖在对话框之上。
        if self.luma_menu.is_visible() {
            c.draw_luma_menu(&self.luma_menu, 10.0, &p);
        }

        // 7.5 统一点击水波纹与粒子反馈 (crates/luma-ui RipplePool + ParticleBurst)
        if !self.ripples.ripples.is_empty() {
            c.draw_ripples_for_layer(&self.ripples, RippleLayer::Base, &p, 1.0);
            c.draw_ripples_for_layer(&self.ripples, RippleLayer::Top, &p, 1.0);
        }
        if !self.particles.particles.is_empty() {
            c.draw_particles(&self.particles);
        }

        // 8. 统一消息提示栈 (LumaToastStack)
        if !self.toasts.items.is_empty() {
            let vp = R::new(0., 0., w, h);
            c.draw_toast_stack(vp, &self.toasts, self.cursor, &p);
            if let Some((mx, my)) = self.cursor {
                if let Some(th) = self.toasts.hit_test(vp, mx, my) {
                    if let luma_ui::ToastHitKind::Close = th.kind {
                        if let Some(item) = self.toasts.find(th.id) { self.hits.push((luma_ui::LumaToastStack::close_rect(self.toasts.item_rect(vp, item)), Action::ToastClose(th.id))); }
                    }
                }
            }
        }
    }

    fn draw_titlebar_mini_meters(&mut self, c: &LumaCanvas, p: &LumaPalette, title_r: R, right_limit_x: f32) {
        let left_x = title_r.x + 178.0;
        let avail_w = right_limit_x - left_x - 16.0;
        if avail_w < 190.0 {
            return;
        }
        let tile_h = 28.0;
        let tile_y = title_r.y + (title_r.h - tile_h) * 0.5;
        let gap = 6.0;
        let gpu_start = 2 + self.table.data.perf.disks.len() + self.table.data.perf.nets.len();

        let cpu_val = self.table.data.cpu.unwrap_or(0.0);
        let mem_pct = self.table.data.memory_pct().unwrap_or(0.0);
        let disk_count = self.table.data.perf.disks.len();
        let active_disk_idx = if self.page == TaskmgrPage::Performance
            && self.perf_device >= 2
            && self.perf_device < 2 + disk_count
        {
            self.perf_device - 2
        } else {
            self.table
                .data
                .perf
                .disks
                .iter()
                .enumerate()
                .max_by(|(_, a), (_, b)| {
                    (a.read_bps + a.write_bps)
                        .partial_cmp(&(b.read_bps + b.write_bps))
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .map(|(i, _)| i)
                .unwrap_or(0)
        };
        // 顶栏磁盘显示所有物理磁盘读写速率之和；点击跳转到当前/最忙磁盘
        let disk_bps: f64 = self
            .table
            .data
            .perf
            .disks
            .iter()
            .map(|d| d.read_bps + d.write_bps)
            .sum();
        let gpu_count = self.table.data.perf.gpus.len();
        let active_gpu_idx = if self.page == TaskmgrPage::Performance
            && self.perf_device >= gpu_start
            && self.perf_device < gpu_start + gpu_count
        {
            self.perf_device - gpu_start
        } else {
            0
        };
        let has_gpu = gpu_count > 0;
        let count = if has_gpu && avail_w >= 390.0 {
            4usize
        } else if avail_w >= 290.0 {
            3usize
        } else {
            2usize
        };
        let tile_w = ((avail_w - gap * (count - 1) as f32) / count as f32).clamp(84.0, 128.0);
        let total_w = tile_w * count as f32 + gap * (count - 1) as f32;
        let start_x = (right_limit_x - total_w - 14.0).max(left_x);

        let mut draw_one = |idx: usize, label: &str, val_txt: String, ch: &LumaSparkline, target_dev: usize| {
            let r = R::new(start_x + idx as f32 * (tile_w + gap), tile_y, tile_w, tile_h);
            let hov = self.cursor.is_some_and(|(mx, my)| r.contains(mx, my));
            c.draw_mini_meter_tile(r, label, &val_txt, ch, hov, p, 1.0);
            self.hits.push((r, Action::JumpPerfDevice(target_dev)));
        };

        draw_one(0, "CPU", format!("{cpu_val:.0}%"), &self.history.0[0], 0);
        draw_one(1, "内存", format!("{mem_pct:.0}%"), &self.history.0[1], 1);
        if count >= 3 {
            draw_one(2, "磁盘", speed(Some(disk_bps)), &self.disk_total_chart, 2 + active_disk_idx);
        }
        if count >= 4 {
            draw_one(
                3,
                "GPU",
                gpu_percent(self.table.data.perf.busiest_gpu()),
                &self.gpu_peak_chart,
                gpu_start + active_gpu_idx,
            );
        }
    }

    fn draw_toolbar_strip(&mut self, c: &LumaCanvas, p: &LumaPalette, bar: R) {
        c.fill_rounded(bar, 10.0, p.card_bg.mul_alpha(0.75));
        c.stroke_rounded(bar, 10.0, 1.0, p.card_border.mul_alpha(0.7));

        let show_search = !matches!(self.page, TaskmgrPage::Performance | TaskmgrPage::Settings);
        let search_w = if show_search { (bar.w * 0.25).clamp(150.0, 260.0) } else { 0.0 };
        let tb_r = R::new(bar.x + 6.0, bar.y + 4.0, (bar.w - search_w - 18.0).max(120.0), 30.0);

        let items: Vec<LumaToolbarItem> = match self.page {
            TaskmgrPage::Processes => vec![
                LumaToolbarItem::pill_btn("run", "运行新任务", ToolbarIcon::Plus, ButtonTone::Primary),
                LumaToolbarItem::pill_btn("end", "结束任务", ToolbarIcon::Delete, ButtonTone::Danger)
                    .with_disabled(self.table.current().is_none()),
                LumaToolbarItem::separator(),
                LumaToolbarItem::pill_btn("group", "按类型分组", ToolbarIcon::Sort, ButtonTone::Ghost)
                    .with_active(self.settings.group_by_type),
                LumaToolbarItem::pill_btn("tree", "进程树", ToolbarIcon::Sort, ButtonTone::Ghost)
                    .with_active(self.table.tree.active),
                LumaToolbarItem::pill_btn(
                    "pick_win",
                    if self.picking_window { "点击目标窗口…" } else { "取窗定位" },
                    ToolbarIcon::SelectAll,
                    ButtonTone::Ghost,
                )
                .with_active(self.picking_window),
                LumaToolbarItem::icon_btn("refresh", ToolbarIcon::Refresh, false),
                LumaToolbarItem::pill_btn(
                    "pause",
                    if self.paused { "继续" } else { "暂停" },
                    ToolbarIcon::Sort,
                    ButtonTone::Ghost,
                )
                .with_active(self.paused),
            ],
            TaskmgrPage::Performance => vec![
                LumaToolbarItem::pill_btn("run", "运行新任务", ToolbarIcon::Plus, ButtonTone::Primary),
                LumaToolbarItem::pill_btn("logical", "逻辑处理器网格", ToolbarIcon::SelectAll, ButtonTone::Ghost)
                    .with_active(self.cpu_logical_view),
                LumaToolbarItem::icon_btn("refresh", ToolbarIcon::Refresh, false),
                LumaToolbarItem::pill_btn(
                    "pause",
                    if self.paused { "继续" } else { "暂停" },
                    ToolbarIcon::Sort,
                    ButtonTone::Ghost,
                )
                .with_active(self.paused),
            ],
            TaskmgrPage::AppHistory => vec![
                LumaToolbarItem::pill_btn("clear_hist", "删除使用历史记录", ToolbarIcon::Delete, ButtonTone::Danger),
                LumaToolbarItem::icon_btn("refresh", ToolbarIcon::Refresh, false),
            ],
            TaskmgrPage::Startup => vec![
                LumaToolbarItem::pill_btn(
                    "boot_toggle",
                    self.startup_selected
                        .and_then(|i| self.startups.get(i))
                        .map_or("启用 / 禁用", |s| if s.enabled { "禁用" } else { "启用" }),
                    ToolbarIcon::Sort,
                    ButtonTone::Primary,
                )
                .with_disabled(self.startup_selected.is_none()),
                LumaToolbarItem::icon_btn("refresh", ToolbarIcon::Refresh, false),
            ],
            TaskmgrPage::Users => vec![
                LumaToolbarItem::pill_btn("user_disc", "断开连接", ToolbarIcon::Up, ButtonTone::Ghost)
                    .with_disabled(self.user_selected.is_none()),
                LumaToolbarItem::pill_btn("user_logoff", "注销", ToolbarIcon::Delete, ButtonTone::Danger)
                    .with_disabled(self.user_selected.is_none()),
                LumaToolbarItem::icon_btn("refresh", ToolbarIcon::Refresh, false),
            ],
            TaskmgrPage::Details => vec![
                LumaToolbarItem::pill_btn("run", "运行新任务", ToolbarIcon::Plus, ButtonTone::Primary),
                LumaToolbarItem::pill_btn("end", "结束任务", ToolbarIcon::Delete, ButtonTone::Danger)
                    .with_disabled(self.details_selected.is_none()),
                LumaToolbarItem::pill_btn("affinity", "设置相关性", ToolbarIcon::SelectAll, ButtonTone::Ghost)
                    .with_disabled(self.details_selected.is_none()),
                LumaToolbarItem::pill_btn(
                    "pick_win",
                    if self.picking_window { "点击目标窗口…" } else { "取窗定位" },
                    ToolbarIcon::SelectAll,
                    ButtonTone::Ghost,
                )
                .with_active(self.picking_window),
                LumaToolbarItem::icon_btn("refresh", ToolbarIcon::Refresh, false),
            ],
            TaskmgrPage::Services => vec![
                LumaToolbarItem::pill_btn("svc_start", "启动", ToolbarIcon::Forward, ButtonTone::Primary)
                    .with_disabled(self.service_selected.is_none()),
                LumaToolbarItem::pill_btn("svc_stop", "停止", ToolbarIcon::Delete, ButtonTone::Danger)
                    .with_disabled(self.service_selected.is_none()),
                LumaToolbarItem::pill_btn("svc_msc", "打开服务 (services.msc)", ToolbarIcon::Sort, ButtonTone::Ghost),
                LumaToolbarItem::icon_btn("refresh", ToolbarIcon::Refresh, false),
            ],
            TaskmgrPage::Settings => vec![
                LumaToolbarItem::pill_btn("theme", if self.dark { "切换浅色" } else { "切换深色" }, ToolbarIcon::SelectAll, ButtonTone::Ghost),
            ],
        };

        let tb_hits=c.draw_toolbar_motion(tb_r,&items,7.,p,1.,|_,id,_|self.toolbar_motion.feedback(id));
        self.toolbar_motion.sync(&tb_hits);
        for th in tb_hits {
            let act = match th.id {
                "run" => Some(Action::RunNewTask),
                "end" => Some(Action::End),
                "group" => Some(Action::GroupToggle),
                "tree" => Some(Action::Tree),
                "pick_win" => Some(Action::PickWindowStart),
                "refresh" => Some(Action::Refresh),
                "pause" => Some(Action::Pause),
                "logical" => Some(Action::PerfLogicalToggle),
                "clear_hist" => Some(Action::AppHistoryClear),
                "boot_toggle" => self.startup_selected.map(Action::StartupToggle),
                "user_disc" => self.user_selected.map(Action::UserDisconnect),
                "user_logoff" => self.user_selected.map(Action::UserLogoff),
                "affinity" => Some(Action::AffinityOpen),
                "svc_start" => self.service_selected.clone().map(Action::ServiceStart),
                "svc_stop" => self.service_selected.clone().map(Action::ServiceStop),
                "svc_msc" => Some(Action::OpenServicesMsc),
                "theme" => Some(Action::Theme),
                _ => None,
            };
            if let Some(a) = act {
                self.hits.push((th.rect, a));
            }
        }

        if show_search {
            let sr = R::new(bar.right() - search_w - 8.0, bar.y + 4.0, search_w, 30.0);
            c.draw_text_field_state(sr, 7.0, &self.search, "搜索名称 / PID / 路径  Ctrl+F", true, p, 1.0);
            self.hits.push((sr, Action::Search));
        }
    }

    fn draw_processes_page(&mut self, c: &LumaCanvas, p: &LumaPalette, rect: R, alpha: f32) {
        let lv_hits = draw_list_view_elastic(c, &mut self.table.list, rect, p, self.cursor, alpha, self.list_overscroll.offset_dip);
        let header_h = if self.table.list.columns.iter().any(|col| col.sub_title.is_some()) {
            43.0
        } else {
            28.0
        };
        let top = rect.y + header_h;
        let bottom = rect.bottom() - 4.0;
        for lh in lv_hits {
            match lh.kind {
                ListViewHitKind::ColumnHeaderBar => {
                    self.hits.push((lh.rect, Action::ColumnHeaderMenu));
                }
                ListViewHitKind::SortColumn(col) => {
                    self.hits.push((lh.rect, Action::Sort(col)));
                }
                ListViewHitKind::ResizeColumn(col) => {
                    self.hits.push((lh.rect, Action::ResizeColumn(col)));
                }
                ListViewHitKind::HorizontalScrollBar => {
                    self.hits.push((lh.rect, Action::HorizontalScrollBar));
                }
                ListViewHitKind::VerticalScrollBar => {
                    self.hits.push((lh.rect, Action::VerticalScrollBar));
                }
                ListViewHitKind::RowExpand(row_idx) => {
                    if let Some(Some(k)) = self.proc_group_rows.get(row_idx) {
                        if let Some(hit_r) = clipped_hit(lh.rect, top, bottom) {
                            self.hits.push((hit_r, Action::Branch(*k)));
                        }
                    } else if let Some(hit_r) = clipped_hit(lh.rect, top, bottom) {
                        self.hits.push((hit_r, Action::GroupExpand(row_idx)));
                    }
                }
                ListViewHitKind::SelectRow(row_idx) => {
                    if let Some(Some(k)) = self.proc_group_rows.get(row_idx) {
                        if let Some(hit_r) = clipped_hit(lh.rect, top, bottom) {
                            self.hits.push((hit_r, Action::Row(*k)));
                        }
                    } else if let Some(hit_r) = clipped_hit(lh.rect, top, bottom) {
                        self.hits.push((hit_r, Action::GroupExpand(row_idx)));
                    }
                }
            }
        }
    }

    fn draw_performance_page(&mut self, c: &LumaCanvas, p: &LumaPalette, rect: R, alpha: f32) {
        let side_w = (rect.w * 0.25).clamp(185.0, 260.0);
        let side_r = R::new(rect.x, rect.y, side_w, rect.h);
        let detail_r = R::new(side_r.right() + 12.0, rect.y, (rect.w - side_w - 12.0).max(200.0), rect.h);

        c.fill_rounded(side_r, 10.0, p.card_bg.mul_alpha(0.72 * alpha));
        c.stroke_rounded(side_r, 10.0, 1.0, p.card_border.mul_alpha(0.65 * alpha));

        let cpu_val = self.table.data.cpu.unwrap_or(0.0) as f32;
        let mem_pct = self.table.data.memory_pct().unwrap_or(0.0) as f32;
        let (mem_used, mem_all) = self.table.data.memory.unwrap_or((0, 0));

        let mut sidebar_items: Vec<LumaPerfSidebarItem> = vec![
            LumaPerfSidebarItem::new(
                "cpu",
                "CPU",
                format!("{cpu_val:.0}%  {:.2} GHz", self.table.data.perf.base_ghz),
                self.history.0[0].clone(),
            ),
            LumaPerfSidebarItem::new(
                "mem",
                "内存",
                format!("{:.1}/{:.1} GB ({mem_pct:.0}%)", mem_used as f64 / GIB, mem_all as f64 / GIB),
                self.history.0[1].clone(),
            ),
        ];

        let disk_count = self.table.data.perf.disks.len();
        for (i, d) in self.table.data.perf.disks.iter().enumerate() {
            if let Some(ch) = self.disk_active_charts.get(i).or_else(|| self.disk_charts.get(i)) {
                sidebar_items.push(LumaPerfSidebarItem::new(
                    format!("disk-{i}"),
                    format!("磁盘 {} ({})", d.disk_number, d.name),
                    format!("{:.0}% · {}", d.active_pct, speed(Some(d.read_bps + d.write_bps))),
                    ch.clone(),
                ));
            }
        }
        let net_count = self.table.data.perf.nets.len();
        for (i, n) in self.table.data.perf.nets.iter().enumerate() {
            if let Some(ch) = self.net_charts.get(i) {
                sidebar_items.push(LumaPerfSidebarItem::new(
                    format!("net-{i}"),
                    n.name.clone(),
                    format!("↓{} ↑{}", net_speed(n.rx_bps), net_speed(n.tx_bps)),
                    ch.clone(),
                ));
            }
        }
        let _gpu_count = self.table.data.perf.gpus.len();
        for (i, g) in self.table.data.perf.gpus.iter().enumerate() {
            if let Some(ch) = self.gpu_charts.get(i) {
                let percent = gpu_percent(g.util_pct);
                let sub = if g.possible_alias {
                    "疑似镜像 · 待核实".into()
                } else if g.util_pct.is_none() && g.shared_bytes.is_none() && g.dedicated_bytes.is_none() {
                    "暂无采样".into()
                } else if let Some(t) = g.temp_c {
                    format!("{percent} · {t} °C")
                } else if g.integrated == Some(true) {
                    format!("{percent} · 集成显卡")
                } else if g.dedicated_bytes.is_some() {
                    format!("{percent} · {}", gpu_memory(g.dedicated_bytes, g.vram_dedicated_mb))
                } else {
                    percent
                };
                sidebar_items.push(LumaPerfSidebarItem::new(
                    format!("gpu-{i}"),
                    format!("GPU {i}"),
                    sub,
                    ch.overall.clone(),
                ));
            }
        }

        let card_h = 62.0;
        let gap = 6.0;
        let content_h = sidebar_items.len() as f32 * (card_h + gap) + 12.0;
        self.perf_sidebar_scroll.set_max_scroll((content_h - side_r.h).max(0.0));
        let sy = self.perf_sidebar_scroll.offset();
        let sy_eff = sy - self.perf_sidebar_overscroll.offset_dip;
        c.push_clip(side_r);
        for (idx, item) in sidebar_items.iter().enumerate() {
            let cy = side_r.y + 8.0 + idx as f32 * (card_h + gap) - sy_eff;
            let cr = R::new(side_r.x + 8.0, cy, side_r.w - 18.0, card_h);
            if cr.bottom() < side_r.y || cr.y > side_r.bottom() {
                continue;
            }
            let selected = self.perf_device == idx;
            let hovered = self.cursor.is_some_and(|(mx, my)| side_r.contains(mx, my) && cr.contains(mx, my));
            c.draw_perf_sidebar_card(cr, item, selected, hovered, p, alpha);
            if let Some(hit_r) = clipped_hit(cr, side_r.y, side_r.bottom()) {
                self.hits.push((hit_r, Action::PerfSelect(idx)));
            }
        }
        if content_h > side_r.h + 1.0 {
            let ratio = (side_r.h / content_h).clamp(0.1, 1.0);
            let thumb_h = (side_r.h * ratio).max(24.0);
            let max_s = (content_h - side_r.h).max(1.0);
            let thumb_y = side_r.y + 6.0 + (sy / max_s).clamp(0.0, 1.0) * (side_r.h - thumb_h - 12.0).max(0.0);
            c.fill_rounded(
                R::new(side_r.right() - 6.0, thumb_y, 3.5, thumb_h),
                1.75,
                p.text_muted.mul_alpha(0.55 * alpha),
            );
        }
        c.pop_clip();

        // Right detail pane (pinned 44px header + vertically scrollable clipped viewport)
        self.perf_side_rect = side_r;
        self.perf_detail_rect = detail_r;
        c.fill_rounded(detail_r, 10.0, p.card_bg.mul_alpha(0.75 * alpha));
        c.stroke_rounded(detail_r, 10.0, 1.0, p.card_border.mul_alpha(0.7 * alpha));

        let pad = 16.0;
        let inner_x = detail_r.x + pad;
        let inner_w = (detail_r.w - pad * 2.0 - 6.0).max(120.0);
        let viewport_r = R::new(detail_r.x, detail_r.y + 44.0, detail_r.w, (detail_r.h - 44.0).max(80.0));
        let vp_cursor = self.cursor.filter(|&(mx, my)| viewport_r.contains(mx, my));
        let detail_sy = self.perf_detail_scroll.offset() - self.perf_detail_overscroll.offset_dip;
        let body_top = viewport_r.y - detail_sy;
        let avail_h = (viewport_r.h - 12.0).max(160.0);
        let mut detail_content_h = 0.0f32;

        let disk_start = 2;
        let net_start = disk_start + disk_count;
        let gpu_start = net_start + net_count;

        if self.perf_device == 0 {
            c.draw_text("CPU", R::new(inner_x, detail_r.y + 12.0, 100., 26.), Font::Title, p.text_primary);
            let cpu_btn_r = R::new(inner_x + inner_w - 132.0, detail_r.y + 10.0, 132.0, 26.0);
            c.draw_text(
                &self.table.data.perf.cpu_name,
                R::new(inner_x + 70.0, detail_r.y + 16.0, (inner_w - 212.0).max(80.0), 20.),
                Font::Body,
                p.text_secondary,
            );
            let cpu_hov = self.cursor.is_some_and(|(mx, my)| cpu_btn_r.contains(mx, my));
            c.draw_button(
                cpu_btn_r,
                if self.cpu_logical_view { "切换为总体视图" } else { "切换为逻辑处理器" },
                ButtonTone::Secondary,
                p,
                if cpu_hov { 1.0 } else { 0.0 },
                0.0,
                alpha,
            );
            self.hits.push((cpu_btn_r, Action::PerfLogicalToggle));

            let up = self.table.data.uptime;
            let days = up / 86400;
            let hrs = (up % 86400) / 3600;
            let mins = (up % 3600) / 60;
            let secs = up % 60;
            let pf = &self.table.data.perf;
            let phys_cores = if pf.physical_cores > 0 { pf.physical_cores } else { self.table.data.cores };
            let fmt_cache = |kb: u32| -> String {
                if kb >= 1024 {
                    format!("{:.1} MB", kb as f64 / 1024.0)
                } else if kb > 0 {
                    format!("{kb} KB")
                } else {
                    "—".into()
                }
            };
            let kv = LumaKeyValueGrid::new(
                4,
                vec![
                    LumaKeyValueItem::new("利用率", format!("{cpu_val:.0}%")).with_accent(p.accent),
                    LumaKeyValueItem::new("基准速度", format!("{:.2} GHz", pf.base_ghz)),
                    LumaKeyValueItem::new("内核 / 逻辑处理器", format!("{phys_cores} / {}", self.table.data.cores)),
                    LumaKeyValueItem::new("正常运行时间", format!("{days}:{hrs:02}:{mins:02}:{secs:02}")),
                    LumaKeyValueItem::new("进程", self.table.data.tasks.len().to_string()),
                    LumaKeyValueItem::new(
                        "线程",
                        self.table.data.tasks.iter().map(|t| t.threads as u64).sum::<u64>().to_string(),
                    ),
                    LumaKeyValueItem::new(
                        "句柄",
                        self.table.data.tasks.iter().filter_map(|t| t.handles.map(|h| h as u64)).sum::<u64>().to_string(),
                    ),
                    LumaKeyValueItem::new("虚拟化", if pf.virtualization { "已启用" } else { "已禁用" }),
                    LumaKeyValueItem::new("插槽", pf.sockets.max(1).to_string()),
                    LumaKeyValueItem::new("L1 缓存", fmt_cache(pf.l1_kb)),
                    LumaKeyValueItem::new("L2 缓存", fmt_cache(pf.l2_kb)),
                    LumaKeyValueItem::new("L3 缓存", fmt_cache(pf.l3_kb)),
                ],
            );
            let kv_h = kv.preferred_height();
            c.push_clip(viewport_r);
            let cpu_chart_h = if self.cpu_logical_view && !self.core_charts.is_empty() {
                let n = self.core_charts.len();
                let cols = if n <= 4 {
                    2
                } else if n <= 12 {
                    4
                } else if n <= 20 {
                    5
                } else {
                    6
                };
                let rows = n.div_ceil(cols);
                let gap = 5.0;
                let min_grid_h = rows as f32 * 64.0 + (rows.saturating_sub(1)) as f32 * gap;
                let chart_h = (avail_h - kv_h - 12.0).max(min_grid_h);
                let cw = (inner_w - (cols - 1) as f32 * gap) / cols as f32;
                let ch = ((chart_h - (rows - 1) as f32 * gap) / rows as f32).max(60.0);
                for (i, g) in self.core_charts.iter().enumerate() {
                    let r = R::new(
                        inner_x + (i % cols) as f32 * (cw + gap),
                        body_top + (i / cols) as f32 * (ch + gap),
                        cw,
                        ch,
                    );
                    if r.bottom() >= viewport_r.y && r.y <= viewport_r.bottom() {
                        c.draw_sparkline(r, g, vp_cursor, p, alpha);
                    }
                }
                rows as f32 * ch + (rows.saturating_sub(1)) as f32 * gap
            } else {
                let chart_h = (avail_h - kv_h - 12.0).max(180.0);
                let cpu_chart_r = R::new(inner_x, body_top, inner_w, chart_h);
                c.draw_sparkline(cpu_chart_r, &self.history.0[0], vp_cursor, p, alpha);
                chart_h
            };
            let kv_r = R::new(inner_x, body_top + cpu_chart_h + 10.0, inner_w, kv_h);
            c.draw_key_value_grid(kv_r, &kv, p, alpha);
            detail_content_h = cpu_chart_h + 10.0 + kv_h + 12.0;
            c.pop_clip();
        } else if self.perf_device == 1 {
            c.draw_text("内存", R::new(inner_x, detail_r.y + 12.0, 100., 26.), Font::Title, p.text_primary);
            let installed = mem_all.saturating_add(self.table.data.perf.hardware_reserved_bytes);
            c.draw_text(
                &format!("{} 总物理内存", size_gb(installed)),
                R::new(inner_x + 70.0, detail_r.y + 16.0, inner_w - 70.0, 20.),
                Font::Body,
                p.text_secondary,
            );
            let avail = mem_all.saturating_sub(mem_used);
            let cached = self.table.data.perf.cached_bytes.min(avail);
            let free = avail.saturating_sub(cached);
            let comp = LumaMemoryCompositionBar::new("内存组合", vec![
                LumaMemorySegment { label: "使用中".into(), size_label: size_gb(mem_used), bytes: mem_used, color: p.accent },
                LumaMemorySegment { label: "备用/缓存".into(), size_label: size_gb(cached), bytes: cached, color: p.warning },
                LumaMemorySegment { label: "可用".into(), size_label: size_gb(free), bytes: free, color: p.success },
            ]);
            let hw_res = self.table.data.perf.hardware_reserved_bytes;
            let hw_res_txt = if hw_res >= 1024 * 1024 {
                format!("{:.0} MB", hw_res as f64 / MIB)
            } else {
                "—".into()
            };
            let kv = LumaKeyValueGrid::new(
                4,
                vec![
                    LumaKeyValueItem::new("使用中", size_gb(mem_used)).with_accent(p.accent),
                    LumaKeyValueItem::new("可用", size_gb(avail)),
                    LumaKeyValueItem::new(
                        "已提交",
                        format!("{}/{}", size_gb(self.table.data.perf.commit_total), size_gb(self.table.data.perf.commit_limit)),
                    ),
                    LumaKeyValueItem::new("已缓存", size_gb(self.table.data.perf.cached_bytes)),
                    LumaKeyValueItem::new("分页缓冲池", size_gb(self.table.data.perf.paged_pool)),
                    LumaKeyValueItem::new("非分页缓冲池", size_gb(self.table.data.perf.nonpaged_pool)),
                    LumaKeyValueItem::new("硬件保留内存", hw_res_txt),
                    LumaKeyValueItem::new("使用率", format!("{mem_pct:.0}%")),
                ],
            );
            let bar_h = LumaMemoryCompositionBar::preferred_height();
            let kv_h = kv.preferred_height();
            let spark_h = (avail_h - bar_h - kv_h - 22.0).max(160.0);
            c.push_clip(viewport_r);
            c.draw_sparkline(R::new(inner_x, body_top, inner_w, spark_h), &self.history.0[1], vp_cursor, p, alpha);
            let bar_r = R::new(inner_x, body_top + spark_h + 10.0, inner_w, bar_h);
            c.draw_memory_composition_bar(bar_r, &comp, p, alpha);
            let kv_r = R::new(inner_x, bar_r.bottom() + 10.0, inner_w, kv_h);
            c.draw_key_value_grid(kv_r, &kv, p, alpha);
            detail_content_h = spark_h + 10.0 + bar_h + 10.0 + kv_h + 12.0;
            c.pop_clip();
        } else if self.perf_device >= disk_start && self.perf_device < net_start {
            let idx = self.perf_device - disk_start;
            if let (Some(d), Some(ch_rate), Some(ch_act)) = (
                self.table.data.perf.disks.get(idx),
                self.disk_charts.get(idx),
                self.disk_active_charts.get(idx),
            ) {
                let title = format!("磁盘 {} ({})", d.disk_number, d.name);
                c.draw_text(&title, R::new(inner_x, detail_r.y + 12.0, (inner_w * 0.52).max(160.0), 26.), Font::Title, p.text_primary);
                if !d.model.is_empty() {
                    c.draw_text(
                        &d.model,
                        R::new(inner_x + inner_w * 0.52, detail_r.y + 16.0, inner_w * 0.48, 20.),
                        Font::Body,
                        p.text_secondary,
                    );
                }
                let kv = LumaKeyValueGrid::new(
                    4,
                    vec![
                        LumaKeyValueItem::new("活动时间", format!("{:.0}%", d.active_pct)).with_accent(Rgba::from_u8(84, 174, 50, 255)),
                        LumaKeyValueItem::new("平均响应时间", format!("{:.1} 毫秒", d.avg_response_ms)),
                        LumaKeyValueItem::new("读取速度", speed(Some(d.read_bps))),
                        LumaKeyValueItem::new("写入速度", speed(Some(d.write_bps))),
                        LumaKeyValueItem::new("容量 / 可用", format!("{} / {}", size_gb(d.total_bytes), size_gb(d.free_bytes))),
                        LumaKeyValueItem::new("系统磁盘", if d.is_system_disk { "是" } else { "否" }),
                        LumaKeyValueItem::new("页面文件", if d.has_pagefile { "是" } else { "否" }),
                        LumaKeyValueItem::new("类型", d.media_type.clone()),
                    ],
                );
                let kv_h = kv.preferred_height();
                let charts_h = (avail_h - kv_h - 20.0).max(240.0);
                let act_h = (charts_h * 0.60).max(140.0);
                let rate_h = (charts_h - act_h - 8.0).max(96.0);
                c.push_clip(viewport_r);
                let act_r = R::new(inner_x, body_top, inner_w, act_h);
                let rate_r = R::new(inner_x, act_r.bottom() + 8.0, inner_w, rate_h);
                c.draw_sparkline(act_r, ch_act, vp_cursor, p, alpha);
                c.draw_sparkline(rate_r, ch_rate, vp_cursor, p, alpha);
                let kv_r = R::new(inner_x, rate_r.bottom() + 10.0, inner_w, kv_h);
                c.draw_key_value_grid(kv_r, &kv, p, alpha);
                detail_content_h = act_h + 8.0 + rate_h + 10.0 + kv_h + 12.0;
                c.pop_clip();
            }
        } else if self.perf_device >= net_start && self.perf_device < gpu_start {
            let idx = self.perf_device - net_start;
            if let (Some(n), Some(ch)) = (self.table.data.perf.nets.get(idx), self.net_charts.get(idx)) {
                c.draw_text(&n.name, R::new(inner_x, detail_r.y + 12.0, (inner_w * 0.4).max(120.0), 26.), Font::Title, p.text_primary);
                c.draw_text(
                    &n.description,
                    R::new(inner_x + inner_w * 0.4, detail_r.y + 16.0, inner_w * 0.6, 20.),
                    Font::Body,
                    p.text_secondary,
                );
                let kv = LumaKeyValueGrid::new(
                    4,
                    vec![
                        LumaKeyValueItem::new("发送", net_speed(n.tx_bps)).with_accent(p.accent),
                        LumaKeyValueItem::new("接收", net_speed(n.rx_bps)),
                        LumaKeyValueItem::new("连接类型", n.conn_type.clone()),
                        LumaKeyValueItem::new("链路速度", format!("{} Mbps", n.link_mbps)),
                        LumaKeyValueItem::new("适配器名称", n.name.clone()),
                        LumaKeyValueItem::new("状态", if n.connected { "已连接" } else { "未连接" }),
                        LumaKeyValueItem::new("IPv4 地址", if n.ipv4.is_empty() { "—".into() } else { n.ipv4.clone() }),
                        LumaKeyValueItem::new("IPv6 地址", if n.ipv6.is_empty() { "—".into() } else { n.ipv6.clone() }),
                    ],
                );
                let kv_h = kv.preferred_height();
                let net_chart_h = (avail_h - kv_h - 12.0).max(180.0);
                c.push_clip(viewport_r);
                let net_chart_r = R::new(inner_x, body_top, inner_w, net_chart_h);
                c.draw_sparkline(net_chart_r, ch, vp_cursor, p, alpha);
                let kv_r = R::new(inner_x, net_chart_r.bottom() + 10.0, inner_w, kv_h);
                c.draw_key_value_grid(kv_r, &kv, p, alpha);
                detail_content_h = net_chart_h + 10.0 + kv_h + 12.0;
                c.pop_clip();
            }
        } else if self.perf_device >= gpu_start {
            let idx = self.perf_device - gpu_start;
            if let (Some(g), Some(ch)) = (self.table.data.perf.gpus.get(idx), self.gpu_charts.get(idx)) {
                c.draw_text(&format!("GPU {idx}"), R::new(inner_x, detail_r.y + 12.0, 100., 26.), Font::Title, p.text_primary);
                let mode_btn_r = R::new(inner_x + inner_w - 132.0, detail_r.y + 10.0, 132.0, 26.0);
                c.draw_text(
                    &g.name,
                    R::new(inner_x + 86.0, detail_r.y + 16.0, (inner_w - 228.0).max(80.0), 20.),
                    Font::Body,
                    p.text_secondary,
                );
                let mode_hov = self.cursor.is_some_and(|(mx, my)| mode_btn_r.contains(mx, my));
                c.draw_button(
                    mode_btn_r,
                    if self.gpu_split_view { "切换为总体视图" } else { "切换为分引擎四图" },
                    ButtonTone::Secondary,
                    p,
                    if mode_hov { 1.0 } else { 0.0 },
                    0.0,
                    alpha,
                );
                self.hits.push((mode_btn_r, Action::PerfGpuModeToggle));

                let total = g.dedicated_bytes.zip(g.shared_bytes).map(|(d,s)| d.saturating_add(s));
                let kind = if g.possible_alias {"疑似镜像"} else {match g.integrated {
                    Some(true) => "集成显卡",
                    Some(false) => "独立显卡",
                    None => "—",
                }};
                let kv = LumaKeyValueGrid::new(
                    4,
                    vec![
                        LumaKeyValueItem::new("利用率", gpu_percent(g.util_pct)).with_accent(p.accent),
                        LumaKeyValueItem::new("专用 GPU 内存", gpu_memory(g.dedicated_bytes, g.vram_dedicated_mb)),
                        LumaKeyValueItem::new("GPU 内存", gpu_memory(total, g.vram_shared_mb + g.vram_dedicated_mb)),
                        LumaKeyValueItem::new("共享 GPU 内存", gpu_memory(g.shared_bytes, g.vram_shared_mb)),
                        LumaKeyValueItem::new(
                            "温度",
                            g.temp_c.map_or_else(|| "无".into(), |t| format!("{t} °C")),
                        ),
                        LumaKeyValueItem::new(
                            "驱动程序版本",
                            if g.driver_version.is_empty() { "—".into() } else { g.driver_version.clone() },
                        ),
                        LumaKeyValueItem::new(
                            "驱动程序日期",
                            if g.driver_date.is_empty() { "—".into() } else { g.driver_date.clone() },
                        ),
                        LumaKeyValueItem::new("适配器类型", kind),
                    ],
                );
                let kv_h = kv.preferred_height();
                let min_engine_h = if self.gpu_split_view { 228.0 } else { 156.0 };
                let charts_total_h = (avail_h - kv_h - 14.0).max(min_engine_h + 152.0);
                let engine_area_h = (charts_total_h * 0.58).max(min_engine_h);
                let mem_each_h = ((charts_total_h - engine_area_h - 14.0) * 0.5).max(68.0);

                c.push_clip(viewport_r);
                if self.gpu_split_view {
                    let gap = 8.0;
                    let cw = (inner_w - gap) * 0.5;
                    let ch_h = (engine_area_h - gap) * 0.5;
                    for slot_idx in 0..4 {
                        let gx = slot_idx % 2;
                        let gy = slot_idx / 2;
                        let eng_idx = ch.slots[slot_idx].min(ch.engines.len() - 1);
                        let sp = &ch.engines[eng_idx];
                        let r = R::new(
                            inner_x + gx as f32 * (cw + gap),
                            body_top + gy as f32 * (ch_h + gap),
                            cw,
                            ch_h,
                        );
                        if let Some(drop_r) = c.draw_sparkline(r, sp, vp_cursor, p, alpha) {
                            if let Some(hit_r) = clipped_hit(drop_r, viewport_r.y, viewport_r.bottom()) {
                                self.hits.push((hit_r, Action::GpuSlotMenu(idx, slot_idx)));
                            }
                        }
                    }
                } else {
                    c.draw_sparkline(
                        R::new(inner_x, body_top, inner_w, engine_area_h),
                        &ch.overall,
                        vp_cursor,
                        p,
                        alpha,
                    );
                }

                let ded_r = R::new(inner_x, body_top + engine_area_h + 7.0, inner_w, mem_each_h);
                let shr_r = R::new(inner_x, ded_r.bottom() + 7.0, inner_w, mem_each_h);
                c.draw_sparkline(ded_r, &ch.vram_dedicated, vp_cursor, p, alpha);
                c.draw_sparkline(shr_r, &ch.vram_shared, vp_cursor, p, alpha);

                let kv_r = R::new(inner_x, shr_r.bottom() + 10.0, inner_w, kv_h);
                c.draw_key_value_grid(kv_r, &kv, p, alpha);
                detail_content_h = engine_area_h + 7.0 + mem_each_h + 7.0 + mem_each_h + 10.0 + kv_h + 12.0;
                c.pop_clip();
            }
        }

        self.perf_detail_scroll
            .set_max_scroll((detail_content_h - viewport_r.h).max(0.0));
        if detail_content_h > viewport_r.h + 1.0 {
            let ratio = (viewport_r.h / detail_content_h).clamp(0.1, 1.0);
            let thumb_h = (viewport_r.h * ratio).max(28.0);
            let max_s = (detail_content_h - viewport_r.h).max(1.0);
            let cur_s = self.perf_detail_scroll.offset().clamp(0.0, max_s);
            let thumb_y = viewport_r.y + 4.0 + (cur_s / max_s) * (viewport_r.h - thumb_h - 8.0).max(0.0);
            c.fill_rounded(
                R::new(viewport_r.right() - 6.0, thumb_y, 3.5, thumb_h),
                1.75,
                p.text_muted.mul_alpha(0.55 * alpha),
            );
        }
    }

    fn draw_app_history_page(&mut self, c: &LumaCanvas, p: &LumaPalette, rect: R, alpha: f32) {
        let hits = draw_list_view_elastic(c, &mut self.app_history_list, rect, p, self.cursor, alpha, self.list_overscroll.offset_dip);
        for lh in hits {
            match lh.kind {
                ListViewHitKind::ColumnHeaderBar => self.hits.push((lh.rect, Action::ColumnHeaderMenu)),
                ListViewHitKind::SortColumn(col) => self.hits.push((lh.rect, Action::Sort(col))),
                ListViewHitKind::ResizeColumn(col) => self.hits.push((lh.rect, Action::ResizeColumn(col))),
                ListViewHitKind::HorizontalScrollBar => self.hits.push((lh.rect, Action::HorizontalScrollBar)),
                ListViewHitKind::VerticalScrollBar => self.hits.push((lh.rect, Action::VerticalScrollBar)),
                ListViewHitKind::SelectRow(idx) | ListViewHitKind::RowExpand(idx) => {
                    if let Some(hit_r) = clipped_hit(lh.rect, rect.y + 28., rect.bottom() - 4.) {
                        self.hits.push((hit_r, Action::RowIdx(idx)));
                    }
                }
            }
        }
    }

    fn draw_startup_page(&mut self, c: &LumaCanvas, p: &LumaPalette, rect: R, alpha: f32) {
        if self.startups_loading && self.startups.is_empty() {
            c.fill_rounded(rect, 10.0, p.card_bg.mul_alpha(0.72 * alpha));
            c.stroke_rounded(rect, 10.0, 1.0, p.card_border.mul_alpha(0.65 * alpha));
            c.draw_text(
                "正在后台读取启动应用与图标…",
                R::new(rect.x + 18.0, rect.y + 14.0, rect.w - 36.0, 22.0),
                Font::Body,
                p.text_secondary.mul_alpha(alpha),
            );
            let row_h = 34.0;
            for i in 0..7usize {
                let y = rect.y + 48.0 + i as f32 * (row_h + 6.0);
                if y + row_h > rect.bottom() - 10.0 {
                    break;
                }
                let bar_a = (0.28 - i as f32 * 0.025).max(0.08) * alpha;
                c.fill_rounded(
                    R::new(rect.x + 16.0, y + 6.0, 18.0, 18.0),
                    4.0,
                    p.text_muted.mul_alpha(bar_a),
                );
                c.fill_rounded(
                    R::new(rect.x + 44.0, y + 8.0, (rect.w * 0.24).clamp(110.0, 220.0), 14.0),
                    4.0,
                    p.text_muted.mul_alpha(bar_a),
                );
                c.fill_rounded(
                    R::new(rect.x + 44.0 + (rect.w * 0.28).clamp(130.0, 260.0), y + 8.0, (rect.w * 0.14).clamp(64.0, 120.0), 14.0),
                    4.0,
                    p.text_muted.mul_alpha(bar_a * 0.8),
                );
                c.fill_rounded(
                    R::new(rect.x + 44.0 + (rect.w * 0.46).clamp(210.0, 400.0), y + 8.0, (rect.w * 0.35).clamp(120.0, 320.0), 14.0),
                    4.0,
                    p.text_muted.mul_alpha(bar_a * 0.65),
                );
            }
        } else {
            let hits = draw_list_view_elastic(c, &mut self.startup_list, rect, p, self.cursor, alpha, self.list_overscroll.offset_dip);
            for lh in hits {
                match lh.kind {
                    ListViewHitKind::ColumnHeaderBar => self.hits.push((lh.rect, Action::ColumnHeaderMenu)),
                    ListViewHitKind::SortColumn(col) => self.hits.push((lh.rect, Action::Sort(col))),
                    ListViewHitKind::ResizeColumn(col) => self.hits.push((lh.rect, Action::ResizeColumn(col))),
                    ListViewHitKind::HorizontalScrollBar => self.hits.push((lh.rect, Action::HorizontalScrollBar)),
                    ListViewHitKind::VerticalScrollBar => self.hits.push((lh.rect, Action::VerticalScrollBar)),
                    ListViewHitKind::SelectRow(idx) | ListViewHitKind::RowExpand(idx) => {
                        if let Some(hit_r) = clipped_hit(lh.rect, rect.y + 28., rect.bottom() - 4.) {
                            self.hits.push((hit_r, Action::RowIdx(idx)));
                        }
                    }
                }
            }
        }
        if !self.startup_first_frame_logged {
            self.startup_first_frame_logged = true;
            let first_frame_ms = self
                .startup_enter_at
                .map(|t| t.elapsed().as_secs_f64() * 1000.0)
                .unwrap_or(0.0);
            tracing::info!(
                target: "luma::startup",
                first_frame_ms = format_args!("{first_frame_ms:.2}"),
                loading = self.startups_loading,
                rows = self.startups.len(),
                "startup page first frame painted"
            );
        }
    }

    fn draw_users_page(&mut self, c: &LumaCanvas, p: &LumaPalette, rect: R, alpha: f32) {
        let hits = draw_list_view_elastic(c, &mut self.user_list, rect, p, self.cursor, alpha, self.list_overscroll.offset_dip);
        for lh in hits {
            match lh.kind {
                ListViewHitKind::ColumnHeaderBar => self.hits.push((lh.rect, Action::ColumnHeaderMenu)),
                ListViewHitKind::SortColumn(col) => self.hits.push((lh.rect, Action::Sort(col))),
                ListViewHitKind::ResizeColumn(col) => self.hits.push((lh.rect, Action::ResizeColumn(col))),
                ListViewHitKind::HorizontalScrollBar => self.hits.push((lh.rect, Action::HorizontalScrollBar)),
                ListViewHitKind::VerticalScrollBar => self.hits.push((lh.rect, Action::VerticalScrollBar)),
                ListViewHitKind::SelectRow(idx) | ListViewHitKind::RowExpand(idx) => {
                    if let Some(hit_r) = clipped_hit(lh.rect, rect.y + 28., rect.bottom() - 4.) {
                        self.hits.push((hit_r, Action::RowIdx(idx)));
                    }
                }
            }
        }
    }

    fn draw_details_page(&mut self, c: &LumaCanvas, p: &LumaPalette, rect: R, alpha: f32) {
        let hits = draw_list_view_elastic(c, &mut self.details_list, rect, p, self.cursor, alpha, self.list_overscroll.offset_dip);
        let top = rect.y + 28.0;
        let bottom = rect.bottom() - 4.0;
        for lh in lv_hits_iter(hits) {
            match lh.kind {
                ListViewHitKind::ColumnHeaderBar => {
                    self.hits.push((lh.rect, Action::ColumnHeaderMenu));
                }
                ListViewHitKind::SortColumn(col) => {
                    self.hits.push((lh.rect, Action::Sort(col)));
                }
                ListViewHitKind::ResizeColumn(col) => {
                    self.hits.push((lh.rect, Action::ResizeColumn(col)));
                }
                ListViewHitKind::HorizontalScrollBar => {
                    self.hits.push((lh.rect, Action::HorizontalScrollBar));
                }
                ListViewHitKind::VerticalScrollBar => {
                    self.hits.push((lh.rect, Action::VerticalScrollBar));
                }
                ListViewHitKind::SelectRow(idx) | ListViewHitKind::RowExpand(idx) => {
                    if let Some(&task_idx) = self.details_order.get(idx) {
                        let k = self.table.data.tasks[task_idx].key;
                        if let Some(hit_r) = clipped_hit(lh.rect, top, bottom) {
                            self.hits.push((hit_r, Action::Row(k)));
                        }
                    }
                }
            }
        }
    }

    fn draw_services_page(&mut self, c: &LumaCanvas, p: &LumaPalette, rect: R, alpha: f32) {
        let hits = draw_list_view_elastic(c, &mut self.service_list, rect, p, self.cursor, alpha, self.list_overscroll.offset_dip);
        for lh in hits {
            match lh.kind {
                ListViewHitKind::ColumnHeaderBar => self.hits.push((lh.rect, Action::ColumnHeaderMenu)),
                ListViewHitKind::SortColumn(col) => self.hits.push((lh.rect, Action::Sort(col))),
                ListViewHitKind::ResizeColumn(col) => self.hits.push((lh.rect, Action::ResizeColumn(col))),
                ListViewHitKind::HorizontalScrollBar => self.hits.push((lh.rect, Action::HorizontalScrollBar)),
                ListViewHitKind::VerticalScrollBar => self.hits.push((lh.rect, Action::VerticalScrollBar)),
                ListViewHitKind::SelectRow(idx) | ListViewHitKind::RowExpand(idx) => {
                    if let Some(hit_r) = clipped_hit(lh.rect, rect.y + 28., rect.bottom() - 4.) {
                        self.hits.push((hit_r, Action::RowIdx(idx)));
                    }
                }
            }
        }
    }

    fn draw_settings_page(&mut self, c: &LumaCanvas, p: &LumaPalette, rect: R, alpha: f32) {
        let sh = c.draw_setting_list(rect, &mut self.setting_list, self.cursor, p, alpha);
        for hit in sh {
            self.hits.push((hit.rect, Action::SettingClick(hit.item_idx, hit.option_idx)));
        }
    }
}

fn lv_hits_iter(hits: Vec<luma_ui::ListViewHit>) -> Vec<luma_ui::ListViewHit> {
    hits
}

fn expand_env_vars(input: &str) -> String {
    let mut out = input.to_string();
    for var in [
        "ProgramFiles",
        "ProgramFiles(x86)",
        "LocalAppData",
        "AppData",
        "SystemRoot",
        "WinDir",
        "USERPROFILE",
        "ProgramData",
    ] {
        let token = format!("%{var}%");
        if out.to_ascii_lowercase().contains(&token.to_ascii_lowercase()) {
            if let Ok(val) = std::env::var(var) {
                let low = out.to_ascii_lowercase();
                let tok_low = token.to_ascii_lowercase();
                if let Some(pos) = low.find(&tok_low) {
                    out.replace_range(pos..pos + token.len(), &val);
                }
            }
        }
    }
    out
}

pub fn extract_startup_icon_path(cmd: &str) -> Option<String> {
    let trimmed = cmd.trim();
    if trimmed.is_empty() {
        return None;
    }
    let raw = if let Some(rest) = trimmed.strip_prefix('"') {
        rest.split('"').next().unwrap_or("").trim()
    } else if let Some(pos) = trimmed.to_ascii_lowercase().find(".exe") {
        trimmed[..pos + 4].trim()
    } else if let Some(pos) = trimmed.to_ascii_lowercase().find(".lnk") {
        trimmed[..pos + 4].trim()
    } else {
        trimmed.split_whitespace().next().unwrap_or("").trim()
    };
    if raw.is_empty() {
        return None;
    }
    Some(expand_env_vars(raw))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dialog_mouse_actions_match_visible_buttons_and_capture() {
        let mut v = View::default();
        v.dialog.open_guarded("结束任务？", "测试", "结束任务");
        let vp = R::new(0., 0., v.last_w, v.last_h);
        let center = |r: R| (r.x + r.w / 2., r.y + r.h / 2.);
        let (left, right) = v.dialog.button_rects(v.dialog.panel_rect(vp));
        let (cancel, confirm) = (center(left), center(right));
        v.press(cancel);
        assert_eq!(v.release(cancel), Some(Action::DialogCancel));
        v.press(confirm);
        assert_eq!(v.release(cancel), None);
        v.press(confirm);
        v.cancel();
        assert_eq!(v.release(confirm), None);
        v.press(confirm);
        assert_eq!(v.release(confirm), Some(Action::DialogConfirm));
        assert_eq!(v.release(confirm), None);
        v.dialog.open_guarded_ack("风险", "测试", "已了解", "结束");
        let panel = v.dialog.panel_rect(vp);
        let confirm = center(v.dialog.button_rects(panel).1);
        v.press(confirm);
        assert_eq!(v.release(confirm), None);
        let ack = center(v.dialog.acknowledgement_rect(panel).unwrap());
        v.press(ack);
        assert_eq!(v.release(ack), None);
        assert!(v.dialog.confirm_allowed());
        v.press(confirm);
        assert_eq!(v.release(confirm), Some(Action::DialogConfirm));
    }

    #[test]
    fn grouping_and_tree_switch_cleanly() {
        let mut v = View::default();
        let mut a = Task::default();
        a.key = Key { pid: 100, born: 1 };
        a.name = "app.exe".into();
        a.group = ProcessGroup::App;
        let mut b = Task::default();
        b.key = Key { pid: 200, born: 2 };
        b.name = "svchost.exe".into();
        b.group = ProcessGroup::Windows;
        v.receive(Sample {
            tasks: vec![a, b],
            cores: 4,
            ..Default::default()
        });
        assert!(v.table.list.rows.len() >= 4); // 2 group headers + 2 rows
        v.collapsed_groups.insert(0);
        v.rebuild_active_page_rows();
        assert_eq!(v.table.list.rows.len(), 3); // App collapsed, Windows expanded
    }

    #[test]
    fn right_click_preserves_selection_in_grouped_mode_and_no_subtitle() {
        let mut v = View::default();
        let mut a = Task::default();
        a.key = Key { pid: 100, born: 1 };
        a.name = "app.exe".into();
        a.group = ProcessGroup::App;
        a.allowed = true;
        let mut b = Task::default();
        b.key = Key { pid: 200, born: 2 };
        b.name = "svchost.exe".into();
        b.group = ProcessGroup::Windows;
        b.allowed = true;
        v.receive(Sample {
            tasks: vec![a, b],
            cores: 4,
            ..Default::default()
        });
        assert!(v.title_bar.subtitle.is_none());
        let target = Key { pid: 200, born: 2 };
        v.open_process_menu(target, (120.0, 140.0));
        assert_eq!(v.table.selected, Some(target));
        assert_eq!(v.table.list.selected_ids, vec!["200-2".to_string()]);
        assert!(v.luma_menu.open);
        for _ in 0..4 {
            v.luma_menu.tick(1.0 / 60.0);
        }
        assert!(v.luma_menu.is_visible());
    }

    #[test]
    fn gpu_charts_preserve_missing_samples_and_reset_on_luid_change() {
        let mut v = View::default();
        let card = |luid, shared_bytes| GpuTelemetry {
            luid, shared_bytes, vram_shared_mb: 4096, ..Default::default()
        };
        for ids in [[1, 2], [2, 1]] {
            v.receive(Sample {
                perf: PerfTelemetry {
                    gpus: vec![card(ids[0], Some(0)), card(ids[1], Some(16777216))],
                    ..Default::default()
                },
                ..Default::default()
            });
            let ch = &v.gpu_charts[1];
            assert_eq!(ch.luid, ids[1]);
            assert!(ch.engines[0].samples.is_empty());
            assert!(ch.vram_dedicated.samples.is_empty());
            assert_eq!(ch.vram_shared.samples, vec![0.015625]);
            assert_eq!(v.gpu_charts[0].vram_shared.samples, vec![0.]);
        }
    }

    #[test]
    fn details_cmdline_column_uses_real_command_line() {
        let mut v = View::default();
        let mut t = Task::default();
        t.key = Key { pid: 88, born: 9 };
        t.name = "LumaCmdAlpha.exe".into();
        t.path = Some(std::path::PathBuf::from(r"C:\样例\LumaCmdAlpha.exe"));
        t.cmdline = CmdLine::Available(r#""C:\样例\LumaCmdAlpha.exe" --who alpha "两 个""#.into());
        v.receive(Sample { tasks: vec![t], ..Default::default() });
        assert!(v.wants_cmdline() == false);
        v.page = TaskmgrPage::Details;
        let ci = v.details_list.columns.iter().position(|c| c.id == "cmdline").expect("cmdline column");
        assert_eq!(ci, 43);
        v.details_list.columns[ci].visible = true;
        assert!(v.wants_cmdline());
        v.rebuild_active_page_rows();
        assert_eq!(v.details_list.rows[0].cells[43].text, r#""C:\样例\LumaCmdAlpha.exe" --who alpha "两 个""#);
        v.details_list.sort_col_idx = Some(43);
        v.details_list.sort_asc = true;
        v.rebuild_active_page_rows();
        assert_eq!(v.details_list.rows[0].cells[43].text, r#""C:\样例\LumaCmdAlpha.exe" --who alpha "两 个""#);
    }

    #[test]
    fn gpu_slot_menu_and_search_context_menu_work() {
        let mut v = View::default();
        v.receive(Sample {
            perf: crate::model::PerfTelemetry {
                gpus: vec![GpuTelemetry {
                    name: "RTX 2080 Ti".into(),
                    util_pct: Some(22.0),
                    ..Default::default()
                }],
                ..Default::default()
            },
            ..Default::default()
        });
        v.open_gpu_slot_menu(0, 0, (200.0, 200.0));
        assert!(v.luma_menu.open);
        let panel = v.luma_menu.panels[0].rect();
        let res = v.luma_menu.handle_click(panel.x + 40.0, panel.y + 26.0 + 4.0 + 4.0 * 31.0 + 10.0);
        match res {
            luma_ui::MenuClickResult::Action(id) => {
                assert_eq!(v.menu_action_from_id(&id), Some(Action::GpuSlotSet(0, 0, 4)));
            }
            other => panic!("expected Action, got {other:?}"),
        }
        v.open_search_context_menu((300.0, 100.0), true);
        assert!(v.search.focused);
        assert!(v.luma_menu.open);
        assert_eq!(v.menu_action_from_id("search_tf:paste"), Some(Action::SearchTextOp(2)));
    }
}


#[cfg(test)]
mod settings_render {
    use super::*;
    use windows::Win32::{Graphics::{Direct2D::{Common::*, *}, DirectWrite::*,
        Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM, Imaging::*}, System::Com::*};

    #[test]
    fn settings_responsive_controls() -> windows::core::Result<()> {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            let result = frames();
            CoUninitialize();
            result
        }
    }

    fn frames() -> windows::core::Result<()> {
        unsafe {
            let wic: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            for (w, h, dpi, dark) in [(1100u32,800u32,96f32,true),(840,660,120.,false)] {
                let bitmap = wic.CreateBitmap(w,h,&GUID_WICPixelFormat32bppPBGRA,WICBitmapCacheOnLoad)?;
                let props = D2D1_RENDER_TARGET_PROPERTIES {
                    r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                    pixelFormat: D2D1_PIXEL_FORMAT { format:DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode:D2D1_ALPHA_MODE_PREMULTIPLIED },
                    dpiX:dpi, dpiY:dpi, ..Default::default()
                };
                let target = factory.CreateWicBitmapRenderTarget(&bitmap,&props)?;
                let mut c = LumaCanvas::from_render_target(factory.clone(),write.clone(),target)?;
                let mut v = View::default();
                v.dark = dark;
                v.switch_page(TaskmgrPage::Settings);
                let mut render = |v: &mut View, tag: &str| -> windows::core::Result<()> {
                    c.begin_draw(palette(dark).window_bg);
                    v.draw(&mut c, w as f32*96./dpi, h as f32*96./dpi);
                    c.end_draw()?;
                    if let Some(out) = std::env::var_os("LUMA_TM_FRAMES") {
                        let mut bytes = vec![0; (w*h*4) as usize];
                        bitmap.CopyPixels(std::ptr::null(),w*4,&mut bytes)?;
                        std::fs::write(std::path::PathBuf::from(out).join(format!("{w}-{h}-{tag}.bgra")),bytes).unwrap();
                    }
                    Ok(())
                };
                for _ in 0..120 { v.step(1./60.); }
                render(&mut v, "initial")?;
                let point = |view: &View, i, opt| {
                    let r = view.hits.iter().find(|(_,a)| *a == Action::SettingClick(i,opt)).unwrap().0;
                    (r.x+r.w*0.5, r.y+r.h*0.5)
                };
                let pt = point(&v,0,2);
                v.hover(Some(pt));
                v.press(pt);
                assert_eq!(v.release(pt),Some(Action::SettingClick(0,2)));
                v.settings.follow_theme=false;
                v.settings.dark=true;
                v.sync_settings_ui();
                for _ in 0..4 { v.step(1./60.); }
                render(&mut v,"moving")?;
                if !dark { assert!(v.wheel(-1000.)); }
                for _ in 0..120 { v.step(1./60.); }
                render(&mut v,"bottom")?;
                let pt = point(&v,6,0);
                v.press(pt);
                assert_eq!(v.release(pt),Some(Action::SettingClick(6,0)));
                assert!(dark || !v.hits.iter().any(|(_,a)| *a == Action::SettingClick(0,2)));
            }
            Ok(())
        }
    }
}

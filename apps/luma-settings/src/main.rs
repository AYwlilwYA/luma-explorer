#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

#[cfg(windows)]
mod device;
#[cfg(windows)]
mod media;
#[cfg(windows)]
mod personal;
#[cfg_attr(not(windows), allow(dead_code))]
mod pending_queue;
mod sys_backend;
#[cfg(windows)]
mod windows_pages;
#[cfg(windows)]
mod workspace;

#[cfg(windows)]
mod native;

pub const TAB_COUNT: usize = 8;
const FIRST_EXTRA: usize = shell_protocol::settings_page::LAST + 1;
const EXTRA: [TabMeta; 6] = [
    TabMeta {
        title: "账户",
        subtitle: "个人信息和登录环境",
    },
    TabMeta {
        title: "时间和语言",
        subtitle: "日期、时间和区域格式",
    },
    TabMeta {
        title: "游戏",
        subtitle: "游戏模式、游戏栏和捕获",
    },
    TabMeta {
        title: "辅助功能",
        subtitle: "视觉效果与键盘辅助",
    },
    TabMeta {
        title: "隐私和安全性",
        subtitle: "应用权限和访问状态",
    },
    TabMeta {
        title: "Windows 更新",
        subtitle: "更新状态和最近的更新记录",
    },
];
const LAST_CATEGORY: usize = FIRST_EXTRA + EXTRA.len() - 1;
#[derive(Debug, Clone, Copy)]
pub struct TabMeta {
    pub title: &'static str,
    pub subtitle: &'static str,
}
pub const SETTINGS_TABS: [TabMeta; TAB_COUNT] = [
    TabMeta {
        title: "电源与睡眠",
        subtitle: "电源计划和闲置超时",
    },
    TabMeta {
        title: "系统",
        subtitle: "显示、声音、电源、存储、多任务和剪贴板",
    },
    TabMeta {
        title: "应用",
        subtitle: "登录时启动的程序和已安装的应用",
    },
    TabMeta {
        title: "个性化",
        subtitle: "主题、状态栏、Dock、文件管理器和右键菜单",
    },
    TabMeta {
        title: "文件管理器",
        subtitle: "Luma Files 的列表和窗格",
    },
    TabMeta {
        title: "右键菜单与系统接管",
        subtitle: "选择由 Luma 管理的桌面功能",
    },
    TabMeta {
        title: "蓝牙和其他设备",
        subtitle: "蓝牙、鼠标、滚轮和键盘",
    },
    TabMeta {
        title: "网络和 Internet",
        subtitle: "Wi-Fi、网络连接和代理",
    },
];
pub fn parse_initial_tab_arg<I, S>(args: I) -> usize
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        let a = arg.as_ref();
        if a == "--apps" { return shell_protocol::settings_page::APPS; }
        if a == "--desktop-mode" { return shell_protocol::settings_page::DESKTOP_MODE; }
        if a == "--takeover" { return shell_protocol::settings_page::TAKEOVER; }
        let value = if a == "--tab" {
            iter.next().and_then(|v| v.as_ref().parse::<usize>().ok())
        } else {
            a.strip_prefix("--tab=")
                .and_then(|v| v.parse::<usize>().ok())
        };
        if let Some(idx) = value {
            return if idx <= shell_protocol::settings_page::LAST_ROUTE {
                idx
            } else {
                TAB_COUNT - 1
            };
        }
    }
    shell_protocol::settings_page::HOME
}

#[cfg(not(windows))]
fn main() {
    let tab = parse_initial_tab_arg(std::env::args().skip(1));
    println!(
        "luma-settings is a native Windows Direct2D application (initial tab: {} - {}).",
        tab,
        SETTINGS_TABS
            .get(tab)
            .map_or("Luma 设置", |meta| meta.title)
    );
}

#[cfg(windows)]
fn main() {
    win_app::run();
}

#[cfg(windows)]
mod win_app {

    use crate::media::Control;
    use crate::{
        EXTRA, FIRST_EXTRA, LAST_CATEGORY, device, media, native, personal, sys_backend,
        windows_pages,
    };
    use luma_ui::{LumaIcon, LumaMenu, MenuClickResult, TextFieldState};
    use serde_json::{Value, json};
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_SHIFT};
    use windows::Win32::UI::WindowsAndMessaging::{
        MINMAXINFO, SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos, WM_CHAR, WM_GETMINMAXINFO,
        WM_KEYDOWN, WM_RBUTTONUP,
    };
    use windows::core::GUID;
    mod app_icons;
    mod app_popup;
    mod bluetooth;
    mod accent;
    mod app_sort;
    mod targets;
    mod wireless;
    mod printers;
    mod terminal;
    mod font_jobs;
    mod takeover;
    mod defaults;
    mod directory;
    use targets::NativeTarget;
    mod navigation;
    use navigation::*;
    mod panels;
    mod menu_layout;
    mod system_ui;
    mod system_launch;
    use system_ui::SystemUi;
    mod view;
    use crate::{SETTINGS_TABS, TAB_COUNT, parse_initial_tab_arg};
    use luma_ui::{
        FramePacer, HoverDeck, LumaCanvas, LumaPalette, LumaTitleBar, PageTransition, RectF,
        control_panel::PanelInk, SlideIndicator, SpringScroll, TitleBarButton,
        set_global_motion_level,
    };
    use panels::*;
    use shell_protocol::{DockStyle, MotionLevel, ShellConfig, ThemeMode};
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::path::PathBuf;
    use view::*;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows::Win32::Graphics::Dwm::{
        DWMWCP_ROUND, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE,
        DWMWA_WINDOW_CORNER_PREFERENCE, DwmSetWindowAttribute,
    };
    use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, PAINTSTRUCT, ScreenToClient};
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::HiDpi::{
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow, SetProcessDpiAwarenessContext,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DispatchMessageW,
        FindWindowW, GetClientRect, GetMessageW, GetSystemMetrics, GetWindowRect, HTBOTTOM,
        HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCAPTION, HTCLIENT, HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT,
        HTTOPRIGHT, IDC_ARROW, IsZoomed, KillTimer, LoadCursorW, MSG, NCCALCSIZE_PARAMS,
        PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SM_CXPADDEDBORDER,
        SM_CXSIZEFRAME, SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE, SW_SHOW, SWP_FRAMECHANGED,
        SWP_NOMOVE, SWP_NOSIZE, SetForegroundWindow, SetTimer, ShowWindow, TranslateMessage,
        WINDOW_EX_STYLE, WM_CANCELMODE, WM_CAPTURECHANGED, WM_CLOSE, WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND,
        WM_KILLFOCUS, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCCALCSIZE,
        WM_NCHITTEST, WM_PAINT, WM_SIZE, WM_SYSKEYDOWN, WM_TIMER, WM_XBUTTONUP, WNDCLASSW,
        WS_OVERLAPPEDWINDOW,
    };
    use windows::core::{PCWSTR, w};

    pub(super) const TITLE_BAR_H: f32 = 38.0;
    const ID_ANIM_TIMER: usize = 1;
    const ID_DATA_TIMER: usize = 2;
    const WM_MOUSELEAVE: u32 = 0x02A3;

    const ID_LIVE_TIMER: usize = 5;
    const ID_UPDATE_TIMER: usize = 0x7190;
    const ID_CARET_TIMER: usize = 3;
    const ID_STATUS_TIMER: usize = 4;
    #[derive(Debug, Clone, PartialEq)]
    enum Action {
        Choose(u32, usize, Vec<(&'static str, Action)>),
        SelectTab(usize),
        Visit(Page),
        SystemUi(SystemUi),
        Breadcrumb(Page),
        Locate(usize),
        Back,
        Search,
        Clear,
        Refresh,
        ShowComponents,
        FolderOptions,
        SortApps(app_sort::Order),
        PickAccent,
        Surface(Option<usize>),
        Set(Area, &'static str, Value),
        SetMenuItem(shell_protocol::menu_policy::MenuOption, bool),
        Arrange(menu_layout::Edit),
        ReloadFiles,
        Workspace(crate::workspace::Command),
        Wireless(wireless::Event),
        Bluetooth(bluetooth::Event),
        Printer(String, u8),
        Queue(printers::JobAction),
        External(usize),
        Terminal(String),
        Defaults(defaults::Event),
        SetTakeover(usize, bool),
        SetDesktop(platform_win32::takeover::DesktopMode),
        LaunchTakeover(usize),
        Change(String, i32, Option<GUID>),
        Slider(String),
        Activate(GUID),
        Proxy(bool),
        Remove(String, String),
        Uninstall(String, String),
        Cancel,
        Scroll,
    }
    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Area {
        Shell,
        Files,
        Menu,
    }
    type HitRegion = luma_ui::control_panel::PanelHit<Action>;

    #[derive(Debug, Clone, serde::Deserialize)]
    #[serde(default)]
    struct UiTokens {
        stiffness: f32,
        damping: f32,
        radius: f32,
        reveal_radius: f32,
        reveal_intensity: f32,
        ripple_strength: f32,
    }

    impl Default for UiTokens {
        fn default() -> Self {
            Self {
                stiffness: 340.0,
                damping: 22.0,
                radius: 10.0,
                reveal_radius: luma_ui::DEFAULT_REVEAL_RADIUS,
                reveal_intensity: luma_ui::DEFAULT_REVEAL_INTENSITY,
                ripple_strength: luma_ui::click_feedback::DEFAULT_STRENGTH,
            }
        }
    }

    impl UiTokens {
        fn load() -> Self {
            let base = std::env::var_os("LOCALAPPDATA")
                .map(PathBuf::from)
                .unwrap_or_else(std::env::temp_dir);
            let path = base.join("LumaShell").join("luma-ui-tokens.json");
            let mut t = std::fs::read_to_string(&path)
                .ok()
                .and_then(|s| serde_json::from_str::<Self>(&s).ok())
                .unwrap_or_default();
            t.stiffness = t.stiffness.clamp(120.0, 600.0);
            t.damping = t.damping.clamp(10.0, 50.0);
            t.radius = t.radius.clamp(2.0, 18.0);
            t.reveal_radius = t.reveal_radius.clamp(50.0, 240.0);
            t.reveal_intensity = t.reveal_intensity.clamp(0.0, 1.2);
            t.ripple_strength = t.ripple_strength.clamp(0.0, 0.45);
            t
        }

    }

    struct FilesPrefs {
        restore_tabs_on_startup: bool,
        ctx_open_with: bool,
        files_motion: MotionLevel,
        show_hidden: bool,
        show_system: bool,
        show_extensions: bool,
        show_checkboxes: bool,
        show_nav_pane: bool,
        recursive_folder_sizes: bool,
        compact_rows: bool,
        show_preview_pane: bool,
        ctx_third_party: bool,
        ctx_new_tab: bool,
        ctx_copy_path: bool,
        ctx_zip: bool,
        ctx_sendto: bool,
        ctx_tags_row: bool,
        menu_options: Vec<(shell_protocol::menu_policy::MenuOption, bool)>,
        menu_layout: menu_layout::Layout,
    }

    impl Default for FilesPrefs {
        fn default() -> Self {
            Self {
                restore_tabs_on_startup: true,
                ctx_open_with: true,
                files_motion: MotionLevel::Full,
                show_hidden: false,
                show_system: false,
                show_extensions: true,
                show_checkboxes: false,
                show_nav_pane: true,
                recursive_folder_sizes: false,
                compact_rows: true,
                show_preview_pane: true,
                ctx_third_party: true,
                ctx_new_tab: true,
                ctx_copy_path: true,
                ctx_zip: true,
                ctx_sendto: true,
                ctx_tags_row: true,
                menu_options: Vec::new(),
                menu_layout: Default::default(),
            }
        }
    }

    const SYSTEM_DATA_READY: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 1;
    #[derive(Default)]
    struct Data {
        plans: Vec<native::Plan>,
        power: Vec<Control>,
        media: Vec<Control>,
        displays: Vec<Control>,
        level_names: Vec<(String, String)>,
        devices: Vec<Control>,
        bt: Option<bluetooth::Inventory>,
        details: Vec<Control>,
        personal: Vec<Control>,
        windows: Vec<Control>,
        inputs: Vec<Control>,
        proxy: Option<Result<sys_backend::ProxyState, String>>,
        startups: Vec<sys_backend::StartupAppEntry>,
        installed: Vec<sys_backend::InstalledAppEntry>,
        include_components: bool,
        app_sort: app_sort::Order,
        appearance: Vec<Control>,
        config: Option<ConfigSnapshot>,
    }
    enum ConfigSnapshot {
        Shell(ShellConfig),
        Files(FilesPrefs),
    }
    struct Job {
        displays: bool,
        tab: usize,
        start: std::time::Instant,
        write: bool,
        action: Option<Action>,
        timed_out: bool,
        rx: std::sync::mpsc::Receiver<Result<(Data, Result<String, String>), String>>,
    }
    #[derive(Debug, Clone, Copy)]
    struct RubberBandOverscroll {
        offset_dip: f32,
        velocity: f32,
    }

    impl RubberBandOverscroll {
        const MAX_OFFSET_DIP: f32 = 32.0;

        const fn rest() -> Self {
            Self { offset_dip: 0.0, velocity: 0.0 }
        }

        fn reset(&mut self) {
            self.offset_dip = 0.0;
            self.velocity = 0.0;
        }

        fn is_animating(&self) -> bool {
            self.offset_dip.abs() >= 0.15 || self.velocity.abs() >= 0.5
        }

        fn push_impulse(&mut self, delta_dip: f32) {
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

        fn step(&mut self, dt_secs: f32) -> bool {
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

    struct AppState {
        hwnd: HWND,
        canvas: Option<LumaCanvas>,
        width_dip: f32,
        height_dip: f32,
        dpi: f32,
        page: Page,
        positions: HashMap<Page, f32>,
        history: Vec<ReturnPoint>,
        future: Vec<ReturnPoint>,
        catalog_len: usize,
        switch_tab_msg: u32,
        reload_shell_msg: u32,

        // Motion-first components from luma-ui
        pacer: FramePacer,
        timer_running: bool,
        reveal_dirty: bool,
        tab_indicator: SlideIndicator,
        page_transition: PageTransition,
        panel_scroll: luma_ui::control_panel::PanelScroll,
        scroll: SpringScroll,
        scroll_overscroll: RubberBandOverscroll,
        hover_deck: HoverDeck<u32>,
        ripples: PanelInk,
        title_bar: LumaTitleBar,
        pressed_title_btn: Option<TitleBarButton>,
        ui_tokens: UiTokens,

        seg_indicators: HashMap<u32, SlideIndicator>,
        last_scroll_y: f32,
        tracking_mouse: bool,
        cursor_pos: Option<(f32, f32)>,
        pressed_id: Option<u32>,
        hits: Vec<HitRegion>,

        // Live backend state
        shell_cfg: ShellConfig,
        files_prefs: FilesPrefs,

        app_icons: app_icons::AppIcons,
        popup: app_popup::AppPopup,
        bluetooth: bluetooth::State,
        system_launch: Option<system_launch::Launch>,
        refresh_on_return: bool,
        data: Data,
        jobs: Vec<Job>,
        pending_changes: crate::pending_queue::PendingActionQueue<Action>,
        wireless: wireless::State,
        printers: printers::State,
        fonts: font_jobs::State,
        takeover: takeover::State,
        defaults: defaults::State,
        toggle_errors: HashMap<String, String>,
        status_toast: String,
        failed: bool,
        system_light: bool,
        search: TextFieldState,
        search_menu: LumaMenu,
        rows: Vec<Row>,
        visible: Vec<usize>,
        keyboard_focus: bool,
        choice_actions: Vec<Action>,
        selected: Option<usize>,
        audio_stream: Option<(std::sync::mpsc::Sender<i32>, i32)>,
        dragging: Option<(String, RectF, i32)>,
        scrollbar: Option<(RectF, f32)>,
        picker: Option<luma_ui::color_picker::Picker>,
        confirm: Option<Action>,
        high_surrogate: Option<u16>,
    }
    thread_local! {
        static APP: RefCell<Option<AppState>> = const { RefCell::new(None) };
    }

    fn load_shell_config() -> ShellConfig {
        let path = sys_backend::shell_config_path();
        std::fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str::<ShellConfig>(&s).ok())
            .unwrap_or_default()
    }

    fn load_menu_options(cm: Option<&Value>) -> Vec<(shell_protocol::menu_policy::MenuOption, bool)> {
        use shell_protocol::menu_policy::{DESKTOP_INDEX, FILES_INDEX, MenuOption};
        use std::collections::BTreeMap;
        let mut index = BTreeMap::new();
        for file in [DESKTOP_INDEX, FILES_INDEX] {
            if let Ok(bytes) = std::fs::read(sys_backend::luma_config_dir().join(file))
                && let Ok(items) = serde_json::from_slice::<BTreeMap<String, MenuOption>>(&bytes)
            {
                index.extend(items.into_values().map(|item| (item.id(), item)));
            }
        }
        let disabled = cm.and_then(|v| v.get("disabled_shell_ext_ids")).and_then(Value::as_array);
        index.into_values().map(|item| {
            let on = !disabled.is_some_and(|ids| ids.iter().any(|id| id.as_str().is_some_and(|s| item.matches(s))));
            (item, on)
        }).collect()
    }

    fn load_files_prefs() -> FilesPrefs {
        files_prefs_from(&sys_backend::read_json_object(&sys_backend::files_config_path()))
    }

    fn files_prefs_from(val: &Value) -> FilesPrefs {
        let get_b = |k: &str, d: bool| val.get(k).and_then(|v| v.as_bool()).unwrap_or(d);
        let cm = val.get("context_menu");
        let cm_b = |k: &str, d: bool| {
            cm.and_then(|o| o.get(k))
                .and_then(|v| v.as_bool())
                .unwrap_or(d)
        };
        FilesPrefs {
            restore_tabs_on_startup: get_b("restore_tabs_on_startup", true),
            ctx_open_with: cm_b("show_open_with", true),
            files_motion: val
                .get("motion_level")
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or(MotionLevel::Full),
            show_hidden: get_b("show_hidden", false),
            show_system: get_b("show_system", false),
            show_extensions: get_b("show_extensions", true),
            show_checkboxes: get_b("show_checkboxes", false),
            show_nav_pane: get_b("show_nav_pane", true),
            recursive_folder_sizes: get_b("recursive_folder_sizes", false),
            compact_rows: get_b("compact_rows", true),
            show_preview_pane: get_b("preview_open", true),
            ctx_third_party: cm_b("load_shell_extensions", true),
            ctx_new_tab: cm_b("show_new_tab", true),
            ctx_copy_path: cm_b("show_copy_path", true),
            ctx_zip: cm_b("show_zip", true),
            ctx_sendto: cm_b("show_sendto", true),
            ctx_tags_row: cm_b("show_tags_row", true),
            menu_options: load_menu_options(cm),
            menu_layout: menu_layout::Layout::read(cm),
        }
    }

    fn motion_level_to_u8(m: MotionLevel) -> u8 {
        match m {
            MotionLevel::Off => 0,
            MotionLevel::Reduced => 1,
            MotionLevel::Full => 2,
        }
    }

    impl AppState {
        fn new(hwnd: HWND, initial_tab: usize, switch_tab_msg: u32, reload_shell_msg: u32) -> Self {
            let shell_cfg = load_shell_config();
            set_global_motion_level(motion_level_to_u8(shell_cfg.motion_level));
            let files_prefs = load_files_prefs();
            let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as f32;
            let mut rc = RECT::default();
            let _ = unsafe { GetClientRect(hwnd, &mut rc) };
            let w_px = (rc.right - rc.left).max(1) as u32;
            let h_px = (rc.bottom - rc.top).max(1) as u32;
            let canvas = LumaCanvas::new(hwnd, w_px, h_px, dpi).ok();

            let mut page_transition = PageTransition::new(14.0);
            page_transition.trigger(1.0);

            let page = Page::entry(initial_tab);
            let nav_layout = luma_ui::control_panel::PanelLayout {
                width: w_px as f32 * 96. / dpi,
                height: (h_px as f32 * 96. / dpi - TITLE_BAR_H).max(1.0),
                count: 0,
                kind: luma_ui::control_panel::PanelKind::Home,
            };
            let tab_y = nav_layout.nav_y(NAV.len(), nav_index(page.section()));
            let mut st = Self {
                hwnd,
                canvas,
                width_dip: w_px as f32 * 96.0 / dpi,
                height_dip: h_px as f32 * 96.0 / dpi,
                dpi,
                page,
                positions: HashMap::new(),
                history: Vec::new(),
                future: Vec::new(),
                catalog_len: 0,
                switch_tab_msg,
                reload_shell_msg,
                pacer: FramePacer::new(),
                timer_running: false,
                reveal_dirty: false,
                tab_indicator: SlideIndicator::new(tab_y, nav_layout.nav_h(NAV.len())),
                page_transition,
                panel_scroll: Default::default(),
                scroll: SpringScroll::new(),
                scroll_overscroll: RubberBandOverscroll::rest(),
                hover_deck: HoverDeck::new(),
                ripples: PanelInk::default(),
                title_bar: LumaTitleBar::new("Luma 设置", ""),
                pressed_title_btn: None,
                ui_tokens: UiTokens::load(),

                seg_indicators: HashMap::new(),
                last_scroll_y: 0.0,
                tracking_mouse: false,
                cursor_pos: None,
                pressed_id: None,
                hits: Vec::new(),
                shell_cfg,
                files_prefs,

                app_icons: Default::default(),
                popup: Default::default(),
                bluetooth: Default::default(),
                system_launch: None,
                refresh_on_return: false,
                data: Data::default(),
                jobs: Vec::new(),
                pending_changes: crate::pending_queue::PendingActionQueue::default(),
                wireless: Default::default(),
                printers: Default::default(),
                fonts: Default::default(),
                takeover: Default::default(),
                defaults: Default::default(),
                toggle_errors: HashMap::new(),
                status_toast: String::new(),
                failed: false,
                system_light: native::system_light(),
                search: TextFieldState::default(),
                search_menu: LumaMenu::default(),
                rows: Vec::new(),
                visible: Vec::new(),
                keyboard_focus: false,
                choice_actions: Vec::new(),
                selected: None,
                audio_stream: None,
                dragging: None,
                scrollbar: None,
                picker: None,
                confirm: None,
                high_surrogate: None,
            };
            st.apply_motion_tokens();
            st.rebuild();
            st.apply_dwm_theme();
            st.ensure_anim_timer();
            st
        }

        fn is_dark(&self) -> bool {
            self.shell_cfg.theme_mode == ThemeMode::Dark
                || (self.shell_cfg.theme_mode == ThemeMode::System && !self.system_light)
        }

        fn palette(&self) -> LumaPalette {
            LumaPalette::for_dark_mode(self.is_dark())
        }

        fn apply_dwm_theme(&self) {
            let dark: i32 = if self.is_dark() { 1 } else { 0 };
            let backdrop: i32 = 2; // DWMSBT_MAINWINDOW (Mica)
            unsafe {
                let _ = DwmSetWindowAttribute(
                    self.hwnd,
                    DWMWA_USE_IMMERSIVE_DARK_MODE,
                    &dark as *const i32 as *const _,
                    core::mem::size_of::<i32>() as u32,
                );
                let _ = DwmSetWindowAttribute(
                    self.hwnd,
                    DWMWA_SYSTEMBACKDROP_TYPE,
                    &backdrop as *const i32 as *const _,
                    core::mem::size_of::<i32>() as u32,
                );
            }
        }

        fn apply_motion_tokens(&mut self) {
            let t = &self.ui_tokens;
            self.hover_deck.set_spring_params(t.stiffness, t.damping);
            self.tab_indicator.pos.stiffness = t.stiffness;
            self.tab_indicator.pos.damping = t.damping;
            self.page_transition.progress.stiffness = t.stiffness;
            self.page_transition.progress.damping = (t.damping * 1.15).max(14.);
            self.popup.panel.set_click_feedback(t.ripple_strength, self.ripples.style());
            if luma_ui::effective_motion_level() == 0 || t.ripple_strength <= 0. {
                self.clear_feedback();
            }
        }

        fn any_animating(&self) -> bool {
            self.reveal_dirty
                || self.picker.as_ref().is_some_and(|p|p.active())
                || self.bluetooth.dialog.is_animating()
                || self.popup.panel.is_animating()
                || self.search_menu.is_animating()
                || self.tab_indicator.is_animating()
                || !self.search.focus_spring.is_settled()
                || !self.defaults.field.focus_spring.is_settled()
                || self.page_transition.is_animating()
                || self.scroll.is_animating()
                || self.scroll_overscroll.is_animating()
                || self.panel_scroll.is_animating()
                || self.hover_deck.is_animating()
                || self.ripples.is_animating()
                || self.pending_visible()
                || self.seg_indicators.values().any(|s| s.is_animating())
        }

        fn ensure_anim_timer(&mut self) {
            if !self.timer_running && self.any_animating() {
                self.pacer.reset();
                let ms = FramePacer::timer_interval_ms();
                unsafe {
                    let _ = SetTimer(Some(self.hwnd), ID_ANIM_TIMER, ms, None);
                }
                self.timer_running = true;
            }
        }

        fn stop_anim_timer(&mut self) {
            if self.timer_running {
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), ID_ANIM_TIMER);
                }
                self.timer_running = false;
                self.pacer.sleep();
            }
        }

        fn tick_animations(&mut self) {
            let dt = self.pacer.next_dt();
            self.reveal_dirty = false;
            let mut active = false;
            active |= self.search.focus_spring.step(dt);
            active |= self.defaults.field.focus_spring.step(dt);
            active |= self.search_menu.tick(dt);
            if let Some(p) = self.picker.as_mut() {
                active |= p.tick(dt);
                if p.done() { self.picker = None; }
            }
            active |= self.bluetooth.dialog.step(dt);
            active |= self.popup.panel.step(dt);
            active |= self.tab_indicator.tick(dt);
            active |= self.page_transition.tick(dt);
            active |= self.panel_scroll.tick(dt);
            active |= self.scroll.tick(dt);
            active |= self.scroll_overscroll.step(dt);
            active |= self.hover_deck.tick(dt);
            active |= self.ripples.tick(dt);
            for ind in self.seg_indicators.values_mut() {
                ind.pos.stiffness = self.ui_tokens.stiffness;
                ind.pos.damping = self.ui_tokens.damping;
                active |= ind.tick(dt);
            }
            self.render();
            if !active && !self.any_animating() {
                self.stop_anim_timer();
            }
        }

        fn clear_feedback(&mut self) {
            self.ripples.clear();
            self.popup.panel.clear_feedback();
        }

        fn reload_from_disk(&mut self) {
            self.shell_cfg = load_shell_config();
            set_global_motion_level(motion_level_to_u8(self.shell_cfg.motion_level));
            self.files_prefs = load_files_prefs();
            luma_ui::theme::reload_colors();
            self.ui_tokens = UiTokens::load();
            self.apply_motion_tokens();
            self.system_light = native::system_light();
            self.apply_dwm_theme();
            self.rebuild();
            self.render();
        }

        pub(super) fn title_bar_rect(&self) -> RectF {
            RectF::new(0.0, 0.0, self.width_dip, TITLE_BAR_H)
        }
        fn hit_test(&self, x: f32, y: f32) -> Option<usize> {
            if y < TITLE_BAR_H {
                return None;
            }
            self.panel_hit(x, y - TITLE_BAR_H)
        }
        fn trigger_ripple_at(&mut self, x: f32, y: f32, hit: Option<usize>) {
            let emitted = self.ripples.press(
                (x, y),
                hit.and_then(|i| self.hits.get(i)),
                self.ui_tokens.radius,
                self.ui_tokens.ripple_strength,
            );
            static TRACE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            if *TRACE.get_or_init(|| std::env::var("LUMA_SETTINGS_TRACE").as_deref() == Ok("1")) {
                eprintln!("settings ink hit={} enabled={emitted}", hit.is_some());
            }
        }
    }
    fn px_to_dip(px: i16, dpi: f32) -> f32 {
        px as f32 * 96.0 / dpi.max(96.0)
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        use luma_ui::touch::{self, Mode};
        static PAGE_QUERY: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
        if msg >= 0xc000 && msg == *PAGE_QUERY.get_or_init(|| unsafe {
            RegisterWindowMessageW(&windows::core::HSTRING::from(shell_protocol::settings_page::PAGE_QUERY))
        }) {
            let active = wparam.0 <= shell_protocol::settings_page::LAST_ROUTE && APP.with(|cell| {
                let Ok(state) = cell.try_borrow() else { return false; };
                state.as_ref().is_some_and(|app| app.page == Page::entry(wparam.0)
                    && app.search.text.is_empty() && app.picker.is_none()
                    && !app.popup.panel.visible() && !app.search_menu.is_visible())
            });
            return LRESULT(active as isize);
        }
        let mode = touch::target_point(hwnd, msg, wparam).and_then(|((x, y), scale)| {
            APP.with(|cell| {
                let guard = cell.try_borrow().ok()?;
                let app = guard.as_ref()?;
                if app.picker.is_some() { return Some(Mode::Drag); }
                if app.popup.panel.visible() || app.search_menu.is_visible() { return Some(Mode::Tap); }
                let (x, y) = (x as f32 / scale, y as f32 / scale);
                if y < TITLE_BAR_H { return Some(Mode::Tap); }
                let Some(hit) = app.hit_test(x, y).and_then(|i| app.hits.get(i)) else {
                    return Some(Mode::Target(0));
                };
                Some(match &hit.action {
                    Action::Slider(_) | Action::Scroll => Mode::Drag,
                    Action::Search => Mode::ContextTarget(hit.id as u64),
                    action => Mode::Target(touch::target_key((hit.id, format!("{action:?}")))),
                })
            })
        }).unwrap_or(Mode::Scroll);
        if let Some(result) = touch::handle(hwnd, msg, wparam, lparam, mode) {
            static TRACE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            if matches!(msg, 0x0246 | 0x0247 | 0x024c)
                && *TRACE.get_or_init(|| std::env::var("LUMA_SETTINGS_TRACE").as_deref() == Ok("1"))
            {
                eprintln!("settings touch msg={msg:x}");
            }
            return result;
        }
        if msg == windows::Win32::UI::WindowsAndMessaging::WM_SETTINGCHANGE {
            luma_ui::set_os_reduce_motion(!(cfg!(test) && std::env::var("LUMA_SETTINGS_DEMO").as_deref()==Ok("guest-fixture")) && luma_ui::motion::query_os_reduce_motion());
        }
        if bluetooth::intercept(hwnd,msg,wparam,lparam) || accent::intercept(hwnd,msg,wparam,lparam) || app_popup::intercept(hwnd, msg, wparam, lparam) {
            return LRESULT(0);
        }
        match msg {
            WM_NCCALCSIZE => {
                if wparam.0 != 0 {
                    unsafe {
                        if IsZoomed(hwnd).as_bool() {
                            let params = &mut *(lparam.0 as *mut NCCALCSIZE_PARAMS);
                            let pad = GetSystemMetrics(SM_CXSIZEFRAME)
                                + GetSystemMetrics(SM_CXPADDEDBORDER);
                            params.rgrc[0].left += pad;
                            params.rgrc[0].top += pad;
                            params.rgrc[0].right -= pad;
                            params.rgrc[0].bottom -= pad;
                        }
                    }
                    return LRESULT(0);
                }
            }
            WM_NCHITTEST => {
                let sx = (lparam.0 & 0xFFFF) as i16 as i32;
                let sy = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                let mut wr = RECT::default();
                unsafe {
                    let _ = GetWindowRect(hwnd, &mut wr);
                }
                let maximized = unsafe { IsZoomed(hwnd).as_bool() };
                if !maximized {
                    let b = 6;
                    let on_l = sx < wr.left + b;
                    let on_r = sx >= wr.right - b;
                    let on_t = sy < wr.top + b;
                    let on_b = sy >= wr.bottom - b;
                    if on_t && on_l {
                        return LRESULT(HTTOPLEFT as isize);
                    }
                    if on_t && on_r {
                        return LRESULT(HTTOPRIGHT as isize);
                    }
                    if on_b && on_l {
                        return LRESULT(HTBOTTOMLEFT as isize);
                    }
                    if on_b && on_r {
                        return LRESULT(HTBOTTOMRIGHT as isize);
                    }
                    if on_l {
                        return LRESULT(HTLEFT as isize);
                    }
                    if on_r {
                        return LRESULT(HTRIGHT as isize);
                    }
                    if on_t {
                        return LRESULT(HTTOP as isize);
                    }
                    if on_b {
                        return LRESULT(HTBOTTOM as isize);
                    }
                }
                let mut pt = POINT { x: sx, y: sy };
                unsafe {
                    let _ = ScreenToClient(hwnd, &mut pt);
                }
                let is_caption = APP.with(|cell| {
                    if let Ok(guard) = cell.try_borrow()
                        && let Some(app) = guard.as_ref()
                    {
                        let x_dip = pt.x as f32 * 96.0 / app.dpi.max(96.0);
                        let y_dip = pt.y as f32 * 96.0 / app.dpi.max(96.0);
                        if (0.0..TITLE_BAR_H).contains(&y_dip) {
                            return app
                                .title_bar
                                .hit_test(app.title_bar_rect(), x_dip, y_dip)
                                .is_none();
                        }
                    }
                    false
                });
                if is_caption {
                    return LRESULT(HTCAPTION as isize);
                }
                return LRESULT(HTCLIENT as isize);
            }
            app_icons::READY => {
                APP.with(|cell| {
                    if let Ok(mut state) = cell.try_borrow_mut()
                        && let Some(app) = state.as_mut()
                    {
                        app.render();
                    }
                });
                return LRESULT(0);
            }
            WM_GETMINMAXINFO => {
                if lparam.0 != 0 {
                    let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as f32 / 96.;
                    let info = unsafe { &mut *(lparam.0 as *mut MINMAXINFO) };
                    info.ptMinTrackSize.x = (460. * dpi) as i32;
                    info.ptMinTrackSize.y = (400. * dpi) as i32;
                }
                return LRESULT(0);
            }
            windows::Win32::UI::WindowsAndMessaging::WM_SYSKEYDOWN
                if wparam.0 == 0x25 && (lparam.0 & (1 << 29)) != 0 =>
            {
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut()
                        && let Some(app) = guard.as_mut()
                    {
                        app.execute_action(Action::Back);
                    }
                });
                return LRESULT(0);
            }
            WM_SYSKEYDOWN | WM_XBUTTONUP
                if (msg == WM_SYSKEYDOWN
                    && lparam.0 & (1 << 29) != 0
                    && matches!(wparam.0, 0x25 | 0x27))
                    || (msg == WM_XBUTTONUP && matches!(wparam.0 >> 16, 1 | 2)) =>
            {
                let forward = if msg == WM_SYSKEYDOWN {
                    wparam.0 == 0x27
                } else {
                    wparam.0 >> 16 == 2
                };
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut()
                        && let Some(app) = guard.as_mut()
                        && app.dragging.is_none()
                        && app.scrollbar.is_none()
                        && app.pressed_id.is_none()
                    {
                        if app.confirm.take().is_some() {
                            app.render();
                        } else if forward {
                            app.forward();
                        } else {
                            app.back();
                        }
                    }
                });
                return LRESULT((msg == WM_XBUTTONUP) as isize);
            }
            WM_KEYDOWN | WM_CHAR => {
                let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
                let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
                let handled = APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut()
                        && let Some(app) = guard.as_mut()
                    {
                        if msg == WM_KEYDOWN && matches!(wparam.0, 9 | 37..=40) {
                                app.keyboard_focus = true;
                            }
                            return app.key(
                            msg,
                            wparam.0 as u16,
                            ctrl,
                            shift,
                            lparam.0 & (1 << 30) != 0,
                        );
                    }
                    false
                });
                if handled {
                    return LRESULT(0);
                }
            }
            WM_TIMER if wparam.0 == system_launch::TIMER => {
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut()
                        && let Some(app) = guard.as_mut() {
                        app.poll_system_launch();
                    }
                });
                return LRESULT(0);
            }
            WM_TIMER if wparam.0 == defaults::TIMER => {
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut()
                        && let Some(app) = guard.as_mut() {
                        app.poll_defaults();
                    }
                });
                return LRESULT(0);
            }
            WM_TIMER if wparam.0 == takeover::TIMER => {
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut()
                        && let Some(app) = guard.as_mut()
                    {
                        app.poll_takeover();
                    }
                });
                return LRESULT(0);
            }
            WM_TIMER if wparam.0 == font_jobs::TIMER => {
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut()
                        && let Some(app) = guard.as_mut()
                    {
                        app.poll_fonts();
                    }
                });
                return LRESULT(0);
            }
            WM_TIMER if wparam.0 == printers::TIMER => {
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut()
                        && let Some(app) = guard.as_mut()
                    {
                        app.poll_printers();
                    }
                });
                return LRESULT(0);
            }
            WM_TIMER if wparam.0 == wireless::TIMER => {
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut()
                        && let Some(app) = guard.as_mut()
                    {
                        app.poll_wireless();
                    }
                });
                return LRESULT(0);
            }
            WM_TIMER if wparam.0 == ID_UPDATE_TIMER => {
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut()
                        && let Some(app) = guard.as_mut() { app.update_progress(); }
                });
                return LRESULT(0);
            }
            WM_TIMER if wparam.0 == ID_LIVE_TIMER => {
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut()
                        && let Some(app) = guard.as_mut()
                    {
                        app.live_refresh();
                    }
                });
                return LRESULT(0);
            }
            windows::Win32::UI::WindowsAndMessaging::WM_ACTIVATE => {
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut()
                        && let Some(app) = guard.as_mut()
                    {
                        if wparam.0 & 0xffff == 0 {
                            let mut closed = false;
                            if app.popup.panel.visible() {
                                app.popup.panel.close();
                                closed = true;
                            }
                            if app.search_menu.open {
                                app.search_menu.close();
                                closed = true;
                            }
                            if closed {
                                app.ensure_anim_timer();
                                app.render();
                            }
                            let _ = unsafe { KillTimer(Some(hwnd), ID_LIVE_TIMER) };
                        } else {
                            app.schedule_live();
                            app.refresh_after_system_page();
                            if app.page.is_takeover() { app.refresh_takeover(); }
                            if app.page == Page::Defaults { app.refresh_defaults(); }
                        }
                    }
                });
            }
            WM_TIMER if wparam.0 == ID_STATUS_TIMER => {
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut()
                        && let Some(app) = guard.as_mut()
                    {
                        unsafe {
                            let _ = KillTimer(Some(hwnd), ID_STATUS_TIMER);
                        }
                        app.status_toast.clear();
                        app.failed = false;
                        if !app.toggle_errors.is_empty() {
                            app.toggle_errors.clear();
                            app.rebuild();
                        }
                        app.render();
                    }
                });
                return LRESULT(0);
            }
            WM_TIMER if wparam.0 == ID_CARET_TIMER => {
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut()
                        && let Some(app) = guard.as_mut()
                        && (app.search.focused || app.defaults.field.focused)
                    {
                        let edit = if app.search.focused { &mut app.search } else { &mut app.defaults.field };
                        edit.blink_phase = (edit.blink_phase + 0.5) % 1.;
                        app.render();
                    }
                });
                return LRESULT(0);
            }
            windows::Win32::UI::WindowsAndMessaging::WM_SETTINGCHANGE => {
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut()
                        && let Some(app) = guard.as_mut()
                    {
                        if luma_ui::effective_motion_level() == 0 {
                            app.clear_feedback();
                        }
                        app.system_light = native::system_light();
                        app.apply_dwm_theme();
                        app.render();
                    }
                });
            }
            SYSTEM_DATA_READY | WM_TIMER
                if msg == SYSTEM_DATA_READY || wparam.0 == ID_DATA_TIMER =>
            {
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut()
                        && let Some(app) = guard.as_mut()
                    {
                        app.receive_system_data();
                    }
                });
                return LRESULT(0);
            }
            WM_ERASEBKGND => return LRESULT(1),
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let _ = unsafe { BeginPaint(hwnd, &mut ps) };
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut()
                        && let Some(app) = guard.as_mut()
                    {
                        app.render();
                    }
                });
                let _ = unsafe { EndPaint(hwnd, &ps) };
                return LRESULT(0);
            }
            WM_SIZE => {
                let w_px = (lparam.0 & 0xFFFF) as u32;
                let h_px = ((lparam.0 >> 16) & 0xFFFF) as u32;
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut()
                        && let Some(app) = guard.as_mut()
                        && w_px > 0
                        && h_px > 0
                    {
                        app.clear_feedback();
                        app.width_dip = w_px as f32 * 96.0 / app.dpi.max(96.0);
                        app.height_dip = h_px as f32 * 96.0 / app.dpi.max(96.0);
                        if let Some(c) = &app.canvas {
                            c.resize(w_px, h_px, app.dpi);
                        }
                        app.render();
                    }
                });
                return LRESULT(0);
            }
            WM_DPICHANGED => {
                luma_ui::set_window_icons(hwnd);
                let new_dpi = (wparam.0 & 0xFFFF) as f32;
                if lparam.0 != 0 {
                    let r = unsafe { *(lparam.0 as *const RECT) };
                    let _ = unsafe {
                        SetWindowPos(
                            hwnd,
                            None,
                            r.left,
                            r.top,
                            r.right - r.left,
                            r.bottom - r.top,
                            SWP_NOACTIVATE | SWP_NOZORDER,
                        )
                    };
                }
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut()
                        && let Some(app) = guard.as_mut()
                    {
                        app.clear_feedback();
                        app.dpi = new_dpi.max(96.0);
                        let mut rc = RECT::default();
                        let _ = unsafe { GetClientRect(hwnd, &mut rc) };
                        let w_px = (rc.right - rc.left).max(1) as u32;
                        let h_px = (rc.bottom - rc.top).max(1) as u32;
                        app.width_dip = w_px as f32 * 96.0 / app.dpi;
                        app.height_dip = h_px as f32 * 96.0 / app.dpi;
                        if let Some(c) = &app.canvas {
                            c.resize(w_px, h_px, app.dpi);
                        }
                        app.render();
                    }
                });
                return LRESULT(0);
            }
            WM_TIMER if wparam.0 == ID_ANIM_TIMER => {
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut()
                        && let Some(app) = guard.as_mut()
                    {
                        app.tick_animations();
                    }
                });
                return LRESULT(0);
            }
            WM_MOUSEMOVE => {
                let x_px = (lparam.0 & 0xFFFF) as i16;
                let y_px = ((lparam.0 >> 16) & 0xFFFF) as i16;
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut()
                        && let Some(app) = guard.as_mut()
                    {
                        if app.keyboard_focus {
                            app.keyboard_focus = false;
                            app.render();
                        }
                        if !app.tracking_mouse {
                            let mut tme = TRACKMOUSEEVENT {
                                cbSize: core::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                                dwFlags: TME_LEAVE,
                                hwndTrack: hwnd,
                                dwHoverTime: 0,
                            };
                            let _ = unsafe { TrackMouseEvent(&mut tme) };
                            app.tracking_mouse = true;
                        }
                        let x = px_to_dip(x_px, app.dpi);
                        let y = px_to_dip(y_px, app.dpi);
                        let moved = app.cursor_pos != Some((x, y));
                        let title = y < TITLE_BAR_H || app.cursor_pos.is_some_and(|(_, py)| py < TITLE_BAR_H);
                        app.cursor_pos = Some((x, y));
                        if app.search_menu.open || app.search_menu.is_visible() {
                            if app.search_menu.update_hover(x, y) {
                                app.ensure_anim_timer();
                                app.render();
                            }
                            return;
                        }
                        app.drag_to(x, y - TITLE_BAR_H);
                        let hit_id = app.hit_test(x, y).map(|i| app.hits[i].id);
                        let changed = app.hover_deck.set_hovered(hit_id);
                        if changed || title || app.dragging.is_some() || app.scrollbar.is_some() {
                            app.render();
                        } else if moved && luma_ui::current_motion_budget().allows_hover_repaint {
                            app.reveal_dirty = true;
                        }
                        app.ensure_anim_timer();
                    }
                });
                return LRESULT(0);
            }
            WM_MOUSELEAVE => {
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut()
                        && let Some(app) = guard.as_mut()
                    {
                        app.tracking_mouse = false;
                        app.cursor_pos = None;
                        app.reveal_dirty = false;
                        app.panel_scroll.leave();
                        app.pressed_id = None;
                        app.pressed_title_btn = None;
                        app.hover_deck.set_hovered(None);
                        app.hover_deck.set_pressed(None);
                        app.ensure_anim_timer();
                        app.render();
                    }
                });
                return LRESULT(0);
            }
            WM_LBUTTONDOWN => {
                let x_px = (lparam.0 & 0xFFFF) as i16;
                let y_px = ((lparam.0 >> 16) & 0xFFFF) as i16;
                let mut need_capture = false;
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut()
                        && let Some(app) = guard.as_mut()
                    {
                        let x = px_to_dip(x_px, app.dpi);
                        let y = px_to_dip(y_px, app.dpi);
                        app.keyboard_focus = false;
                        let reopening=!app.search_menu.open && app.hit_test(x,y).is_some_and(|i|{
                            let hit=&app.hits[i];
                            matches!(hit.action,Action::Choose(..)) && app.search_menu.dropdown_progress(hit.id)>0.
                        });
                        if !reopening && (app.search_menu.open || app.search_menu.is_visible()) {
                            match app.search_menu.handle_click(x, y) {
                                MenuClickResult::Action(id) => {
                                    app.handle_search_menu_action(&id);
                                    app.ensure_anim_timer();
                                    app.render();
                                    return;
                                }
                                MenuClickResult::KeepOpen | MenuClickResult::Outside => {
                                    app.ensure_anim_timer();
                                    app.render();
                                    return;
                                }
                            }
                        }
                        if y < TITLE_BAR_H {
                            if let Some(btn) = app.title_bar.hit_test(app.title_bar_rect(), x, y) {
                                app.pressed_title_btn = Some(btn);
                                need_capture = true;
                            }
                            app.ensure_anim_timer();
                            app.render();
                            return;
                        }
                        app.cursor_pos = Some((x, y));
                        let py = y - TITLE_BAR_H;
                        let hit_idx = app.hit_test(x, y);
                        let hit_id = hit_idx.map(|i| app.hits[i].id);
                        app.pressed_id = hit_id;
                        if let Some(i) = hit_idx {
                            let hit = &app.hits[i];
                            match &hit.action {
                                Action::Slider(id) => {
                                    app.dragging = Some((id.clone(), hit.rect, 0))
                                }
                                Action::Scroll => app.scrollbar = Some((hit.rect, py - hit.rect.y)),
                                _ => {}
                            }
                            app.drag_to(x, py);
                        }
                        app.hover_deck.set_hovered(hit_id);
                        app.hover_deck.set_pressed(hit_id);
                        app.trigger_ripple_at(x, py, hit_idx);
                        need_capture = true;
                        app.ensure_anim_timer();
                        app.render();
                    }
                });
                if need_capture {
                    unsafe {
                        let _ = SetCapture(hwnd);
                    }
                }
                return LRESULT(0);
            }
            WM_LBUTTONUP => {
                let x_px = (lparam.0 & 0xFFFF) as i16;
                let y_px = ((lparam.0 >> 16) & 0xFFFF) as i16;
                let mut title_cmd: Option<TitleBarButton> = None;
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut()
                        && let Some(app) = guard.as_mut()
                    {
                        let x = px_to_dip(x_px, app.dpi);
                        let y = px_to_dip(y_px, app.dpi);
                        if let Some(pressed_btn) = app.pressed_title_btn.take() {
                            if app.title_bar.hit_test(app.title_bar_rect(), x, y)
                                == Some(pressed_btn)
                            {
                                title_cmd = Some(pressed_btn);
                            }
                            app.ripples.release_all();
                            app.ensure_anim_timer();
                            app.render();
                            return;
                        }
                        app.drag_to(x, y - TITLE_BAR_H);
                        let action = if let Some((id, _, value)) = app.dragging.take() {
                            if app.audio_stream.take().is_some() {
                                None
                            } else {
                                app.slider_action(&id, value)
                            }
                        } else if app.scrollbar.take().is_some() {
                            None
                        } else {
                            app.hit_test(x, y).and_then(|i| {
                                if Some(app.hits[i].id) == app.pressed_id {
                                    Some(app.hits[i].action.clone())
                                } else {
                                    None
                                }
                            })
                        };
                        app.pressed_id = None;
                        app.pressed_title_btn = None;
                        app.hover_deck.set_pressed(None);
                        app.ripples.release_all();
                        if let Some(act) = action {
                            app.execute_action(act);
                        } else {
                            app.ensure_anim_timer();
                            app.render();
                        }
                    }
                });
                unsafe {
                    let _ = ReleaseCapture();
                }
                if let Some(btn) = title_cmd {
                    unsafe {
                        match btn {
                            TitleBarButton::Minimize => {
                                let _ = ShowWindow(hwnd, SW_MINIMIZE);
                            }
                            TitleBarButton::MaximizeRestore => {
                                let cmd = if IsZoomed(hwnd).as_bool() {
                                    SW_RESTORE
                                } else {
                                    SW_MAXIMIZE
                                };
                                let _ = ShowWindow(hwnd, cmd);
                            }
                            TitleBarButton::Close => {
                                let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                            }
                        }
                    }
                }
                return LRESULT(0);
            }
            WM_RBUTTONUP => {
                let x_px = (lparam.0 & 0xFFFF) as i16;
                let y_px = ((lparam.0 >> 16) & 0xFFFF) as i16;
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut()
                        && let Some(app) = guard.as_mut()
                    {
                        let x = px_to_dip(x_px, app.dpi);
                        let y = px_to_dip(y_px, app.dpi);
                        let on_search = app
                            .hit_test(x, y)
                            .is_some_and(|i| matches!(app.hits[i].action, Action::Search));
                        if on_search {
                            app.focus_search(true);
                            let has_clip = sys_backend::paste().is_some_and(|s| !s.is_empty());
                            let items = app.search.context_menu_items("settings_search", has_clip);
                            app.search_menu.show(
                                x,
                                y,
                                RectF::new(0., 0., app.width_dip, app.height_dip),
                                "",
                                items,
                            );
                            app.ensure_anim_timer();
                            app.render();
                        } else if app.search_menu.open {
                            app.search_menu.close();
                            app.ensure_anim_timer();
                            app.render();
                        }
                    }
                });
                return LRESULT(0);
            }
            WM_CANCELMODE | WM_CAPTURECHANGED | WM_KILLFOCUS => {
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut()
                        && let Some(app) = guard.as_mut()
                    {
                        app.dragging = None;
                        app.audio_stream = None;
                        app.scrollbar = None;
                        app.panel_scroll.release();
                        app.popup.panel.cancel_press();
                        if msg == WM_KILLFOCUS {
                            app.clear_wireless_input();
                            app.popup.panel.close();
                            app.search_menu.close();
                            app.focus_search(false);
                            app.confirm = None;
                        }
                        app.pressed_id = None;
                        app.pressed_title_btn = None;
                        app.hover_deck.set_pressed(None);
                        app.ripples.release_all();
                        app.ensure_anim_timer();
                        app.render();
                    }
                });
                if msg == WM_CANCELMODE {
                    return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
                }
                return LRESULT(0);
            }
            WM_MOUSEWHEEL => {
                let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as f32;
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut()
                        && let Some(app) = guard.as_mut()
                    {
                        if app.search_menu.open {
                            if let Some((x,y))=app.cursor_pos && app.search_menu.handle_wheel(x,y,-delta*0.65){
                                app.ensure_anim_timer();
                                app.render();
                            }
                            return;
                        }
                        if app.dragging.is_none() && app.scrollbar.is_none() {
                            if let Some(dy) = touch::scroll_dip(hwnd) {
                                let next = app.scroll.offset() - dy;
                                if next <= 0. || next >= app.scroll.max_scroll { touch::stop_scroll(hwnd); }
                                app.scroll.jump_to(next);
                                app.selected = None;
                                app.ensure_anim_timer();
                                app.render();
                                return;
                            }
                            let step = -delta * 0.65;
                            let raw = app.scroll.target() + step;
                            let max_s = app.scroll.max_scroll.max(0.0);
                            let over = if raw < 0.0 {
                                -raw
                            } else if raw > max_s {
                                max_s - raw
                            } else {
                                0.0
                            };
                            app.scroll.scroll_by(step);
                            if over.abs() > 0.5 {
                                app.scroll_overscroll.push_impulse(over);
                            }
                            app.selected = None;
                        }
                        app.ensure_anim_timer();
                        app.render();
                    }
                });
                return LRESULT(0);
            }
            WM_CLOSE if APP.with(|cell| {
                cell.try_borrow().ok().is_some_and(|app| {
                    app.as_ref().is_some_and(|state| state.takeover.writing())
                })
            }) => {
                APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut() && let Some(app) = guard.as_mut() {
                        app.report(Err("接管操作尚未完成，请在回读后关闭设置".into()));
                        app.render();
                    }
                });
                return LRESULT(0);
            }
            WM_DESTROY => {
                APP.with(|cell| {
                    if let Some(mut app) = cell.borrow_mut().take() {
                        app.stop_anim_timer();
                    }
                });
                unsafe { PostQuitMessage(0) };
                return LRESULT(0);
            }
            _ => {
                let handled = APP.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut()
                        && let Some(app) = guard.as_mut()
                    {
                        if msg != 0 && msg == app.switch_tab_msg {
                            app.switch_tab(wparam.0);
                            return true;
                        }
                        if menu_layout::reload_requested(msg) {
                            app.request_files_reload();
                            return true;
                        }
                        if luma_ui::theme::colors_changed(msg) {
                            app.render();
                            return true;
                        }
                        if msg != 0 && msg == app.reload_shell_msg {
                            if !app.jobs.iter().any(|j| !j.timed_out &&
                                matches!(j.action, Some(Action::Set(Area::Shell, ..)))) {
                                app.reload_from_disk();
                            }
                            return true;
                        }
                    }
                    false
                });
                if handled {
                    return LRESULT(0);
                }
            }
        }
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    // 完全接管时系统工作区可能仍沿用退出前的任务栏位置。
    fn avoid_status_bar(work: &mut RECT, screen: RECT, bar: RECT) {
        let height = bar.bottom - bar.top;
        if height <= 0 || height > (screen.bottom - screen.top) / 4
            || bar.right.min(screen.right) - bar.left.max(screen.left) < (screen.right - screen.left) / 2 {
            return;
        }
        if (bar.top - screen.top).abs() <= height && bar.bottom < work.bottom {
            work.top = work.top.max(bar.bottom);
        } else if (bar.bottom - screen.bottom).abs() <= height && bar.top > work.top {
            work.bottom = work.bottom.min(bar.top);
        }
    }

    #[test]
    fn settings_respects_visible_bar_once() {
        let screen=RECT{left:-996,top:0,right:0,bottom:705};
        let mut work=RECT{bottom:665,..screen};
        for _ in 0..2 {
            avoid_status_bar(&mut work,screen,RECT{bottom:30,..screen});
            avoid_status_bar(&mut work,screen,RECT{left:0,right:996,bottom:70,..screen});
        }
        assert_eq!((work.top,work.bottom),(30,665));
        avoid_status_bar(&mut work,screen,RECT{top:675,..screen});
        assert_eq!(work.bottom,665);
        let mut full=screen;
        avoid_status_bar(&mut full,screen,RECT{top:670,..screen});
        assert_eq!(full.bottom,670);
    }

    fn initial_bounds() -> (i32,i32,i32,i32) {
        use windows::Win32::{Graphics::Gdi::*,UI::{HiDpi::*,WindowsAndMessaging::*}};
        unsafe {
            let mut point=Default::default();
            let _=GetCursorPos(&mut point);
            let monitor=MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST);
            let mut info=MONITORINFO {cbSize: std::mem::size_of::<MONITORINFO>() as u32,..Default::default()};
            let work=if GetMonitorInfoW(monitor,&mut info).as_bool(){
                let mut area=info.rcWork;
                let mut after=None;
                for _ in 0..64 {
                    let Ok(bar)=FindWindowExW(None,after,w!("MyShellZeroBarWindow"),None) else{break};
                    if bar.0.is_null(){break}
                    after=Some(bar);
                    let mut rect=RECT::default();
                    if IsWindowVisible(bar).as_bool() && GetWindowRect(bar,&mut rect).is_ok(){
                        avoid_status_bar(&mut area,info.rcMonitor,rect);
                    }
                }
                if std::env::var("LUMA_SETTINGS_TRACE").as_deref()==Ok("1"){
                    eprintln!("settings bounds top={} bottom={}",area.top,area.bottom);
                }
                area
            }
                else{RECT{left:0,top:0,right:GetSystemMetrics(SM_CXSCREEN),bottom:GetSystemMetrics(SM_CYSCREEN)}};
            let mut dpi=GetDpiForSystem();
            let mut y=dpi;
            let _=GetDpiForMonitor(monitor,MDT_EFFECTIVE_DPI,&mut dpi,&mut y);
            let w=work.right-work.left;
            let h=work.bottom-work.top;
            let width=(1040*dpi as i32/96).min(w-32).max(1);
            let height=(760*dpi as i32/96).min(h-24).max(1);
            (work.left+(w-width)/2,work.top+(h-height)/2,width,height)
        }
    }
    pub fn run() {
        luma_ui::set_os_reduce_motion(!(cfg!(test) && std::env::var("LUMA_SETTINGS_DEMO").as_deref()==Ok("guest-fixture")) && luma_ui::motion::query_os_reduce_motion());
        let initial_tab = parse_initial_tab_arg(std::env::args().skip(1));
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }

        let switch_tab_msg = unsafe { RegisterWindowMessageW(w!("LumaShell.SettingsSwitchTab")) };
        let reload_shell_msg = unsafe { RegisterWindowMessageW(w!("LumaShell.ReloadShellConfig")) };

        // Single-instance reuse: if already open, bring to front and glide smoothly to requested tab
        let class_name = w!("LumaSettingsWindowClassV2");
        if let Ok(existing) = unsafe { FindWindowW(class_name, PCWSTR::null()) }
            && !existing.is_invalid()
        {
            unsafe {
                if windows::Win32::UI::WindowsAndMessaging::IsIconic(existing).as_bool(){
                    let _ = ShowWindow(existing, SW_RESTORE);
                }
                let _ = SetForegroundWindow(existing);
                if switch_tab_msg != 0 {
                    let _ = PostMessageW(
                        Some(existing),
                        switch_tab_msg,
                        WPARAM(initial_tab),
                        LPARAM(0),
                    );
                }
                CoUninitialize();
            }
            return;
        }

        unsafe {
            let hinst = GetModuleHandleW(None).unwrap_or_default();
            let wc = WNDCLASSW {
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(wnd_proc),
                hIcon: luma_ui::application_icon().unwrap_or_default(),
                hInstance: hinst.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: class_name,
                ..Default::default()
            };
            RegisterClassW(&wc);

            let (x,y,w,h) = initial_bounds();
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class_name,
                w!("Luma 设置"),
                WS_OVERLAPPEDWINDOW,
                x, y, w, h,
                None,
                None,
                Some(hinst.into()),
                None,
            );
            let Ok(hwnd) = hwnd else {
                CoUninitialize();
                return;
            };

            luma_ui::set_window_icons(hwnd);
            let corner_pref = DWMWCP_ROUND;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&raw const corner_pref).cast(),
                core::mem::size_of::<u32>() as u32,
            );
            let _ = SetWindowPos(
                hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER,
            );

            let state = AppState::new(hwnd, initial_tab, switch_tab_msg, reload_shell_msg);
            APP.with(|cell| {
                *cell.borrow_mut() = Some(state);
            });

            let _ = ShowWindow(hwnd, SW_SHOW);
            APP.with(|cell| {
                if let Some(app) = cell.borrow_mut().as_mut() {
                    app.refresh_system_data();
                    if app.page.is_takeover() { app.refresh_takeover(); }
                    app.schedule_live();
                }
            });
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            CoUninitialize();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tab_cli_arguments() {
        assert_eq!(parse_initial_tab_arg(["--takeover"]), shell_protocol::settings_page::TAKEOVER);
        assert_eq!(parse_initial_tab_arg(["--tab=27"]), shell_protocol::settings_page::TAKEOVER);
        assert_eq!(parse_initial_tab_arg(["--tab", "3"]), 3);
        assert_eq!(parse_initial_tab_arg(["--tab=34"]), shell_protocol::settings_page::SAVED_WIFI);
        assert_eq!(parse_initial_tab_arg(["--tab=35"]), shell_protocol::settings_page::PRINTERS);
        assert_eq!(parse_initial_tab_arg(["--tab=36"]), shell_protocol::settings_page::ABOUT);
        assert_eq!(parse_initial_tab_arg(["--apps"]), shell_protocol::settings_page::APPS);
        assert_eq!(parse_initial_tab_arg(["--desktop-mode"]), shell_protocol::settings_page::DESKTOP_MODE);
        assert_eq!(parse_initial_tab_arg(["--tab=39"]), shell_protocol::settings_page::UPDATE_STATUS);
        assert_eq!(parse_initial_tab_arg(["--tab=40"]), shell_protocol::settings_page::UPDATE_HISTORY);
        assert_eq!(parse_initial_tab_arg(["--tab=38"]), shell_protocol::settings_page::DESKTOP_MODE);
        assert_eq!(parse_initial_tab_arg(["--tab=37"]), shell_protocol::settings_page::STATS);
        assert_eq!(parse_initial_tab_arg(["--tab=5"]), 5);
        assert_eq!(parse_initial_tab_arg(["--tab", "99"]), TAB_COUNT - 1);
        assert_eq!(parse_initial_tab_arg(["--other"]), 8);
        assert_eq!(parse_initial_tab_arg(std::iter::empty::<&str>()), 8);
    }

    #[test]
    fn settings_tabs_metadata_complete() {
        assert_eq!(SETTINGS_TABS.len(), TAB_COUNT);
        for t in &SETTINGS_TABS {
            assert!(!t.title.is_empty());
            assert!(!t.subtitle.is_empty());
        }
    }
}

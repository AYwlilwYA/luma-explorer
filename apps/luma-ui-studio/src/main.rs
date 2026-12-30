#![cfg_attr(windows, windows_subsystem = "windows")]

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// User-tunable visual, motion & proximity-reveal parameters exported from `luma-ui-studio`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct StudioTokens {
    pub dark_mode: bool,
    pub motion_level: u8,
    pub accent_idx: usize,
    pub accent_rgb: Option<u32>,
    pub surface_idx: usize,
    pub stiffness: f32,
    pub damping: f32,
    pub radius: f32,
    pub reveal_radius: f32,
    pub reveal_intensity: f32,
    pub ripple_strength: f32,
}

impl Default for StudioTokens {
    fn default() -> Self {
        Self {
            dark_mode: true,
            motion_level: 2,
            accent_idx: 0,
            accent_rgb: None,
            surface_idx: 0,
            stiffness: 340.0,
            damping: 22.0,
            radius: 10.0,
            reveal_radius: luma_ui::DEFAULT_REVEAL_RADIUS,
            reveal_intensity: luma_ui::DEFAULT_REVEAL_INTENSITY,
            ripple_strength: luma_ui::click_feedback::DEFAULT_STRENGTH,
        }
    }
}

impl StudioTokens {
    fn accent_color(&self) -> luma_ui::Rgba {
        self.accent_rgb.filter(|c|*c<=0xffffff).map(luma_ui::color_picker::color)
            .unwrap_or_else(||luma_ui::theme::ACCENT_PRESETS[self.accent_idx.min(14)].1)
    }
    pub fn clamped(mut self) -> Self {
        self.motion_level = self.motion_level.min(2);
        self.accent_idx = self.accent_idx.min(luma_ui::theme::ACCENT_PRESETS.len() - 1);
        self.stiffness = self.stiffness.clamp(120.0, 600.0);
        self.damping = self.damping.clamp(10.0, 50.0);
        self.radius = self.radius.clamp(2.0, 18.0);
        self.reveal_radius = self.reveal_radius.clamp(50.0, 240.0);
        self.reveal_intensity = self.reveal_intensity.clamp(0.0, 1.2);
        self.ripple_strength = self.ripple_strength.clamp(0.0, 0.45);
        self
    }

    pub fn tokens_path() -> PathBuf {
        let base = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let dir = base.join("LumaShell");
        let _ = std::fs::create_dir_all(&dir);
        dir.join("luma-ui-tokens.json")
    }

    pub fn load() -> Self {
        let p = Self::tokens_path();
        std::fs::read_to_string(&p)
            .ok()
            .and_then(|s| serde_json::from_str::<Self>(&s).ok())
            .map(Self::clamped)
            .unwrap_or_default()
    }

    pub fn save(&self) -> std::io::Result<PathBuf> {
        let p = Self::tokens_path();
        let txt = serde_json::to_string_pretty(self).unwrap_or_else(|_| "{}".to_string());
        std::fs::write(&p, txt)?;
        Ok(p)
    }
}

#[cfg(not(windows))]
fn main() {
    let tokens = StudioTokens::default();
    println!(
        "luma-ui-studio is a native Windows Direct2D1 Apple HIG × Fluent Reveal playground (stiffness={}, damping={}, reveal_radius={}).",
        tokens.stiffness, tokens.damping, tokens.reveal_radius
    );
}

#[cfg(windows)]
fn main() {
    win_app::run();
}

#[cfg(windows)]
mod open_with_demo;

#[cfg(windows)]
mod win_app {
    use crate::StudioTokens;
    use gpu_raw::{compute_dock_live_width_dip, compute_dock_visual_slots_dip, dock_height_dip_styled};
    use luma_ui::icons::d2d::draw_volume_icon;
    use luma_ui::{
        BannerTone, ButtonTone, LumaPopover, PopoverAction, PopoverContent, FlyoutContainer, FlyoutDirection, FramePacer, HoverDeck,
        ClickEffectStyle, LumaCanvas, ListViewHitKind, CalendarHitKind, DialogHit, LumaCalendar, LumaClockTime, LumaDialog, LumaListView, LumaMenu, LumaMenuItem, LumaPalette, LumaReorderBoard, LumaScrollBar, LumaSparkline, LumaSplitPane, ScrollMetrics, LumaTabBar, LumaNotificationCenter, LumaTitleBar, LumaToastStack, LumaToolbarItem, NotifEvent, NotifTone, LumaTooltip, LumaTreeView, MenuClickResult, TabBarHitKind, TabIconKind, TitleBarButton, ToastHitKind, ToastTone, ToolbarIcon, TreeHitKind, PageTransition, ParticleBurst, RectF,
        Rgba, RippleLayer, RipplePool, SlideIndicator, SpringScroll, SpringValue, StaggerWave,
        TextFieldState, TextStyle, set_global_motion_level,
    };
    use luma_ui::scheme_picker::ColorScheme;
    use luma_ui::settings::{SettingsEvent, TerminalOptions, TerminalSettings};
    use platform_win32::set_ime_caret_position;
    use std::cell::RefCell;
    use windows::Win32::Foundation::{HANDLE, HGLOBAL, HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::Graphics::Dwm::{
        DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute,
    };
    use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
    use windows::Win32::UI::HiDpi::{
        AdjustWindowRectExForDpi, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow,
        SetProcessDpiAwarenessContext,
    };
    use luma_ui::theme::ACCENT_PRESETS;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetCapture, GetKeyState, ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
        VK_CONTROL, VK_SHIFT,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CS_DBLCLKS, CS_HREDRAW, CS_VREDRAW, CW_USEDEFAULT, CreateWindowExW, DefWindowProcW,
        DestroyWindow, DispatchMessageW, GetClientRect, GetMessageW, IDC_ARROW, LoadCursorW, MSG,
        PM_REMOVE, PeekMessageW, PostQuitMessage, RegisterClassW, SW_SHOW, SetForegroundWindow,
        ShowWindow, TranslateMessage, WINDOW_EX_STYLE, WM_CHAR, WM_DESTROY, WM_DPICHANGED,
        MINMAXINFO, WM_GETMINMAXINFO, WM_CANCELMODE, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
        WM_MOUSEWHEEL, WM_PAINT, WM_QUIT, WM_RBUTTONUP, WM_SIZE, WNDCLASSW, WS_CAPTION,
        WS_OVERLAPPEDWINDOW, WS_POPUP, WS_SYSMENU,
    };
    use windows::core::w;

    const WM_MOUSELEAVE: u32 = 0x02A3;
    const WM_CAPTURECHANGED: u32 = 0x0215;
    const WM_KILLFOCUS: u32 = 0x0008;
    const WM_IME_STARTCOMPOSITION: u32 = 0x010D;
    const WM_IME_COMPOSITION: u32 = 0x010F;
    const CF_UNICODETEXT: u32 = 13;
    const TUNER_W: f32 = 272.0;
    const TOP_BAR_H: f32 = 56.0;



    const CATEGORY_TABS: [&str; 7] = [
        "全部控件",
        "操作与菜单",
        "选择与输入",
        "导航与布局",
        "状态与浮层",
        "Shell 专属",
        "终端设置",
    ];
    const TERMINAL_DEMO: usize = CATEGORY_TABS.len() - 1;

    const POPUP_OPTIONS: [&str; 4] = [
        "macOS Liquid Glass 风格",
        "Windows Fluent Mica 风格",
        "高对比度极简风格",
        "自定义混合动效",
    ];

    const CRUMBS: [&str; 5] = ["本机", "Projects", "LumaShell", "crates", "luma-ui"];

    #[derive(Debug, Clone)]
    struct AnimatedToken {
        id: u32,
        label: String,
        color: Rgba,
        x_spring: SpringValue,
        scale_spring: SpringValue,
        renaming: bool,
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum SliderKind {
        Stiffness,
        Damping,
        Radius,
        RevealRadius,
        RevealIntensity,
        Ripple,
        DemoSlider,
        MediaSeek,
        CcVolume,
        CcBrightness,
        PanelVolume(bool),
    }

    impl SliderKind {
        const fn index(self) -> usize {
            match self {
                Self::Stiffness => 0,
                Self::Damping => 1,
                Self::Radius => 2,
                Self::RevealRadius => 3,
                Self::RevealIntensity => 4,
                Self::Ripple => 5,
                Self::DemoSlider => 6,
                Self::MediaSeek => 11,
                Self::CcVolume => 7,
                Self::CcBrightness => 8,
                Self::PanelVolume(input) => 9 + input as usize,
            }
        }
    }

    use luma_ui::control_panel::{confirm_pill::Origin, PanelPainter, PanelRow, PanelWidget};
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    enum PanelDemo {
        #[default]
        Overview,
        Detail,
        Confirm,
    }

    impl PanelDemo {
        fn volume(input: bool, muted: bool, progress: f32, dragging: bool) -> PanelRow<Action> {
            let progress = progress.clamp(0., 1.);
            PanelRow {
                id: if input { 8140 } else { 8130 },
                title: if input { "麦克风音量" } else { "扬声器音量" }.into(),
                detail: if muted { "点击图标取消静音" } else { "仅演示，点击图标静音" }.into(),
                widget: PanelWidget::Volume {
                    progress,
                    label: format!("{:.0}%", progress * 100.),
                    dragging,
                    slider: Action::PanelSlider(input),
                    muted,
                    mute: Action::MutePanel(input),
                    input,
                },
                selected: false,
                locate: None,
            }
        }

        fn desktop(self) -> PanelRow<Action> {
            let (title, detail, widget) = match self {
                Self::Overview => (
                    "桌面接管模式", "当前会话 · 原生桌面    下次登录 · 混合桌面",
                    PanelWidget::Link(luma_ui::LumaIcon::ShowDesktop, Action::DesktopDemo(Self::Detail)),
                ),
                Self::Detail => (
                    "完全接管 · 仅体验一次", "仅演示操作流程，不更改本机设置。",
                    PanelWidget::Button("体验一次", Action::DesktopDemo(Self::Confirm)),
                ),
                Self::Confirm => (
                    "完全接管 · 仅体验一次", "确认体验一次？仅演示，不更改桌面。",
                    PanelWidget::Confirm {
                        origin: Origin::Button("体验一次"),
                        cancel: Action::DesktopDemo(Self::Detail),
                        accept: Action::CommitDesktop,
                    },
                ),
            };
            PanelRow { id: 38400 + u32::from(self != Self::Overview) * 8, title: title.into(), detail: detail.into(),
                widget, selected: false, locate: None }
        }

        fn sample(self, enabled: bool) -> PanelRow<Action> {
            let (title, detail, widget) = match self {
                Self::Overview => (
                    "系统设置",
                    "打开设置卡片示例，所有更改仅作用于演示",
                    PanelWidget::Link(luma_ui::LumaIcon::Settings, Action::ShowPanel(Self::Detail)),
                ),
                Self::Detail => (
                    "桌面图标",
                    "点击开关查看行内确认",
                    PanelWidget::Toggle(enabled, Action::ShowPanel(Self::Confirm)),
                ),
                Self::Confirm => (
                    "桌面图标",
                    "切换示例的显示状态？",
                    PanelWidget::Confirm {
                        origin: Origin::Switch(enabled),
                        cancel: Action::ShowPanel(Self::Detail),
                        accept: Action::CommitPanel,
                    },
                ),
            };
            PanelRow {
                id: 8100 + u32::from(self != Self::Overview) * 10,
                title: title.into(),
                detail: detail.into(),
                widget,
                selected: false,
                locate: None,
            }
        }
    }

    #[test]
    fn volume_sample_routes_input_and_output_independently() {
        assert_ne!(SliderKind::PanelVolume(false).index(), SliderKind::PanelVolume(true).index());
        for input in [false, true] {
            for muted in [false, true] {
                let row = PanelDemo::volume(input, muted, 0.37, true);
                let PanelWidget::Volume {
                    progress, label, dragging, slider: Action::PanelSlider(target),
                    muted: state, mute: Action::MutePanel(button), input: mic,
                } = row.widget else { panic!() };
                assert_eq!((target, button, mic), (input, input, input));
                assert_eq!((state, dragging), (muted, true));
                assert_eq!(progress, 0.37);
                assert_eq!(label, "37%");
            }
        }
    }

    #[test]
    fn desktop_demo_never_dispatches_real_takeover() {
        let PanelWidget::Link(_, Action::DesktopDemo(detail)) = PanelDemo::Overview.desktop().widget else { panic!() };
        let PanelWidget::Button(_, Action::DesktopDemo(confirm)) = detail.desktop().widget else { panic!() };
        assert_eq!(detail.desktop().id,confirm.desktop().id);
        assert!(matches!(confirm.desktop().widget, PanelWidget::Confirm {
            accept: Action::CommitDesktop, cancel: Action::DesktopDemo(PanelDemo::Detail), origin: Origin::Button("体验一次")
        }));
    }

    #[test]
    fn panel_demo_uses_guarded_shared_row() {
        let PanelWidget::Link(_, Action::ShowPanel(next)) = PanelDemo::default().sample(false).widget else { panic!() };
        let PanelWidget::Toggle(false, Action::ShowPanel(confirm)) = next.sample(false).widget else { panic!() };
        assert_eq!(next.sample(false).id,confirm.sample(false).id);
        assert!(matches!(confirm.sample(true).widget, PanelWidget::Confirm {origin:Origin::Switch(true),..}));
        assert!(matches!(confirm.sample(false).widget, PanelWidget::Confirm {
            accept: Action::CommitPanel, cancel: Action::ShowPanel(PanelDemo::Detail), origin: Origin::Switch(false)
        }));
    }

    #[derive(Debug, Clone)]
    enum Action {
        ShowPanel(PanelDemo),
        MonitorDemo(luma_ui::monitor::MonitorPopupAction),
        TraySwitchDemo(usize),
        DesktopDemo(PanelDemo),
        PanelSlider(bool),
        MutePanel(bool),
        SelectPanelCategory(usize),
        CommitPanel,
        CommitDesktop,
        SelectCategory(usize),
        SetDark(bool),
        SetMotion(u8),
        PickAccent,
        SetClickEffect(ClickEffectStyle),
        ReplayEntrance,
        ResetDefaults,
        ExportTokens,
        SelectPillStop(usize),
        BounceBall,
        DemoButtonClick(&'static str),
        FileTag(luma_ui::file_tags::TagAction<u8>),
        OpenWith(bool),
        TogglePopupMenu,
        SelectPopupOption(usize),
        SelectSegment(usize),
        ToggleDemo(usize),
        ToggleCheckbox(usize),
        SelectRadio(usize),
        StepDelta(i32),
        FocusSearch,
        ClearSearch,
        RemoveToken(u32, RectF, Rgba),
        SplitNewToken(RectF),
        SelectListRow(usize),
        ToggleDisclosure,
        ClickBreadcrumb(usize, f32, f32),
        SetProgress(f32),
        MediaDemo(bool),
        OpenSheet,
        CloseSheet,
        TogglePopover,
        AppPopover(RectF),
        OpenStandaloneProps,
        ToggleCcTile(usize),
        ControlDemo(luma_ui::control_center::ControlCenterAction),
        FocusDockApp(usize),
        SelectStdTab(usize),
        CloseStdTab(usize),
        NewStdTab,
        SortListCol(usize),
        SelectFileListRow(usize),
        SwitchListSchema(usize),
        ToolbarCmd(&'static str),
        CalendarAct(CalendarHitKind),
        SwitchTreeMode(usize),
        TreeClick(&'static str, TreeHitKind),
        ToggleSplitCollapse,
        ToggleBlockInk,
        OpenDangerDialog,
        OpenReportDialog,
        OpenConflictDialog,
        OpenPromptDialog,
        OpenPasteDialog,
        DemoRegion,
        PushDemoToast(u8),
        PushCenterNotif(u8),
        ReplayNotifCenter,
        ToggleNotifDrawer,
        TitleBarAct(TitleBarButton),
        ToggleDockGroup,
        SetFlyoutDir(FlyoutDirection),
        OpenShellFlyout(usize, RectF),
        CloseShellFlyout,
        SelectStartApp(usize),
        JumpStartGroup(usize),
        ShowUnifiedMenu(f32, f32, u8),
        ContextMenuCmd(String),
        SelectSideNav(usize),
        DemoSheet(luma_ui::sheet_grid::Action),
        DemoView(luma_ui::document::ViewAction),
    }

    #[derive(Debug, Clone)]
    struct HitRegion {
        id: u32,
        rect: RectF,
        action: Action,
        overlay: bool,
    }

    #[derive(Debug, Clone, Copy)]
    struct SliderRegion {
        id: u32,
        rect: RectF,
        kind: SliderKind,
    }

    const START_GROUPS: [(&str, &str, &[(&str, &str)]); 3] = [
        ("常", "常用应用", &[("Luma Files", "文件"), ("浏览器", "网络"), ("终端", "CLI"), ("音乐", "媒体")]),
        ("开", "开发与设计", &[("VS Code", "IDE"), ("Android Studio", "IDE"), ("Figma", "设计"), ("Rust Analyzer", "工具")]),
        ("系", "系统与效率", &[("Luma 设置", "系统"), ("任务管理器", "监控"), ("日历", "效率"), ("剪贴板", "工具")]),
    ];

    // 终端面板独立于 Studio 的主题配置，仅保存本次运行中的演示值。
    #[derive(Default)]
    struct TerminalDemo {
        panel: Option<TerminalSettings>,
        saved: TerminalOptions,
        capturing: bool,
    }

    impl TerminalDemo {
        fn schemes() -> Vec<ColorScheme> {
            fn rgb(v: u32) -> Rgba {
                Rgba::from_u8((v >> 16) as u8, (v >> 8) as u8, v as u8, 255)
            }
            [
                ("月夜", 0x101727, 0xDFE7FA, 0x74ABFF, 0x7CE8C9),
                ("珊瑚", 0x2C1721, 0xFFEAEB, 0xADAAFF, 0xFF8594),
                ("青竹", 0x0D2523, 0xE0F8EF, 0x6BADEF, 0x70F5AD),
                ("暮紫", 0x211938, 0xF0E5FF, 0xAFA3FF, 0xF0A8FF),
                ("暖沙", 0x2A211A, 0xFBEBCF, 0x8DC4FF, 0xFFD373),
                ("曜石", 0x090909, 0xF6F6F6, 0x5DADFF, 0xFFFFFF),
                ("雪原", 0xF5FAFF, 0x19243B, 0x1956A8, 0x1357C8),
                ("浅樱", 0xFFF1F5, 0x3D1526, 0x334FA4, 0xAF164B),
                ("薄荷", 0xE9F9F1, 0x112D29, 0x135489, 0x026450),
                ("丁香", 0xF6F0FF, 0x30204F, 0x503CB0, 0x71389B),
                ("米纸", 0xFFF8EA, 0x3B2A19, 0x1A5287, 0x964C1D),
                ("素墨", 0xFFFFFF, 0x151515, 0x0040A5, 0x000000),
            ]
            .into_iter()
            .map(|(name, bg, fg, blue, cursor)| {
                let base = if bg < fg {
                    [0x252B36, 0xFF8087, 0x69DB97, 0xFFCE72, blue, 0xDD95FC, 0x6EE0E8, fg]
                } else {
                    [0x222225, 0xBD2338, 0x157646, 0x87540C, blue, 0x952CAA, 0x046779, 0xB7BECC]
                };
                let ansi = std::array::from_fn(|i| {
                    let color = rgb(base[i % 8]).lerp(rgb(cursor), 0.18);
                    if i < 8 { color } else { color.lerp(rgb(0xFFFFFF), 0.23) }
                });
                ColorScheme { name, ansi, back: rgb(bg), ink: rgb(fg), cursor: rgb(cursor) }
            })
            .collect()
        }

        fn open(&mut self, bounds: RectF) {
            let mut panel = TerminalSettings::new(
                self.saved.clone(),
                Self::schemes(),
                &[
                    ("打开设置示例", "Ctrl + ,"),
                    ("下一页设置", "Tab"),
                    ("上一页设置", "Shift + Tab"),
                    ("打开配色方案", "Ctrl + 1"),
                    ("打开文字与光标", "Ctrl + 2"),
                    ("打开启动与交互", "Ctrl + 3"),
                    ("打开快捷键", "Ctrl + 4"),
                    ("切换配色", "方向键"),
                    ("选择上一项设置", "↑"),
                    ("选择下一项设置", "↓"),
                    ("切换开关或分段", "空格"),
                    ("减小数值或关闭开关", "←"),
                    ("增大数值或打开开关", "→"),
                    ("快捷键列表上滚一行", "↑"),
                    ("快捷键列表下滚一行", "↓"),
                    ("向上翻页", "Page Up"),
                    ("向下翻页", "Page Down"),
                    ("滚动到顶部", "Home"),
                    ("滚动到底部", "End"),
                    ("保存到演示内存", "Ctrl + S"),
                    ("取消本次修改", "Esc"),
                ],
                ["PS  Studio > cargo test", "✓  组件预览已就绪", "设置仅在本次演示中生效"],
            );
            panel.set_bounds(bounds);
            self.panel = Some(panel);
            self.log("open");
        }

        fn tick_panel(&mut self, dt: f32) -> bool {
            let Some(panel) = &mut self.panel else { return false; };
            panel.tick(dt);
            if panel.finished() { self.panel = None; }
            true
        }

        fn finish(&mut self, event: SettingsEvent) -> &'static str {
            if let Some(panel) = &mut self.panel { panel.begin_exit(); }
            if self.panel.as_ref().is_some_and(|p| p.finished()) { self.panel = None; }
            match event {
                SettingsEvent::Save(options) => {
                    self.saved = options;
                    self.log("save");
                    "终端设置已保存到演示内存"
                }
                SettingsEvent::Cancel => {
                    self.log("cancel");
                    "终端设置修改已取消"
                }
            }
        }

        fn log(&self, event: &str) {
            if std::env::var("LUMA_STUDIO_LOG").as_deref() == Ok("1") {
                use std::io::Write;
                let value = &self.saved;
                let _ = writeln!(
                    std::io::stderr(),
                    "studio.demo={event} scheme={} font={} blink={} cmd={} history={}",
                    value.scheme, value.font, value.blink, value.default_cmd, value.history,
                );
            }
        }
    }

    const SIDE_NAV_DEMO: [(&str, luma_ui::LumaIcon); 5] = [
        ("此电脑", luma_ui::LumaIcon::ThisPc),
        ("网络", luma_ui::LumaIcon::Network),
        ("Linux (WSL)", luma_ui::LumaIcon::ThisPc),
        ("打印机", luma_ui::LumaIcon::Printer),
        ("回收站", luma_ui::LumaIcon::RecycleBin),
    ];

    fn side_nav_demo_max_scroll(viewport_h: f32) -> f32 {
        (SIDE_NAV_DEMO.len() as f32 * luma_ui::SIDE_NAV_ROW_STRIDE + 8.0 - viewport_h).max(0.0)
    }

    fn side_nav_demo_wheel(offset: f32, delta: f32, viewport_h: f32) -> f32 {
        (offset - delta * 0.55).clamp(0.0, side_nav_demo_max_scroll(viewport_h))
    }

    const BLOCK_SAMPLE: [&str; 3] = [
        " ▐▛███▜▌   █ ▀ ▄ ▌ ▐ ▔ ▕",
        "▝▜█████▛▘  ▘ ▝ ▖ ▗ ▛ ▜ ▙ ▟ ▚ ▞",
        "  ▘▘ ▝▝    ▁▂▃▄▅▆▇█ ▉▊▋▌▍▎▏ ░▒▓",
    ];

    #[cfg(test)]
    #[test]
    fn side_nav_demo_scroll_clamps_to_clipped_viewport() {
        let vh = 104.0;
        let max = side_nav_demo_max_scroll(vh);
        assert_eq!(max, 5.0 * luma_ui::SIDE_NAV_ROW_STRIDE + 8.0 - vh);
        assert_eq!(side_nav_demo_wheel(0.0, 120.0, vh), 0.0);
        assert_eq!(side_nav_demo_wheel(0.0, -1000.0, vh), max);
        assert!((side_nav_demo_wheel(10.0, -20.0, vh) - 21.0).abs() < 1e-5);
        let vp = RectF::new(0.0, 0.0, 236.0, vh);
        let row = |i: usize, off: f32| {
            RectF::new(8.0, 4.0 + i as f32 * luma_ui::SIDE_NAV_ROW_STRIDE - off, 220.0, luma_ui::SIDE_NAV_ROW_HEIGHT)
        };
        assert!(luma_ui::SideNavRow::visible_rect(row(0, max), vp).is_none());
        assert_eq!(luma_ui::SideNavRow::visible_rect(row(4, max), vp), Some(row(4, max)));
        assert_eq!(
            luma_ui::SideNavRow::visible_rect(row(4, 16.0), vp),
            Some(RectF::new(8.0, 92.0, 220.0, 12.0))
        );
        assert!(luma_ui::SideNavRow::visible_rect(row(0, 16.0), vp).is_some());
    }

    #[cfg(test)]
    #[test]
    fn studio_sample_contains_every_block_element() {
        let mut seen = [false; 32];
        for ch in BLOCK_SAMPLE.iter().flat_map(|row| row.chars()).filter(|&ch| ch != ' ') {
            assert!(luma_ui::TerminalBlock::from_text(&ch.to_string()).is_some());
            seen[ch as usize - 0x2580] = true;
        }
        assert!(seen.into_iter().all(|present| present));
    }

    fn open_paste_demo(dialog: &mut LumaDialog) {
        dialog.open_warning(
            "粘贴多行文本？",
            "剪贴板中包含换行符。\n粘贴后可能直接执行命令。",
            "粘贴  Enter",
        );
        dialog.cancel_label = "取消  Esc".into();
    }

    #[cfg(test)]
    #[test]
    fn paste_demo_requires_matching_button_release() {
        let mut dialog = LumaDialog::default();
        open_paste_demo(&mut dialog);
        dialog.anim.snap(1.);
        let vp = RectF::new(0., 0., 630., 274.);
        let (cancel, confirm) = dialog.button_rects(dialog.panel_rect(vp));
        let (x, y) = (confirm.x + 20., confirm.y + 12.);
        assert_eq!(dialog.tone, luma_ui::DialogTone::Warning);
        assert!(dialog.press(vp, x, y));
        assert_eq!(dialog.release(vp, cancel.x + 8., y), None);
        assert!(dialog.press(vp, x, y));
        assert_eq!(dialog.release(vp, x, y), Some(DialogHit::Confirm));
        dialog.close();
        assert_eq!(dialog.key(13, false), None);
    }

    #[cfg(test)]
    #[test]
    fn terminal_demo_keeps_saved_options_only_in_memory() {
        let mut demo = TerminalDemo::default();
        let bounds = RectF::new(0., 0., 900., 540.);
        demo.open(bounds);
        let panel = demo.panel.as_mut().unwrap();
        let _ = panel.key(0x27, false, false);
        let event = panel.key(0x53, true, false).unwrap();
        demo.finish(event);
        if let Some(panel) = &demo.panel { assert!(panel.leaving()); }
        for _ in 0..12 { demo.tick_panel(0.016); }
        assert!(demo.panel.is_none());
        assert_eq!(demo.saved.scheme, 1);
        demo.open(bounds);
        let panel = demo.panel.as_mut().unwrap();
        let _ = panel.key(0x27, false, false);
        let event = panel.key(0x1b, false, false).unwrap();
        demo.finish(event);
        if let Some(panel) = &demo.panel { assert!(panel.leaving()); }
        for _ in 0..12 { demo.tick_panel(0.016); }
        assert!(demo.panel.is_none());
        assert_eq!(demo.saved.scheme, 1);
        assert_eq!(TerminalDemo::default().saved.scheme, TerminalOptions::default().scheme);
        assert!(TerminalDemo::schemes().len() > demo.saved.scheme);
    }

    #[derive(Default)]
    enum RegionDemo {
        #[default]
        Idle,
        Queued,
        Selecting(std::sync::mpsc::Receiver<bool>),
    }

    impl RegionDemo {
        fn request(&mut self) {
            if matches!(self, Self::Idle) { *self = Self::Queued; }
        }

        // 在入口按钮释放捕获后启动遮罩，完成时只返回是否选中。
        fn poll(&mut self, hwnd: HWND) -> Option<(&'static str, ToastTone)> {
            use std::sync::mpsc::{channel, TryRecvError};
            use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_NULL};
            let result = match self {
                Self::Idle => return None,
                Self::Queued => {
                    let (tx, rx) = channel();
                    let target = hwnd.0 as usize;
                    let launch = std::thread::Builder::new().name("studio-region".into()).spawn(move || {
                        let picked = luma_ui::region_select::select_region().is_some();
                        if tx.send(picked).is_ok() {
                            let _ = unsafe { PostMessageW(Some(HWND(target as *mut _)), WM_NULL, WPARAM(0), LPARAM(0)) };
                        }
                    });
                    if launch.is_ok() {
                        *self = Self::Selecting(rx);
                        return None;
                    }
                    ("无法启动选区演示", ToastTone::Error)
                }
                Self::Selecting(rx) => match rx.try_recv() {
                    Ok(true) => ("选区已确认，未截图或复制", ToastTone::Success),
                    Ok(false) => ("已退出选区演示", ToastTone::Info),
                    Err(TryRecvError::Empty) => return None,
                    Err(TryRecvError::Disconnected) => ("选区演示意外结束", ToastTone::Error),
                },
            };
            *self = Self::Idle;
            Some(result)
        }
    }

    #[test]
    fn region_demo_starts_idle_and_discards_the_selection() {
        let mut demo = RegionDemo::default();
        assert!(demo.poll(HWND::default()).is_none());
        demo.request();
        assert!(matches!(demo, RegionDemo::Queued));
        let (tx, rx) = std::sync::mpsc::channel();
        demo = RegionDemo::Selecting(rx);
        demo.request();
        assert!(matches!(demo, RegionDemo::Selecting(_)));
        tx.send(true).unwrap();
        assert!(matches!(demo.poll(HWND::default()), Some((_, ToastTone::Success))));
        assert!(matches!(demo, RegionDemo::Idle));
    }

    struct StudioState {
        hwnd: HWND,
        canvas: Option<LumaCanvas>,
        width_dip: f32,
        height_dip: f32,
        dpi: f32,
        cursor_pos: Option<(f32, f32)>,
        dirty: bool,

        tokens: StudioTokens,
        active_cat: usize,
        terminal_demo: TerminalDemo,
        open_with: crate::open_with_demo::OpenWithDemo,
        region_demo: RegionDemo,
        panel_demo: PanelDemo,
        monitor_demo: luma_ui::control_center::ControlCenterTelemetry,
        tray_switch_demo: [bool; 2],
        desktop_demo: PanelDemo,
        panel_category: usize,
        panel_enabled: bool,
        panel_muted: [bool; 2],
        panel_indicators: std::collections::HashMap<u32, SlideIndicator>,
        cat_indicator: SlideIndicator,

        pacer: FramePacer,
        page_transition: PageTransition,
        scroll: SpringScroll,
        hover_deck: HoverDeck<u32>,
        tile_grip: luma_ui::grid_resize::Grip,
        tag_demo_open: bool,
        tag_demo_name: Option<&'static str>,
        tag_demo_filter: Option<u8>,
        tag_demo_applied: Option<u8>,
        ripples: RipplePool,
        slider_springs: [SpringValue; 12],
        media_demo: luma_ui::media_transport::Transport,
        particles: ParticleBurst,
        tracking_mouse: bool,
        pressed_id: Option<u32>,
        dragging_slider: Option<(SliderKind, RectF, f32, bool)>,
        selecting_search: bool,
        hits: Vec<HitRegion>,
        card_rects: Vec<RectF>,
        overlay_panel_rects: Vec<(RectF, f32)>,
        ripple_bounds_map: std::collections::HashMap<u32, (RectF, f32)>,
        ripple_captured: bool,
        sliders: Vec<SliderRegion>,

        // Interactive demo states
        pill_stop: usize,
        pill_indicator: SlideIndicator,
        ball_spring: SpringValue,
        ball_at_right: bool,

        popup_selected: usize,
        popup_btn_rect: RectF,

        demo_segment: usize,
        seg_indicator: SlideIndicator,
        demo_toggles: [bool; 3],
        demo_checks: [bool; 3],
        demo_radio: usize,

        stepper_val: i32,
        stepper_rect: RectF,
        stepper_pulse: SpringValue,

        search_field: TextFieldState,
        search_rect: RectF,

        tag_items: Vec<AnimatedToken>,
        next_tag_id: u32,
        rename_field: TextFieldState,
        rename_rect: RectF,
        add_btn_x_spring: SpringValue,

        list_selected: usize,
        list_indicator: SlideIndicator,
        disclosure_open: bool,
        disclosure_spring: SpringValue,

        breadcrumb_active: usize,
        crumb_indicator: SlideIndicator,
        crumb_inited: bool,

        demo_slider_val: f32,
        demo_progress_spring: SpringValue,

        // Hero-morph Popover & Modal Sheet
        popover: LumaPopover,
        popover_btn_rect: RectF,
        sheet_open: bool,
        sheet_spring: SpringValue,
        sheet_btn_rect: RectF,

        // Unified Context Menu (shared by Dock, File Manager, and Search Input)
        ctx_menu: LumaMenu,
        ctx_menu_is_text: bool,
        // Unified Adaptive Status-Bar Flyout Container
        shell_flyouts: [FlyoutContainer; 4],
        flyout_dir: FlyoutDirection,
        flyout_content: usize,
        flyout_anchor_rect: RectF,
        // Start Menu Grouped Scrollable App List
        start_scroll: SpringScroll,
        start_list_rect: RectF,
        start_indicator: SlideIndicator,
        dock_pill_rect: RectF,

        // Shell专属组件 preview states
        cc_tiles: [bool; 4],
        cc_media: (usize,bool),
        cc_muted: bool,
        cc_volume: f32,
        cc_brightness: f32,
        dock_hover: luma_ui::dock_hover::DockHover,
        dock_active_idx: usize,
        demo_tab_bar: LumaTabBar,
        demo_list_view: LumaListView,
        demo_list_mode: usize,
        device_fold:luma_ui::side_nav::Folds<u8>,
        cc_motion: LumaReorderBoard,
        demo_reorder_board: LumaReorderBoard,
        demo_calendar: LumaCalendar,
        demo_tree_view: LumaTreeView,
        demo_tree_mode: usize,
        demo_block_accent: bool,
        demo_split_pane: LumaSplitPane,
        demo_split_bounds: RectF,
        demo_v_scrollbar: LumaScrollBar,
        demo_h_scrollbar: LumaScrollBar,
        demo_v_scroll_offset: f32,
        demo_h_scroll_offset: f32,
        demo_v_scroll_metrics: ScrollMetrics,
        demo_h_scroll_metrics: ScrollMetrics,
        demo_side_nav_rows: [luma_ui::SideNavRow; 5],
        demo_pager: luma_ui::document::Pager,
        demo_view: luma_ui::document::PageView,
        demo_grid:luma_ui::sheet_grid::Grid,
        demo_sheet_cursor:luma_ui::sheet_grid::Cursor,
        demo_sheet_page:u16,
        demo_side_nav_selected: usize,
        picker:Option<luma_ui::color_picker::Picker>,
        demo_preferences:luma_ui::preference_group::PreferenceGroup,
        demo_suggest:luma_ui::suggestion_flyout::SuggestionFlyout,
        demo_suggest_rows:[std::cell::RefCell<luma_ui::SideNavRow>;2],
        demo_side_nav_scroll: f32,
        demo_side_nav_rect: RectF,
        demo_dialog: LumaDialog,
        demo_tooltip: LumaTooltip,
        demo_tooltip_targets: Vec<(String, RectF, String, Option<&'static str>)>,
        demo_toast_stack: LumaToastStack,
        demo_notif_center: LumaNotificationCenter,
        notif_drawer_open: bool,
        notif_drawer_spring: SpringValue,
        notif_push_seq: usize,
        demo_title_bar: LumaTitleBar,
        demo_cpu_chart: LumaSparkline,
        demo_xfer_chart: LumaSparkline,
        chart_tick_accum: f32,
        clock_elapsed: f32,
        list_view_rect: RectF,
        dock_group_expanded: bool,
        dock_group_presence: SpringValue,

        toast: String,
    }

    struct PropsWindowState {
        hwnd: HWND,
        canvas: Option<LumaCanvas>,
        width_dip: f32,
        height_dip: f32,
        dpi: f32,
        dark_mode: bool,
        accent: Rgba,
        active_tab: usize,
        tokens_snapshot: StudioTokens,
        cursor_pos: Option<(f32, f32)>,
        tab_rects: [RectF; 3],
        close_rect: RectF,
    }

    thread_local! {
        static STUDIO: RefCell<Option<StudioState>> = const { RefCell::new(None) };
        static PROPS_WIN: RefCell<Option<PropsWindowState>> = const { RefCell::new(None) };
    }

    fn clipboard_set_text(hwnd: HWND, text: &str) {
        if text.is_empty() {
            return;
        }
        let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        let bytes = wide.len() * 2;
        unsafe {
            if OpenClipboard(Some(hwnd)).is_ok() {
                let _ = EmptyClipboard();
                if let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, bytes) {
                    let ptr = GlobalLock(hmem) as *mut u16;
                    if !ptr.is_null() {
                        core::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
                        let _ = GlobalUnlock(hmem);
                        let _ = SetClipboardData(CF_UNICODETEXT, Some(HANDLE(hmem.0)));
                    }
                }
                let _ = CloseClipboard();
            }
        }
    }

    fn clipboard_get_text(hwnd: HWND) -> Option<String> {
        unsafe {
            if OpenClipboard(Some(hwnd)).is_err() {
                return None;
            }
            let out = GetClipboardData(CF_UNICODETEXT).ok().and_then(|h| {
                let ptr = GlobalLock(HGLOBAL(h.0)) as *const u16;
                if ptr.is_null() {
                    return None;
                }
                let mut len = 0usize;
                while len < 4096 && *ptr.add(len) != 0 {
                    len += 1;
                }
                let slice = core::slice::from_raw_parts(ptr, len);
                let s = String::from_utf16_lossy(slice);
                let _ = GlobalUnlock(HGLOBAL(h.0));
                Some(s)
            });
            let _ = CloseClipboard();
            out
        }
    }

    fn is_key_down(vk: i32) -> bool {
        unsafe { (GetKeyState(vk) as u16 & 0x8000) != 0 }
    }

    impl StudioState {
        fn new(hwnd: HWND) -> Self {
            let tokens = StudioTokens::load();
            set_global_motion_level(tokens.motion_level);
            let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as f32;
            let mut rc = RECT::default();
            let _ = unsafe { GetClientRect(hwnd, &mut rc) };
            let w_px = (rc.right - rc.left).max(1) as u32;
            let h_px = (rc.bottom - rc.top).max(1) as u32;
            let canvas = LumaCanvas::new(hwnd, w_px, h_px, dpi).ok();

            let mut page_transition = PageTransition::new(14.0);
            page_transition.trigger(1.0);

            let initial_tags = [
                ("Rust", Rgba::from_u8(251, 146, 60, 255)),
                ("Direct2D", Rgba::from_u8(96, 165, 250, 255)),
                ("180Hz 弹簧", Rgba::from_u8(52, 211, 153, 255)),
                ("Reveal 辉光", Rgba::from_u8(167, 139, 250, 255)),
            ];
            let mut tag_items = Vec::new();
            let mut x_acc = 0.0f32;
            for (i, (lbl, col)) in initial_tags.into_iter().enumerate() {
                let tw = (lbl.chars().count() as f32 * 9.5 + 48.0).clamp(76.0, 150.0);
                tag_items.push(AnimatedToken {
                    id: (i + 1) as u32,
                    label: lbl.to_string(),
                    color: col,
                    x_spring: SpringValue::snappy(x_acc),
                    scale_spring: SpringValue::bouncy(1.0),
                    renaming: false,
                });
                x_acc += tw + 8.0;
            }

            let mut st = Self {
                hwnd,
                canvas,
                width_dip: w_px as f32 * 96.0 / dpi,
                height_dip: h_px as f32 * 96.0 / dpi,
                dpi,
                cursor_pos: None,
                dirty: true,
                tokens: tokens.clone(),
                active_cat: 0,
                terminal_demo: TerminalDemo::default(),
                open_with: Default::default(),
                region_demo: RegionDemo::default(),
                panel_demo: PanelDemo::Detail,
                monitor_demo: luma_ui::control_center::ControlCenterTelemetry {
                    cpu_available: true, cpu_pct: 42, ram_pct: 52, ram_used_gb: 8.3, ram_total_gb: 16.,
                    net_down_label: "1.5M/s".into(), net_up_label: "72K/s".into(), ..Default::default()
                },
                tray_switch_demo: [true, true],
                desktop_demo: PanelDemo::Detail,
                panel_category: 0,
                panel_enabled: true,
                panel_muted: [false, true],
                panel_indicators: std::collections::HashMap::new(),
                cat_indicator: SlideIndicator::new(0.0, 1.0),
                pacer: FramePacer::new(),
                page_transition,
                scroll: SpringScroll::new(),
                hover_deck: HoverDeck::new(),
                tile_grip: Default::default(),
                tag_demo_open: true,
                tag_demo_name: Some("项目资料"),
                tag_demo_filter: None,
                tag_demo_applied: Some(1),
                ripples: RipplePool::default(),
                slider_springs: [
                    SpringValue::snappy((tokens.stiffness - 120.0) / 480.0),
                    SpringValue::snappy((tokens.damping - 10.0) / 40.0),
                    SpringValue::snappy((tokens.radius - 2.0) / 16.0),
                    SpringValue::snappy((tokens.reveal_radius - 50.0) / 190.0),
                    SpringValue::snappy(tokens.reveal_intensity / 1.2),
                    SpringValue::snappy(tokens.ripple_strength / 0.45),
                    SpringValue::snappy(0.72),
                    SpringValue::snappy(0.76),
                    SpringValue::snappy(0.84),
                    SpringValue::snappy(0.38),
                    SpringValue::snappy(0.72),
                    SpringValue::snappy(0.),
                ],
                media_demo: Default::default(),
                particles: ParticleBurst::default(),
                tracking_mouse: false,
                pressed_id: None,
                dragging_slider: None,
                selecting_search: false,
                hits: Vec::new(),
                card_rects: Vec::new(),
                overlay_panel_rects: Vec::new(),
                ripple_bounds_map: std::collections::HashMap::new(),
                ripple_captured: false,
                sliders: Vec::new(),
                pill_stop: 0,
                pill_indicator: SlideIndicator::new(0.0, 1.0),
                ball_spring: SpringValue::bouncy(0.0),
                ball_at_right: false,
                popup_selected: 0,
                popup_btn_rect: RectF::default(),
                demo_segment: 1,
                seg_indicator: SlideIndicator::new(1.0, 1.0),
                demo_toggles: [true, false, true],
                demo_checks: [true, false, true],
                demo_radio: 0,
                stepper_val: 12,
                stepper_rect: RectF::default(),
                stepper_pulse: SpringValue::bouncy(0.0),
                search_field: TextFieldState::new(64),
                search_rect: RectF::default(),
                tag_items,
                next_tag_id: 10,
                rename_field: TextFieldState::new(16),
                rename_rect: RectF::default(),
                add_btn_x_spring: SpringValue::snappy(x_acc),
                list_selected: 3,
                list_indicator: SlideIndicator::new(3.0 * 38.0, 34.0),
                disclosure_open: true,
                disclosure_spring: SpringValue::entrance(1.0),
                breadcrumb_active: 4,
                crumb_indicator: SlideIndicator::new(0.0, 64.0),
                crumb_inited: false,
                demo_slider_val: 0.72,
                demo_progress_spring: SpringValue::smooth(0.72),
                popover: LumaPopover::default(),
                popover_btn_rect: RectF::default(),
                sheet_open: false,
                sheet_spring: SpringValue::entrance(0.0),
                sheet_btn_rect: RectF::default(),
                ctx_menu: LumaMenu::default(),
                ctx_menu_is_text: false,
                shell_flyouts: [
                    FlyoutContainer::new(FlyoutDirection::Up, 332.0, 218.0),
                    FlyoutContainer::new(FlyoutDirection::Up, 304.0, 224.0),
                    FlyoutContainer::new(FlyoutDirection::Up, 286.0, 118.0),
                    FlyoutContainer::new(FlyoutDirection::Up, 256.0, 168.0),
                ],
                flyout_dir: FlyoutDirection::Up,
                flyout_content: 0,
                flyout_anchor_rect: RectF::default(),
                start_scroll: SpringScroll::new(),
                start_list_rect: RectF::default(),
                start_indicator: SlideIndicator::new(24.0, 30.0),
                dock_pill_rect: RectF::default(),
                cc_tiles: [true, true, false, true],
                cc_media: (0,true),
                cc_muted: false,
                cc_volume: 0.76,
                cc_brightness: 0.84,
                dock_hover: Default::default(),
                dock_active_idx: 0,
                demo_tab_bar: LumaTabBar::default(),
                demo_list_view: LumaListView::sample_file_manager(),
                demo_list_mode: 0,
                device_fold:Default::default(),
                cc_motion: Default::default(),
                demo_reorder_board: LumaReorderBoard::sample_control_center_customizer(),
                demo_calendar: LumaCalendar::default(),
                demo_tree_view: LumaTreeView::sample_file_explorer(),
                demo_tree_mode: 0,
                demo_block_accent: true,
                demo_split_pane: LumaSplitPane::horizontal(0.38, 0.22, 0.65),
                demo_split_bounds: RectF::new(0.0, 0.0, 0.0, 0.0),
                demo_v_scrollbar: LumaScrollBar::default(),
                demo_h_scrollbar: LumaScrollBar::default(),
                demo_v_scroll_offset: 120.0,
                demo_h_scroll_offset: 180.0,
                demo_v_scroll_metrics: ScrollMetrics::default(),
                demo_h_scroll_metrics: ScrollMetrics::default(),
                demo_side_nav_rows: std::array::from_fn(|_| luma_ui::SideNavRow::new()),
                demo_pager: Default::default(),
                demo_view: Default::default(),
                demo_grid:Default::default(),
                demo_sheet_cursor:Default::default(),
                demo_sheet_page:0,
                demo_side_nav_selected: 3,
                picker:None,
                demo_preferences:Default::default(),
                demo_suggest:Default::default(),
                demo_suggest_rows:Default::default(),
                demo_side_nav_scroll: 16.0,
                demo_side_nav_rect: RectF::default(),
                demo_dialog: LumaDialog::default(),
                demo_tooltip: LumaTooltip::default(),
                demo_tooltip_targets: Vec::new(),
                demo_toast_stack: LumaToastStack::default(),
                demo_notif_center: LumaNotificationCenter::new_with_demo_data(),
                notif_drawer_open: false,
                notif_drawer_spring: SpringValue::entrance(0.0),
                notif_push_seq: 0,
                demo_title_bar: LumaTitleBar::new("Luma Files", "LF").with_subtitle("搜索 D:\\my-shell 或输入命令..."),
                demo_cpu_chart: LumaSparkline::sample_cpu_demo(),
                demo_xfer_chart: LumaSparkline::sample_transfer_demo(),
                chart_tick_accum: 0.0,
                clock_elapsed: 0.0,
                list_view_rect: RectF::default(),
                dock_group_expanded: false,
                dock_group_presence: luma_ui::edge_shelf::dock_spring(0.0),
                toast: "已启用 VSync 顺滑循环与三层裁切淡白涟漪".to_string(),
            };
            st.sync_spring_params();
            st.apply_dwm_theme();
            st
        }

        fn palette(&self) -> LumaPalette {
            let base = LumaPalette::for_dark_mode(self.tokens.dark_mode);
            let accent = self.tokens.accent_color();
            base.with_accent(accent)
        }

        fn sync_spring_params(&mut self) {
            let s = self.tokens.stiffness;
            let d = self.tokens.damping;
            self.hover_deck.set_spring_params(s, d);
            self.cat_indicator.pos.stiffness = s;
            self.cat_indicator.pos.damping = d;
            self.pill_indicator.pos.stiffness = s;
            self.pill_indicator.pos.damping = d;
            self.seg_indicator.pos.stiffness = s;
            self.seg_indicator.pos.damping = d;
            self.list_indicator.pos.stiffness = s;
            self.list_indicator.pos.damping = d;
            self.crumb_indicator.pos.stiffness = s;
            self.crumb_indicator.pos.damping = d;
            self.ball_spring.stiffness = s;
            self.ball_spring.damping = d;
            self.popover.set_spring_params(s, (d * 1.15).max(16.0));
            self.sheet_spring.stiffness = s;
            self.sheet_spring.damping = (d * 1.2).max(16.0);
            for fl in &mut self.shell_flyouts { fl.set_spring_params(s, d); }
            self.demo_notif_center.set_spring_params(s, d);
            self.notif_drawer_spring.stiffness = s;
            self.notif_drawer_spring.damping = (d * 1.12).max(16.0);
            self.page_transition.progress.stiffness = s;
            self.page_transition.progress.damping = (d * 1.15).max(14.0);
        }

        fn apply_dwm_theme(&self) {
            let dark: i32 = if self.tokens.dark_mode { 1 } else { 0 };
            let backdrop: i32 = 2;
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

        fn any_animating(&self) -> bool {
            if let Some(panel) = &self.terminal_demo.panel {
                return panel.is_animating();
            }
            self.open_with.animating() || self.page_transition.is_animating()
                || self.scroll.is_animating()
                || self.hover_deck.is_animating() || self.tile_grip.active()
                || self.panel_indicators.values().any(|i|i.is_animating())
                || self.cat_indicator.is_animating()
                || self.pill_indicator.is_animating()
                || self.seg_indicator.is_animating()
                || self.list_indicator.is_animating()
                || self.crumb_indicator.is_animating()
                || !self.ball_spring.is_settled()
                || !self.disclosure_spring.is_settled()
                || !self.stepper_pulse.is_settled()
                || !self.demo_progress_spring.is_settled()
                || self.media_demo.animating()
                || (matches!(self.active_cat,0|4) && self.media_demo.mode==luma_ui::media_transport::Mode::Playing)
                || self.popover.is_animating()
                || !self.sheet_spring.is_settled()
                || self.ctx_menu.is_animating()
                || self.shell_flyouts.iter().any(|f| f.is_animating())
                || self.demo_calendar.is_animating()
                || self.demo_tree_view.is_animating()
                || self.start_scroll.is_animating()
                || self.start_indicator.is_animating()
                || !self.add_btn_x_spring.is_settled()
                || self.search_field.is_animating()
                || self.rename_field.is_animating()
                || self.tag_items.iter().any(|t| !t.x_spring.is_settled() || !t.scale_spring.is_settled())
                || self.dock_hover.is_animating()
                || self.demo_tab_bar.is_animating()
                || self.demo_list_view.is_animating()
                || self.cc_motion.is_animating() || self.demo_reorder_board.is_animating()
                || self.demo_dialog.is_animating()
                || !self.demo_toast_stack.items.is_empty()
                || self.demo_notif_center.is_animating()
                || !self.notif_drawer_spring.is_settled()
                || self.notif_drawer_open
                || self.demo_tooltip.is_visible()
                || !self.demo_tooltip.active_key.is_empty()
                || self.demo_split_pane.dragging
                || self.demo_v_scrollbar.is_animating()
                || self.demo_h_scrollbar.is_animating()
                || self.picker.as_ref().is_some_and(|p|p.active())
                || self.demo_view.active() || self.demo_pager.active() || self.demo_grid.active() || self.demo_preferences.active() || self.demo_suggest.is_animating() || self.demo_suggest_rows.iter().any(|r| r.borrow().is_animating())
                || self.demo_side_nav_rows.iter().any(|r| r.is_animating())
                || !self.dock_group_presence.is_settled()
                || self.slider_springs.iter().any(|s| !s.is_settled())
                || self.ripples.is_animating()
                || self.particles.is_animating()
        }

        fn commit_tag_rename(&mut self, cancel: bool) {
            if let Some(idx) = self.tag_items.iter().position(|t| t.renaming) {
                if cancel || self.rename_field.text.trim().is_empty() {
                    if self.tag_items[idx].label.is_empty() {
                        self.tag_items.remove(idx);
                    } else {
                        self.tag_items[idx].renaming = false;
                    }
                } else {
                    self.tag_items[idx].label = self.rename_field.text.trim().to_string();
                    self.tag_items[idx].renaming = false;
                }
                self.rename_field.set_focused(false);
                self.rename_field.clear();
                self.reflow_tags();
                self.dirty = true;
            }
        }

        fn reflow_tags(&mut self) {
            let mut x_acc = 0.0f32;
            for t in &mut self.tag_items {
                let text = if t.renaming { &self.rename_field.text } else { &t.label };
                let tw = (text.chars().count().max(4) as f32 * 9.5 + 48.0).clamp(84.0, 156.0);
                t.x_spring.set_target(x_acc);
                x_acc += tw + 8.0;
            }
            self.add_btn_x_spring.set_target(x_acc);
        }

        fn tick_animations(&mut self) {
            let dt = self.pacer.next_dt();
            if self.terminal_demo.tick_panel(dt) {
                self.dirty = true;
                return;
            }
            if self.open_with.active() { self.open_with.tick(dt); }
            self.page_transition.tick(dt);
            let prev_sy = self.scroll.offset();
            self.scroll.tick(dt);
            let new_sy = self.scroll.offset();
            if (new_sy - prev_sy).abs() > 0.01 {
                self.ripples.shift_y(prev_sy - new_sy);
            }
            self.hover_deck.tick(dt);
            for indicator in self.panel_indicators.values_mut() {indicator.tick(dt);}
            self.tile_grip.set_visible(self.hover_deck.hover_amount(28500)>0.02 || self.pressed_id==Some(28500));
            if self.hover_deck.press_amount(28500)>0.1 {self.tile_grip.press();}else{self.tile_grip.release();}
            self.tile_grip.tick(dt);
            self.cat_indicator.tick(dt);
            self.pill_indicator.tick(dt);
            self.seg_indicator.tick(dt);
            self.list_indicator.tick(dt);
            self.crumb_indicator.tick(dt);
            self.dirty |= luma_ui::control_center::view::step_popup_hover_springs(dt);
            self.ball_spring.step(dt);
            self.disclosure_spring.step(dt);
            self.stepper_pulse.step(dt);
            self.demo_progress_spring.step(dt);
            self.media_demo.tick(dt);
            if matches!(self.active_cat,0|4) && self.media_demo.mode==luma_ui::media_transport::Mode::Playing
                && !matches!(self.dragging_slider,Some((SliderKind::MediaSeek,..))) {
                self.media_demo.position+= (dt*1000.).round() as u32;
                if self.media_demo.position>=self.media_demo.duration {self.media_demo=Default::default();}
            }
            self.popover.step(dt);
            self.sheet_spring.step(dt);
            self.ctx_menu.tick(dt);
            for fl in &mut self.shell_flyouts { fl.tick(dt); }
            self.demo_calendar.tick(dt);
            let prev_ssy = self.start_scroll.offset();
            self.start_scroll.tick(dt);
            let new_ssy = self.start_scroll.offset();
            if (new_ssy - prev_ssy).abs() > 0.01 {
                let dy = prev_ssy - new_ssy;
                for r in &mut self.ripples.ripples {
                    if self.start_list_rect.contains(r.origin_x, r.origin_y) {
                        r.origin_y += dy;
                        r.clip_y += dy;
                    }
                }
            }
            self.start_indicator.tick(dt);
            self.add_btn_x_spring.step(dt);
            self.search_field.tick(dt);
            self.rename_field.tick(dt);
            for t in &mut self.tag_items {
                t.x_spring.step(dt);
                t.scale_spring.step(dt);
            }
            self.dirty |= self.dock_hover.step(dt, luma_ui::current_motion_budget().allows_physics_transform);
            self.demo_tab_bar.tick(dt);
            self.demo_list_view.tick(dt);
            self.device_fold.tick(dt);
            self.demo_reorder_board.tick(dt);
            self.cc_motion.tick(dt);
            self.demo_tree_view.step(dt);
            let split_hov = self.cursor_pos.map(|(cx, cy)| self.demo_split_pane.layout(self.demo_split_bounds).divider.inset(-3.0, -3.0).contains(cx, cy)).unwrap_or(false);
            self.demo_split_pane.step(dt, split_hov);
            self.demo_v_scrollbar.tick(dt);
            self.demo_h_scrollbar.tick(dt);
            if let Some(p)=self.picker.as_mut(){p.tick(dt);if p.done(){self.picker=None;}}
            self.demo_preferences.tick(dt);
            self.demo_pager.tick(dt);
            self.demo_view.tick(dt);
            self.demo_grid.tick(dt);
            self.demo_suggest.tick(dt);
            for row in &mut self.demo_suggest_rows {row.get_mut().tick(dt);}
            for row in &mut self.demo_side_nav_rows {
                row.tick(dt);
            }
            self.demo_dialog.step(dt);
            self.demo_tooltip.step(dt);
            self.demo_toast_stack.step(dt);
            let nc_accent = self.tokens.accent_color();
            self.demo_notif_center.tick(dt, nc_accent);
            self.notif_drawer_spring.step(dt);
            self.clock_elapsed += dt;
            self.chart_tick_accum += dt;
            if self.chart_tick_accum >= 0.45 {
                self.chart_tick_accum = 0.0;
                let t = self.clock_elapsed;
                let cpu = (38.0 + (t * 1.7).sin() * 16.0 + (t * 4.3).cos() * 9.0).clamp(8.0, 96.0);
                let xfer = (890.0 + (t * 1.1).cos() * 130.0 + (t * 3.1).sin() * 65.0).clamp(240.0, 1180.0);
                self.monitor_demo.cpu_pct = cpu.round() as u8;
                self.monitor_demo.net_down_label = format!("{xfer:.0}K/s");
                self.demo_cpu_chart.push_sample(cpu);
                self.demo_xfer_chart.push_sample(xfer);
            }
            self.dock_group_presence.step(dt);
            for s in &mut self.slider_springs {
                s.step(dt);
            }
            self.ripples.tick(dt);
            self.particles.tick(dt);
            self.dirty = true;
        }

        fn sync_ime_position(&self) {
            let scale = self.dpi.max(96.0) / 96.0;
            if let Some(r) = self.open_with.search_rect() {
                set_ime_caret_position(self.hwnd, ((r.x + 20.) * scale) as i32,
                    ((r.y + 5.) * scale) as i32, (18. * scale) as i32);
            } else if self.rename_field.focused && self.rename_rect.w > 1.0 {
                let caret_x_dip = self
                    .canvas
                    .as_ref()
                    .map(|c| c.measure_text_x(&self.rename_field.text, self.rename_field.caret))
                    .unwrap_or(0.0);
                let ix = ((self.rename_rect.x + 12.0 + caret_x_dip) * scale).round() as i32;
                let iy = ((self.rename_rect.y + 5.0) * scale).round() as i32;
                let lh = (18.0 * scale).round() as i32;
                set_ime_caret_position(self.hwnd, ix, iy, lh);
            } else if self.search_field.focused && self.search_rect.w > 1.0 {
                let caret_x_dip = self
                    .canvas
                    .as_ref()
                    .map(|c| c.measure_text_x(&self.search_field.text, self.search_field.caret))
                    .unwrap_or(0.0);
                let ix = ((self.search_rect.x + 34.0 + caret_x_dip) * scale).round() as i32;
                let iy = ((self.search_rect.y + 8.0) * scale).round() as i32;
                let lh = (20.0 * scale).round() as i32;
                set_ime_caret_position(self.hwnd, ix, iy, lh);
            }
        }

        fn update_slider_value(&mut self, kind: SliderKind, norm: f32, snap: bool) {
            let n = norm.clamp(0.0, 1.0);
            let sp = &mut self.slider_springs[kind.index()];
            if snap {
                sp.snap(n);
            } else {
                sp.set_target(n);
            }
            match kind {
                SliderKind::Stiffness => {
                    self.tokens.stiffness = (120.0 + n * 480.0).round();
                    self.sync_spring_params();
                }
                SliderKind::Damping => {
                    self.tokens.damping = (10.0 + n * 40.0).round();
                    self.sync_spring_params();
                }
                SliderKind::Radius => self.tokens.radius = (2.0 + n * 16.0).round(),
                SliderKind::RevealRadius => self.tokens.reveal_radius = (50.0 + n * 190.0).round(),
                SliderKind::RevealIntensity => self.tokens.reveal_intensity = n * 1.2,
                SliderKind::Ripple => self.tokens.ripple_strength = n * 0.45,
                SliderKind::MediaSeek => self.media_demo.position=(n*self.media_demo.duration as f32).round() as u32,
                SliderKind::DemoSlider => {
                    self.demo_slider_val = n;
                    self.demo_progress_spring.set_target(n);
                }
                SliderKind::CcVolume => self.cc_volume = n,
                SliderKind::CcBrightness => self.cc_brightness = n,
                SliderKind::PanelVolume(_) => {}
            }
            self.dirty = true;
        }

        fn show_report_sample(&mut self, filtered: bool) {
            use luma_ui::dialog::{ReportRow, ReportTone};
            let mut rows: Vec<ReportRow> = vec![
                ("已完成".into(), "旅途.jpg".into(), "相机 · DCIM".into(), ReportTone::Success),
                ("失败".into(), "日落.mp4".into(), "设备已断开，请检查连接".into(), ReportTone::Danger),
                ("未确认".into(), "海边.jpg".into(), "请核对两端的文件".into(), ReportTone::Warning),
            ];
            if filtered { rows.remove(0); }
            self.demo_dialog.open_report("设备复制记录  #12    ·    1 / 1",
                "已完成 1  ·  失败 1  ·  未确认 1\n目标  图片\\假期\n连接已断开，请先检查目标文件是否完整",
                rows, 3, false, false);
            self.demo_dialog.report_filter(filtered, 2);
            self.dirty = true;
        }

        // 演示只反馈选择结果。
        fn finish_dialog(&mut self, hit: DialogHit) {
            if let Some(filtered) = self.demo_dialog.report_filtered() {
                if hit == DialogHit::ReportSelect {
                    self.demo_toast_stack.push("选中源项", "优先选中当前栏可见的未完成项，无匹配时查找另一栏", ToastTone::Success, None, 3.5);
                    self.demo_dialog.close();
                    self.dirty = true;
                    return;
                }
                if hit == DialogHit::ReportFilter {
                    self.show_report_sample(!filtered);
                    return;
                }
                if hit == DialogHit::Confirm {
                    self.demo_dialog.confirm_label = "演示不复制".into();
                    self.dirty = true;
                    return;
                }
            }
            if hit == DialogHit::Confirm {
                let title = if self.demo_dialog.tone == luma_ui::DialogTone::Warning {
                    "已确认演示，未粘贴任何内容"
                } else {
                    "操作已确认"
                };
                self.toast = title.to_owned();
                self.demo_toast_stack.push(title, self.demo_dialog.title.clone(), ToastTone::Success, None, 3.5);
            }
            self.demo_dialog.close();
            self.dirty = true;
        }

        fn execute_action(&mut self, action: Action) {
            if !matches!(action, Action::FocusSearch | Action::ClearSearch | Action::ContextMenuCmd(_) | Action::ShowUnifiedMenu(_, _, 0)) {
                self.search_field.set_focused(false);
            }
            if !matches!(action, Action::SplitNewToken(_)) {
                self.commit_tag_rename(false);
            }
            if !matches!(action, Action::ShowUnifiedMenu(_, _, _) | Action::ContextMenuCmd(_)) {
                if self.ctx_menu.open {
                    self.ctx_menu.close();
                }
            }

            match action {
                Action::ShowPanel(state) => {
                    if self.desktop_demo == PanelDemo::Confirm {self.desktop_demo=PanelDemo::Detail;}
                    self.panel_demo = state;
                }
                Action::MonitorDemo(action) => {
                    if !luma_ui::monitor::toggle(&mut self.monitor_demo, action) {
                        self.toast = "演示模式下不会启动任务管理器".into();
                    }
                }
                Action::DesktopDemo(step) => {
                    if self.panel_demo == PanelDemo::Confirm {self.panel_demo=PanelDemo::Detail;}
                    self.desktop_demo = step;
                }
                Action::CommitDesktop => {
                    self.desktop_demo = PanelDemo::Detail;
                    self.toast = "已完成体验演示".into();
                }
                Action::TraySwitchDemo(i) => self.tray_switch_demo[i] ^= true,
                Action::PanelSlider(_) => {}
                Action::MutePanel(input) => self.panel_muted[input as usize] ^= true,
                Action::SelectPanelCategory(index) => self.panel_category = index,
                Action::CommitPanel => {
                    self.panel_enabled = !self.panel_enabled;
                    self.panel_demo = PanelDemo::Detail;
                }
                Action::SelectCategory(TERMINAL_DEMO) => {
                    self.demo_tooltip.clear();
                    self.hover_deck.set_hovered(None);
                    self.terminal_demo.open(RectF::new(0., 0., self.width_dip, self.height_dip));
                }
                Action::SelectCategory(idx) => {
                    self.panel_demo = PanelDemo::Detail;
                    self.desktop_demo=PanelDemo::Detail;
                    self.panel_indicators.clear();
                    let idx = idx.min(CATEGORY_TABS.len() - 1);
                    if idx != self.active_cat {
                        let dir = if idx > self.active_cat { 1.0 } else { -1.0 };
                        self.active_cat = idx;
                        self.scroll.jump_to(0.0);
                        self.sync_spring_params();
                        self.cat_indicator.set_target(idx as f32, 1.0);
                        self.page_transition.trigger(dir);
                        self.popover.close();
                    }
                }
                Action::SetDark(dark) => {
                    self.tokens.dark_mode = dark;
                    self.apply_dwm_theme();
                }
                Action::SetMotion(lvl) => {
                    self.tokens.motion_level = lvl.min(2);
                    set_global_motion_level(self.tokens.motion_level);
                }
                Action::PickAccent => self.picker=Some(luma_ui::color_picker::Picker::new(luma_ui::color_picker::rgb(self.tokens.accent_color()))),
                Action::SetClickEffect(style) => {
                    self.ripples.style = style;
                    self.toast = format!("点击反馈已切换：{}", style.label());
                }
                Action::ReplayEntrance => {
                    self.sync_spring_params();
                    self.page_transition.trigger(1.0);
                }
                Action::ResetDefaults => {
                    self.tokens = StudioTokens::default();
                    set_global_motion_level(self.tokens.motion_level);
                    self.sync_spring_params();
                    self.apply_dwm_theme();
                    self.page_transition.trigger(1.0);
                    self.toast = "已恢复默认参数".to_string();
                }
                Action::ExportTokens => match self.tokens.save() {
                    Ok(_) => self.toast = "已导出 luma-ui-tokens.json".to_string(),
                    Err(_) => self.toast = "导出失败".to_string(),
                },
                Action::SelectPillStop(idx) => {
                    self.pill_stop = idx.min(3);
                    self.sync_spring_params();
                    self.pill_indicator.set_target(self.pill_stop as f32, 1.0);
                }
                Action::BounceBall => {
                    self.sync_spring_params();
                    self.ball_at_right = !self.ball_at_right;
                    self.ball_spring.set_target(if self.ball_at_right { 1.0 } else { 0.0 });
                }
                Action::FileTag(action) => {
                    use luma_ui::file_tags::TagAction::*;
                    match action {
                        Toggle => self.tag_demo_open = !self.tag_demo_open,
                        Create => {
                            self.tag_demo_open = true;
                            self.tag_demo_name = Some("新标记");
                        }
                        ClearFilter => self.tag_demo_filter = None,
                        ClearSelection => self.tag_demo_applied = None,
                        Filter(id) => self.tag_demo_filter = (self.tag_demo_filter != Some(id)).then_some(id),
                        Assign(id) => self.tag_demo_applied = Some(id),
                        Rename(_) => self.tag_demo_name = Some(if self.tag_demo_name == Some("复核") { "项目资料" } else { "复核" }),
                        Delete(id) => {
                            self.tag_demo_name = None;
                            if self.tag_demo_applied == Some(id) { self.tag_demo_applied = None; }
                            if self.tag_demo_filter == Some(id) { self.tag_demo_filter = None; }
                        }
                    }
                }
                Action::DemoButtonClick(name) => self.toast = format!("按钮触发：{name}"),
                Action::DemoView(action)=>self.demo_view.action(action,self.tokens.motion_level>0),
                Action::DemoSheet(action)=>{
                    match action {
                        luma_ui::sheet_grid::Action::Sheet(page)=>{self.demo_pager.arrive(self.demo_sheet_page,page,2);self.demo_sheet_page=page;self.demo_sheet_cursor=Default::default();}
                        luma_ui::sheet_grid::Action::Copy=>self.toast="示例 · 文件管理器会复制单元格或表格".into(),
                        other=>self.demo_sheet_cursor.apply(other),
                    }
                }
                Action::SelectSideNav(index) => {
                    let index = index.min(SIDE_NAV_DEMO.len() - 1);
                    self.demo_side_nav_selected = index;
                    self.toast = format!("侧栏导航行示例：选中 {}", SIDE_NAV_DEMO[index].0);
                }
                Action::OpenWith(empty) => {
                    self.demo_tooltip.clear();
                    self.hover_deck.set_hovered(None);
                    self.dock_hover.leave();
                    self.open_with.open(empty);
                }
                Action::TogglePopupMenu => {
                    let items = POPUP_OPTIONS.iter().enumerate().map(|(i, label)| {
                        LumaMenuItem::action_owned(format!("studio_popup:{i}"), *label, "")
                            .with_checked(i == self.popup_selected)
                    }).collect();
                    self.scroll.jump_to(self.scroll.offset());
                    self.ctx_menu.show_dropdown(220, self.popup_btn_rect, self.popover_viewport(), items);
                }
                Action::SelectPopupOption(idx) => {
                    self.popup_selected = idx.min(POPUP_OPTIONS.len() - 1);
                    self.toast = format!("已选：{}", POPUP_OPTIONS[self.popup_selected]);
                }
                Action::SelectSegment(i) => {
                    self.demo_segment = i.min(3);
                    self.sync_spring_params();
                    self.seg_indicator.set_target(self.demo_segment as f32, 1.0);
                }
                Action::ToggleDemo(i) => {
                    if let Some(v) = self.demo_toggles.get_mut(i) {
                        *v = !*v;
                    }
                }
                Action::ToggleCheckbox(i) => {
                    if let Some(v) = self.demo_checks.get_mut(i) {
                        *v = !*v;
                    }
                }
                Action::SelectRadio(i) => self.demo_radio = i.min(2),
                Action::StepDelta(d) => {
                    self.stepper_val = (self.stepper_val + d).clamp(0, 99);
                    self.stepper_pulse.snap(if d > 0 { 1.0 } else { -1.0 });
                    self.stepper_pulse.set_target(0.0);
                }
                Action::FocusSearch => {
                    self.search_field.set_focused(true);
                }
                Action::ClearSearch => {
                    self.search_field.clear();
                    self.search_field.set_focused(true);
                }
                Action::RemoveToken(id, rect, col) => {
                    if let Some(pos) = self.tag_items.iter().position(|t| t.id == id) {
                        self.tag_items.remove(pos);
                        self.particles.emit_rect(rect.x, rect.y, rect.w, rect.h, col.r, col.g, col.b);
                        self.reflow_tags();
                        self.toast = "标签已化粒子飘散，后续标签平滑前移".to_string();
                    }
                }
                Action::SplitNewToken(_btn_rect) => {
                    if self.tag_items.len() < 7 {
                        let id = self.next_tag_id;
                        self.next_tag_id += 1;
                        let col = ACCENT_PRESETS[(id as usize) % ACCENT_PRESETS.len()].1;
                        let start_x = self.add_btn_x_spring.value;
                        let mut scale = SpringValue::bouncy(0.35);
                        scale.set_target(1.0);
                        self.tag_items.push(AnimatedToken {
                            id,
                            label: String::new(),
                            color: col,
                            x_spring: SpringValue::snappy(start_x),
                            scale_spring: scale,
                            renaming: true,
                        });
                        self.rename_field.clear();
                        self.rename_field.insert_str("新标签");
                        self.rename_field.select_all();
                        self.rename_field.set_focused(true);
                        self.reflow_tags();
                        self.toast = "按钮分裂新建标签：输入名称后按 Enter 确认".to_string();
                    }
                }
                Action::SelectListRow(i) => {
                    self.list_selected = i;
                    self.list_indicator.set_target(i as f32 * 38.0, 34.0);
                }
                Action::ToggleDisclosure => {
                    self.disclosure_open = !self.disclosure_open;
                    self.disclosure_spring.set_target(if self.disclosure_open { 1.0 } else { 0.0 });
                }
                Action::ClickBreadcrumb(i, rel_x, w) => {
                    self.breadcrumb_active = i;
                    self.crumb_indicator.set_target(rel_x, w);
                }
                Action::MediaDemo(stop)=>{
                    if stop{self.media_demo=Default::default();}
                    else{self.media_demo.progress(self.media_demo.mode==luma_ui::media_transport::Mode::Playing,self.media_demo.position,185000);}
                }
                Action::SetProgress(v) => {
                    let c = v.clamp(0.0, 1.0);
                    self.demo_slider_val = c;
                    self.slider_springs[SliderKind::DemoSlider.index()].set_target(c);
                    self.demo_progress_spring.set_target(c);
                }
                Action::OpenSheet => {
                    self.sheet_open = true;
                    self.sheet_spring.set_target(1.0);
                }
                Action::CloseSheet => {
                    self.sheet_open = false;
                    self.sheet_spring.set_target(0.0);
                }
                Action::AppPopover(anchor) => {
                    self.hover_deck.set_hovered(None);
                    self.popover.open(anchor, PopoverContent {
                        title: "Luma UI Studio".into(),
                        subtitle: "已安装应用示例".into(),
                        rows: vec![("版本".into(), env!("CARGO_PKG_VERSION").into()), ("发布者".into(), "Luma".into())],
                        primary: Some("查看详情".into()),
                        secondary: Some("收起".into()),
                        ..Default::default()
                    });
                }
                Action::TogglePopover => {
                    self.hover_deck.set_hovered(None);
                    self.popover.open(self.popover_btn_rect, PopoverContent {
                        title: "原地展开 Popover".into(),
                        subtitle: "点外部或按 Esc 收起，Tab 键切换操作。".into(),
                        rows: vec![("应用".into(), "Luma UI Studio".into()), ("版本".into(), env!("CARGO_PKG_VERSION").into())],
                        primary: Some("查看详情".into()),
                        secondary: Some("收起".into()),
                        ..Default::default()
                    });
                }
                Action::OpenStandaloneProps => {
                    open_standalone_props_window(self.hwnd, self.tokens.clone(), self.palette().accent);
                    self.toast = "已打开独立属性浮层窗口".to_string();
                }
                Action::ControlDemo(action) => {
                    use luma_ui::control_center::ControlCenterAction as A;
                    match action {
                        A::CcGridTile(i) | A::CcTileArrow(i) => self.cc_tiles[i] = !self.cc_tiles[i],
                        A::ToggleVolumeMute => self.cc_muted = !self.cc_muted,
                        A::MediaPlayPause => self.cc_media.1 = !self.cc_media.1,
                        A::MediaPrev => self.cc_media.0 = (self.cc_media.0+2)%3,
                        A::MediaNext => self.cc_media.0 = (self.cc_media.0+1)%3,
                        _ => {self.toast = format!("控制中心演示 · {action:?}");}
                    }
                }
                Action::ToggleCcTile(i) => {
                    if let Some(v) = self.cc_tiles.get_mut(i) {
                        *v = !*v;
                    }
                }
                Action::FocusDockApp(i) => {
                    self.dock_active_idx = i;
                    self.toast = format!("真实 Dock 切换焦点：应用 #{}", i + 1);
                }
                Action::SelectStdTab(i) => {
                    self.demo_tab_bar.select(i);
                }
                Action::CloseStdTab(i) => {
                    self.demo_tab_bar.close_tab(i);
                }
                Action::NewStdTab => {
                    let n = self.demo_tab_bar.next_id;
                    self.demo_tab_bar.add_tab(format!("新建标签 {n}"), TabIconKind::Folder, true);
                }
                Action::SortListCol(col) => {
                    self.demo_list_view.toggle_sort(col);
                }
                Action::SelectFileListRow(i) => {
                    let ctrl = is_key_down(VK_CONTROL.0 as i32);
                    self.demo_list_view.select_row(i, ctrl);
                }
                Action::ToolbarCmd(id) => {
                    self.toast = format!("命令工具栏触发：{id}");
                }
                Action::CalendarAct(kind) => {
                    match kind {
                        CalendarHitKind::PrevMonth => self.demo_calendar.prev_month(),
                        CalendarHitKind::NextMonth => self.demo_calendar.next_month(),
                        CalendarHitKind::JumpToday => self.demo_calendar.jump_today(),
                        CalendarHitKind::SelectDay(d) => self.demo_calendar.select_day(d),
                    }
                    self.toast = format!("日期已选：{}", self.demo_calendar.formatted_selected());
                }
                Action::SwitchTreeMode(mode) => {
                    self.demo_tree_mode = mode;
                    self.demo_tree_view = if mode == 1 {
                        LumaTreeView::sample_process_tree()
                    } else {
                        LumaTreeView::sample_file_explorer()
                    };
                    self.toast = if mode == 1 { "树形视图：已切换至进程树".to_string() } else { "树形视图：已切换至目录树".to_string() };
                }
                Action::TreeClick(id, kind) => {
                    match kind {
                        TreeHitKind::Toggle => { self.demo_tree_view.toggle_expand(id); }
                        TreeHitKind::Select => {
                            self.demo_tree_view.select(id);
                            self.toast = format!("已选中树节点：{id}");
                        }
                    }
                }
                Action::ToggleBlockInk => {
                    self.demo_block_accent = !self.demo_block_accent;
                }
                Action::ToggleSplitCollapse => {
                    self.demo_split_pane.toggle_collapse();
                }
                Action::DemoRegion => self.region_demo.request(),
                Action::OpenPasteDialog => {
                    open_paste_demo(&mut self.demo_dialog);
                }
                Action::OpenReportDialog => self.show_report_sample(false),
                Action::OpenConflictDialog => {
                    self.demo_dialog.open_conflict("目标位置已有同名文件", "示例文档.txt\n替换时旧文件将备份在目标目录。", true);
                    self.demo_dialog.enable_batch_choice(Some([
                        ("2.6 MB".into(), "2026/12/26 11:35".into()),
                        ("1.8 MB".into(), "2026/12/21 09:20".into()),
                    ]));
                }
                Action::OpenDangerDialog => {
                    self.demo_dialog.open_guarded("移至回收站", "确定要删除选中的 3 个文件吗？可在回收站中随时恢复。", "移至回收站");
                }
                Action::OpenPromptDialog => {
                    self.demo_dialog.open_prompt("重命名项目", "请输入新的文件夹名称：", "输入新名称...", "LumaShell-UI-v2", "重命名");
                }
                Action::PushDemoToast(kind) => {
                    if kind == 0 {
                        self.demo_toast_stack.push("已复制 3 个文件", "已写入系统剪贴板，按 Ctrl+V 粘贴", ToastTone::Success, Some("撤销"), 5.5);
                    } else {
                        self.demo_toast_stack.push("磁盘空间偏低", "工作盘 (D:) 剩余空间不足 15%", ToastTone::Warning, Some("清理"), 6.0);
                    }
                }
                Action::PushCenterNotif(kind) => {
                    self.notif_push_seq = self.notif_push_seq.wrapping_add(1);
                    let seq = self.notif_push_seq;
                    let show_corner_toast = !self.notif_drawer_open && !self.demo_notif_center.dnd;
                    match kind {
                        0 => {
                            let samples = [
                                ("GitHub", "G", "PR #204 已合并到 main", "luma-ui: 按应用原地分组与右键菜单操作", NotifTone::Success, ToastTone::Success),
                                ("Luma 云盘", "云", "设计稿已自动同步", "Shell-Glass-v3.fig 已完成增量备份 (3.8 MB)", NotifTone::Info, ToastTone::Info),
                                ("音乐", "音", "正在播放 · 空间音频", "Hans Zimmer - Interstellar (Lossless 96kHz)", NotifTone::Info, ToastTone::Info),
                            ];
                            let (app, b, t, body, tone, ttone) = samples[seq % samples.len()];
                            self.demo_notif_center.push_notification(app, b, t, body, tone, None, None);
                            if show_corner_toast {
                                self.demo_toast_stack.push(format!("{app} · {t}"), body, ttone, None, 5.0);
                            }
                            self.toast = format!("已推送通知：{app}（点击右下角弹窗或卡片可直接打开应用）");
                        }
                        1 => {
                            let title = format!("GPU 渲染帧率尖峰告警 #{seq}");
                            let body = "检测到 Direct2D 合成队列延迟瞬时超过 16.6ms，已自动启用帧平滑。";
                            self.demo_notif_center.push_notification("系统监控", "警", &title, body, NotifTone::Urgent, None, None);
                            if show_corner_toast {
                                self.demo_toast_stack.push(format!("系统监控 · {title}"), body, ToastTone::Error, None, 5.5);
                            }
                            self.toast = "已推送紧急告警（点击右下角弹窗可直接打开系统监控）".to_string();
                        }
                        2 => {
                            let title = format!("产品设计群 · 新消息 #{seq}");
                            let body = "同应用自动归入折叠组，点击通知直接打开微信！";
                            self.demo_notif_center.push_notification("微信", "微", &title, body, NotifTone::Message, None, None);
                            if show_corner_toast {
                                self.demo_toast_stack.push(format!("微信 · {title}"), body, ToastTone::Success, None, 5.0);
                            }
                            self.toast = "微信已叠加新消息（点击右下角弹窗可直接打开微信）".to_string();
                        }
                        _ => {
                            self.demo_notif_center.seed_demo_notifications();
                            self.toast = "已恢复通知中心完整示例数据".to_string();
                        }
                    }
                }
                Action::ReplayNotifCenter => {
                    self.demo_notif_center.replay_entrance();
                    self.toast = "已重播通知中心瀑布流弹簧进场动效".to_string();
                }
                Action::ToggleNotifDrawer => {
                    self.notif_drawer_open = !self.notif_drawer_open;
                    self.notif_drawer_spring.set_target(if self.notif_drawer_open { 1.0 } else { 0.0 });
                    if self.notif_drawer_open {
                        self.demo_notif_center.replay_entrance();
                        self.toast = "已滑出右侧全高通知中心抽屉（点击左侧空白或 Esc 收起）".to_string();
                    } else {
                        self.toast = "已收起通知中心抽屉".to_string();
                    }
                }
                Action::TitleBarAct(btn) => {
                    match btn {
                        TitleBarButton::Minimize => {
                            self.demo_toast_stack.push("标题栏事件", "触发最小化按钮 (Minimize)", ToastTone::Info, None, 3.5);
                        }
                        TitleBarButton::MaximizeRestore => {
                            self.demo_title_bar.maximized = !self.demo_title_bar.maximized;
                            let state = if self.demo_title_bar.maximized { "最大化" } else { "还原" };
                            self.toast = format!("标题栏状态：{state}");
                        }
                        TitleBarButton::Close => {
                            self.demo_toast_stack.push("标题栏事件", "触发关闭按钮 (Close)", ToastTone::Error, None, 3.5);
                        }
                    }
                }
                Action::SwitchListSchema(mode) => {
                    if self.demo_list_mode>=2 && mode>=2 && mode!=self.demo_list_mode { self.device_fold.set(0,mode==2,true); }
                    self.demo_list_mode = mode;
                    self.demo_list_view = if mode == 1 {
                        LumaListView::sample_task_manager()
                    } else {
                        LumaListView::sample_file_manager()
                    };
                    self.toast = if mode == 1 {
                        "LumaListView 已切换为任务管理器列模式（进程/PID/CPU/内存/状态）".to_string()
                    } else if mode >= 2 {
                        "点击分组标题展开或收起设备".to_string()
                    } else {
                        "LumaListView 已切换为文件管理器列模式（名称/修改日期/类型/大小）".to_string()
                    };
                }
                Action::ToggleDockGroup => {
                    self.dock_hover.reset();
                    self.dock_group_expanded = !self.dock_group_expanded;
                    self.dock_group_presence.set_target(if self.dock_group_expanded { 1.0 } else { 0.0 });
                    self.toast = if self.dock_group_expanded {
                        "gpu_raw 真实居中展开算法：分组已展开".to_string()
                    } else {
                        "gpu_raw 真实居中展开算法：分组已收起".to_string()
                    };
                }
                Action::SetFlyoutDir(dir) => {
                    self.flyout_dir = dir;
                    let idx = self.flyout_content.min(3);
                    if self.shell_flyouts[idx].open {
                        let (w, h) = match idx {
                            0 => (372.0, luma_ui::control_center::compute_cc_desktop_layout_dip(4,1,true).1),
                            1 => (304.0, 224.0),
                            2 => (286.0, 118.0),
                            _ => (256.0, 168.0),
                        };
                        self.shell_flyouts[idx].open_at(self.flyout_anchor_rect, w, h, dir);
                    }
                    self.toast = format!("浮层展开方向：{}", dir.label());
                }
                Action::OpenShellFlyout(kind, anchor) => {
                    let idx = kind.min(3);
                    let (w, h) = match idx {
                        0 => (372.0, luma_ui::control_center::compute_cc_desktop_layout_dip(4,1,true).1),
                        1 => (304.0, 224.0),
                        2 => (286.0, 118.0),
                        _ => (256.0, 168.0),
                    };
                    if self.shell_flyouts[idx].open {
                        self.shell_flyouts[idx].close();
                    } else {
                        for (fi, fl) in self.shell_flyouts.iter_mut().enumerate() {
                            if fi != idx && fl.open {
                                fl.close();
                            }
                        }
                        self.flyout_content = idx;
                        self.flyout_anchor_rect = anchor;
                        self.shell_flyouts[idx].open_at(anchor, w, h, self.flyout_dir);
                    }
                }
                Action::CloseShellFlyout => {
                    for fl in &mut self.shell_flyouts {
                        fl.close();
                    }
                }
                Action::SelectStartApp(idx) => {
                    // Compute exact y inside grouped list (group headers are 24px, items 32px)
                    let mut acc = 0.0f32;
                    let mut cur = 0usize;
                    'outer: for (_, _, apps) in START_GROUPS {
                        acc += 24.0;
                        for _ in apps {
                            if cur == idx {
                                self.start_indicator.set_target(acc, 30.0);
                                break 'outer;
                            }
                            acc += 32.0;
                            cur += 1;
                        }
                        acc += 6.0;
                    }
                    self.toast = format!("选中开始菜单应用 #{}", idx + 1);
                }
                Action::JumpStartGroup(g_idx) => {
                    let mut y_off = 0.0f32;
                    for (gi, (_, _, apps)) in START_GROUPS.iter().enumerate() {
                        if gi == g_idx {
                            break;
                        }
                        y_off += 24.0 + apps.len() as f32 * 32.0 + 6.0;
                    }
                    self.start_scroll.scroll_by(y_off - self.start_scroll.target());
                }
                Action::ShowUnifiedMenu(x, y, mode) => {
                    let vp = RectF::new(0.0, 0.0, self.width_dip, self.height_dip);
                    self.ctx_menu_is_text = mode == 0;
                    let (title, items) = match mode {
                        0 => (
                            "文本编辑 · 一级菜单",
                            vec![
                                LumaMenuItem::action("剪切", "剪切", "Ctrl+X"),
                                LumaMenuItem::action("复制", "复制", "Ctrl+C"),
                                LumaMenuItem::action("粘贴", "粘贴", "Ctrl+V"),
                                LumaMenuItem::separator(),
                                LumaMenuItem::action("全选", "全选", "Ctrl+A"),
                            ],
                        ),
                        1 => (
                            "Luma Dock · 二级菜单",
                            vec![
                                LumaMenuItem::action("打开新窗口", "打开新窗口", "Ctrl+N"),
                                LumaMenuItem::submenu(
                                    "切换活动窗口 (3)",
                                    vec![
                                        LumaMenuItem::action("窗口 1", "luma-ui-studio — 主窗口", "").with_radio(true),
                                        LumaMenuItem::action("窗口 2", "crates/luma-ui — VS Code", ""),
                                        LumaMenuItem::action("窗口 3", "下载 — Luma Files", ""),
                                    ],
                                ),
                                LumaMenuItem::action("固定到 Dock", "固定 / 取消固定", ""),
                                LumaMenuItem::separator(),
                                LumaMenuItem::danger("退出应用", "退出全部窗口", "Alt+F4"),
                            ],
                        ),
                        2 => (
                            "文件管理器 · 三级菜单",
                            vec![
                                LumaMenuItem::action("打开", "打开", "Enter"),
                                LumaMenuItem::submenu(
                                    "打开方式",
                                    vec![
                                        LumaMenuItem::action("studio_open_with", "选择其他应用…", ""),
                                        LumaMenuItem::action("VS Code", "Visual Studio Code", ""),
                                        LumaMenuItem::action("记事本", "记事本 (Notepad)", ""),
                                        LumaMenuItem::separator(),
                                        LumaMenuItem::submenu(
                                            "更多应用",
                                            vec![
                                                LumaMenuItem::action("Hex 编辑器", "十六进制查看器", ""),
                                                LumaMenuItem::action("终端预览", "Windows Terminal", ""),
                                            ],
                                        ),
                                    ],
                                ),
                                LumaMenuItem::submenu(
                                    "发送到",
                                    vec![
                                        LumaMenuItem::action("桌面快捷方式", "桌面 (创建快捷方式)", ""),
                                        LumaMenuItem::action("压缩文件夹", "压缩 (zipped) 文件夹", ""),
                                        LumaMenuItem::action("移动磁盘", "可移动磁盘 (E:)", ""),
                                    ],
                                ),
                                LumaMenuItem::separator(),
                                LumaMenuItem::submenu("Shell 扩展", vec![
                                    LumaMenuItem::action("预览文件", "预览文件", "Space"),
                                    LumaMenuItem::action("查看历史", "查看历史", "").with_disabled(true),
                                    LumaMenuItem::separator(),
                                    LumaMenuItem::action("管理扩展", "管理右键菜单…", ""),
                                ]),
                                LumaMenuItem::action("复制路径", "复制文件路径", "Ctrl+Shift+C"),
                                LumaMenuItem::action("属性", "属性", "Alt+Enter"),
                                LumaMenuItem::danger("删除", "移至回收站", "Del"),
                            ],
                        ),
                        3 => (
                            "五级级联 · 自动防出界翻转",
                            vec![
                                LumaMenuItem::header("多级嵌套测试 (1→2→3→4→5)"),
                                LumaMenuItem::submenu(
                                    "1级 · 导出与归档",
                                    vec![
                                        LumaMenuItem::action("快速 ZIP", "快速压缩为 ZIP", "Ctrl+E"),
                                        LumaMenuItem::submenu(
                                            "2级 · 高级压缩格式",
                                            vec![
                                                LumaMenuItem::action("tar.gz", "TAR + Gzip (.tar.gz)", ""),
                                                LumaMenuItem::submenu(
                                                    "3级 · Zstandard (.zst)",
                                                    vec![
                                                        LumaMenuItem::action("zst-fast", "极速压缩 (Level 1)", ""),
                                                        LumaMenuItem::submenu(
                                                            "4级 · 极限压缩 (Level 19)",
                                                            vec![
                                                                LumaMenuItem::header("5级 · 完整性校验"),
                                                                LumaMenuItem::action("sha256", "附加 SHA-256 校验", "").with_checked(true),
                                                                LumaMenuItem::action("blake3", "附加 BLAKE3 校验", ""),
                                                                LumaMenuItem::action("split4g", "分卷 4GB 归档", ""),
                                                            ],
                                                        ),
                                                        LumaMenuItem::action("zst-store", "仅存储不压缩", ""),
                                                    ],
                                                ),
                                                LumaMenuItem::action("7z-lzma2", "7-Zip LZMA2 (.7z)", ""),
                                            ],
                                        ),
                                        LumaMenuItem::separator(),
                                        LumaMenuItem::action("加密归档", "AES-256 加密归档…", ""),
                                    ],
                                ),
                                LumaMenuItem::submenu(
                                    "1级 · 新建项目",
                                    vec![
                                        LumaMenuItem::action("新建文件夹", "文件夹", "Ctrl+Shift+N"),
                                        LumaMenuItem::submenu(
                                            "2级 · 代码模板",
                                            vec![
                                                LumaMenuItem::action("rs", "Rust 模块 (.rs)", ""),
                                                LumaMenuItem::action("toml", "Cargo 清单 (.toml)", ""),
                                                LumaMenuItem::action("md", "Markdown 文档 (.md)", ""),
                                            ],
                                        ),
                                    ],
                                ),
                                LumaMenuItem::separator(),
                                LumaMenuItem::action("刷新", "刷新视图", "F5"),
                            ],
                        ),
                        4 => (
                            "超长滚动菜单 (36 项 · 支持滚轮)",
                            vec![
                                LumaMenuItem::header("常用编码 (UTF / Unicode)"),
                                LumaMenuItem::action("UTF-8", "UTF-8 (推荐)", "").with_radio(true),
                                LumaMenuItem::action("UTF-8 BOM", "UTF-8 with BOM", ""),
                                LumaMenuItem::action("UTF-16 LE", "UTF-16 Little Endian", ""),
                                LumaMenuItem::action("UTF-16 BE", "UTF-16 Big Endian", ""),
                                LumaMenuItem::separator(),
                                LumaMenuItem::header("东亚编码 (CJK)"),
                                LumaMenuItem::action("GB18030", "简体中文 (GB18030)", ""),
                                LumaMenuItem::action("GBK", "简体中文 (GBK)", ""),
                                LumaMenuItem::action("Big5", "繁体中文 (Big5)", ""),
                                LumaMenuItem::action("Shift-JIS", "日文 (Shift-JIS)", ""),
                                LumaMenuItem::action("EUC-JP", "日文 (EUC-JP)", ""),
                                LumaMenuItem::action("ISO-2022-JP", "日文 (ISO-2022-JP)", ""),
                                LumaMenuItem::action("EUC-KR", "韩文 (EUC-KR)", ""),
                                LumaMenuItem::separator(),
                                LumaMenuItem::header("欧美与历史编码 (25 项)"),
                                LumaMenuItem::action("ASCII", "US-ASCII (7-bit)", ""),
                                LumaMenuItem::action("ISO-8859-1", "西欧 (ISO-8859-1)", ""),
                                LumaMenuItem::action("ISO-8859-2", "中欧 (ISO-8859-2)", ""),
                                LumaMenuItem::action("ISO-8859-5", "西里尔 (ISO-8859-5)", ""),
                                LumaMenuItem::action("ISO-8859-7", "希腊 (ISO-8859-7)", ""),
                                LumaMenuItem::action("ISO-8859-9", "土耳其 (ISO-8859-9)", ""),
                                LumaMenuItem::action("ISO-8859-15", "西欧含欧元 (ISO-8859-15)", ""),
                                LumaMenuItem::action("Win-1250", "Windows-1250 (中欧)", ""),
                                LumaMenuItem::action("Win-1251", "Windows-1251 (西里尔)", ""),
                                LumaMenuItem::action("Win-1252", "Windows-1252 (西欧)", ""),
                                LumaMenuItem::action("Win-1253", "Windows-1253 (希腊)", ""),
                                LumaMenuItem::action("Win-1254", "Windows-1254 (土耳其)", ""),
                                LumaMenuItem::action("Win-1255", "Windows-1255 (希伯来)", ""),
                                LumaMenuItem::action("Win-1256", "Windows-1256 (阿拉伯)", ""),
                                LumaMenuItem::action("Win-1257", "Windows-1257 (波罗的海)", ""),
                                LumaMenuItem::action("Win-1258", "Windows-1258 (越南)", ""),
                                LumaMenuItem::action("KOI8-R", "俄语 (KOI8-R)", ""),
                                LumaMenuItem::action("KOI8-U", "乌克兰语 (KOI8-U)", ""),
                                LumaMenuItem::action("MacRoman", "macOS Roman", ""),
                                LumaMenuItem::action("CP437", "DOS 英文 (CP437)", ""),
                                LumaMenuItem::action("CP850", "DOS 西欧 (CP850)", ""),
                                LumaMenuItem::action("CP866", "DOS 俄语 (CP866)", ""),
                                LumaMenuItem::action("TIS-620", "泰语 (TIS-620)", ""),
                                LumaMenuItem::action("IBM852", "IBM852", ""),
                                LumaMenuItem::action("IBM855", "IBM855", ""),
                            ],
                        ),
                        _ => (
                            "混合状态 · 勾选 / 单选 / 禁用 / 危险",
                            vec![
                                LumaMenuItem::header("排序方式 (单选)"),
                                LumaMenuItem::action("按名称", "按名称排序", "").with_radio(true),
                                LumaMenuItem::action("按日期", "按修改日期排序", ""),
                                LumaMenuItem::action("按大小", "按文件大小排序", ""),
                                LumaMenuItem::separator(),
                                LumaMenuItem::header("显示开关 (多选勾选)"),
                                LumaMenuItem::action("隐藏文件", "显示隐藏文件", "Ctrl+H").with_checked(true),
                                LumaMenuItem::action("扩展名", "显示文件扩展名", "").with_checked(true),
                                LumaMenuItem::action("预览窗格", "右侧预览窗格", "Alt+P"),
                                LumaMenuItem::separator(),
                                LumaMenuItem::action("撤销", "撤销上一步 (不可用)", "Ctrl+Z").with_disabled(true),
                                LumaMenuItem::action("粘贴快捷", "粘贴快捷方式 (不可用)", "").with_disabled(true),
                                LumaMenuItem::separator(),
                                LumaMenuItem::danger("彻底删除", "永久删除（跳过回收站）", "Shift+Del"),
                            ],
                        ),
                    };
                    self.ctx_menu.show(x, y, vp, title, items);
                }
                Action::ContextMenuCmd(cmd) => {
                    self.ctx_menu.close();
                    if let Some(i) = cmd.strip_prefix("studio_popup:").and_then(|i| i.parse::<usize>().ok()) {
                        self.execute_action(Action::SelectPopupOption(i));
                        return;
                    }
                    if cmd == "studio_open_with" {
                        self.execute_action(Action::OpenWith(false));
                        return;
                    }
                    let nc_accent = self.tokens.accent_color();
                    if let Some(rest) = cmd.strip_prefix("nc_open:") {
                        if let Ok(id) = rest.parse::<u64>() {
                            if let Some(item) = self.demo_notif_center.items.iter().find(|i| i.id == id) {
                                self.toast = format!("已直接打开应用「{}」→ {}", item.app, item.title);
                            }
                        }
                        return;
                    }
                    if let Some(app) = cmd.strip_prefix("nc_toggle_group:") {
                        let exp = self.demo_notif_center.toggle_group(app);
                        self.toast = if exp {
                            format!("已原地展开「{app}」应用分组")
                        } else {
                            format!("已折叠「{app}」应用分组")
                        };
                        return;
                    }
                    if let Some(rest) = cmd.strip_prefix("nc_copy:") {
                        if let Ok(id) = rest.parse::<u64>() {
                            if let Some(item) = self.demo_notif_center.items.iter().find(|i| i.id == id) {
                                let text = format!("[{}] {} — {}", item.app, item.title, item.body);
                                clipboard_set_text(self.hwnd, &text);
                                self.toast = format!("已复制「{}」通知内容到剪贴板", item.app);
                            }
                        }
                        return;
                    }
                    if let Some(rest) = cmd.strip_prefix("nc_dismiss:") {
                        if let Ok(id) = rest.parse::<u64>() {
                            if let Some(app) = self.demo_notif_center.dismiss(id, nc_accent) {
                                self.toast = format!("已清除来自「{app}」的通知");
                            }
                        }
                        return;
                    }
                    if let Some(app) = cmd.strip_prefix("nc_clear_group:") {
                        let n = self.demo_notif_center.dismiss_group(app);
                        self.toast = format!("已清空「{app}」全部 {n} 条通知");
                        return;
                    }
                    match cmd.as_str() {
                        "剪切" => {
                            let s = self.search_field.selected_text();
                            if !s.is_empty() {
                                clipboard_set_text(self.hwnd, &s);
                                self.search_field.delete_selection();
                            }
                        }
                        "复制" => {
                            let s = self.search_field.selected_text();
                            if !s.is_empty() {
                                clipboard_set_text(self.hwnd, &s);
                            }
                        }
                        "粘贴" => {
                            if let Some(s) = clipboard_get_text(self.hwnd) {
                                self.search_field.insert_str(&s);
                            }
                        }
                        "全选" => {
                            self.search_field.set_focused(true);
                            self.search_field.select_all();
                        }
                        other => {
                            self.toast = format!("右键菜单执行：{other}");
                        }
                    }
                }
            }
            self.dirty = true;
        }

        fn popover_viewport(&self) -> RectF {
            RectF::new(TUNER_W, TOP_BAR_H, self.width_dip - TUNER_W, self.height_dip - TOP_BAR_H)
        }

        fn on_popover(&mut self, event: PopoverAction) {
            match event {
                PopoverAction::Primary => self.popover.replace(PopoverContent {
                    title: "应用详情".into(),
                    subtitle: "浮层随触发位置展开，靠近窗口边缘会自动内移。".into(),
                    rows: vec![("组件".into(), "LumaPopover".into()), ("状态".into(), "已展开".into())],
                    secondary: Some("收起".into()),
                    ..Default::default()
                }),
                PopoverAction::Secondary => self.popover.close(),
                PopoverAction::Close => {}
            }
        }

        fn hit_overlay_panel(&self, x: f32, y: f32) -> Option<(RectF, f32)> {
            self.overlay_panel_rects.iter().rev().copied().find(|(r, _)| r.contains(x, y))
        }

        fn is_point_in_overlay(&self, x: f32, y: f32) -> bool {
            self.hit_overlay_panel(x, y).is_some()
        }

        fn has_any_overlay(&self) -> bool {
            self.sheet_open
                || self.popover.visible()
                || self.ctx_menu.open
                || self.shell_flyouts.iter().any(|f| f.open)
        }

        fn handle_notif_event(&mut self, ev: NotifEvent) {
            match ev {
                NotifEvent::Action { index, .. } => self.toast = format!("已选择通知操作 {}", index + 1),
                NotifEvent::None => {}
                NotifEvent::Opened { app, title, .. } => {
                    self.toast = format!("已直接打开应用「{app}」→ {title}");
                }
                NotifEvent::Dismissed { app, .. } => {
                    self.toast = format!("已消除来自 {app} 的通知");
                }
                NotifEvent::ClearedAll(n) => {
                    self.toast = format!("已瀑布流清空 {n} 条通知");
                }
                NotifEvent::DndToggled(on) => {
                    self.toast = if on { "已开启勿扰模式（新消息不再弹出右下角弹窗）".to_string() } else { "已关闭勿扰模式".to_string() };
                }
                NotifEvent::ClearedGroup { app, count } => {
                    self.toast = format!("已清空「{app}」全部 {count} 条通知");
                }
                NotifEvent::GroupToggled { app, expanded } => {
                    self.toast = if expanded {
                        format!("已原地展开「{app}」应用分组")
                    } else {
                        format!("已折叠「{app}」应用分组")
                    };
                }
            }
        }

        fn sample_dock(&mut self, x: f32, y: f32, time_ms: u32) {
            if !self.dock_pill_rect.contains(x, y) || self.is_point_in_overlay(x, y)
                || self.sheet_open || self.ctx_menu.open || self.popover.visible()
                || self.demo_dialog.is_visible() || self.terminal_demo.panel.is_some() || self.notif_drawer_open
            {
                self.dock_hover.leave();
                return;
            }
            let mut centers = Vec::with_capacity(6);
            let mut hit = None;
            for region in &self.hits {
                if matches!(&region.action, Action::FocusDockApp(_)) {
                    let i = centers.len();
                    if region.rect.contains(x, y) && hit.is_none() { hit = Some(i); }
                    centers.push((i, region.rect.x + region.rect.w * 0.5));
                }
            }
            self.dock_hover.sample(
                luma_ui::dock_hover::Sample { x, y, time_ms, hit },
                centers.len(),
                luma_ui::current_motion_budget().allows_physics_transform,
                || centers,
            );
        }

        fn hit_test(&self, x: f32, y: f32) -> Option<usize> {
            if self.has_any_overlay() {
                for (i, h) in self.hits.iter().enumerate().rev() {
                    if h.overlay && h.rect.contains(x, y) {
                        return Some(i);
                    }
                }
                // Strictly block click-through whenever pointer is inside any open overlay panel
                // OR when a modal/popover/context-menu backdrop is active.
                if self.is_point_in_overlay(x, y)
                    || self.sheet_open
                    || self.ctx_menu.open
                    || self.popover.visible()
                {
                    return None;
                }
            }
            for (i, h) in self.hits.iter().enumerate().rev() {
                if !h.overlay && h.rect.contains(x, y) {
                    return Some(i);
                }
            }
            None
        }

        fn slider_hit_test(&self, x: f32, y: f32) -> Option<SliderRegion> {
            if self.shell_flyouts[0].open && !self.sheet_open && !self.ctx_menu.open && !self.popover.visible() {
                if let Some(sr) = self.sliders.iter().rev().find(|s| matches!(s.id, 19610|19611) && s.rect.contains(x,y)) {
                    return Some(*sr);
                }
            }
            if self.is_point_in_overlay(x, y) || self.sheet_open || self.ctx_menu.open || self.popover.visible() {
                return None;
            }
            for s in self.sliders.iter().rev() {
                let expanded = if matches!(s.kind, SliderKind::PanelVolume(_)) {
                    s.rect
                } else {
                    RectF::new(s.rect.x - 8.0, s.rect.y - 6.0, s.rect.w + 16.0, s.rect.h + 12.0)
                };
                if expanded.contains(x, y) {
                    return Some(*s);
                }
            }
            None
        }

        fn render(&mut self) {
            self.dirty = false;
            let palette = self.palette();
            let Some(mut canvas) = self.canvas.take() else {
                return;
            };
            canvas.set_reveal(self.cursor_pos, self.tokens.reveal_radius, self.tokens.reveal_intensity);
            canvas.begin_draw(palette.window_bg);

            if let Some(panel) = &self.terminal_demo.panel {
                panel.draw(&canvas, &palette);
                let _ = canvas.end_draw();
                self.canvas = Some(canvas);
                return;
            }

            // 仅在重绘画廊时替换上一帧的命中表。
            self.hits.clear();
            self.card_rects.clear();
            self.overlay_panel_rects.clear();
            self.ripple_bounds_map.clear();
            self.sliders.clear();

            let radius = self.tokens.radius;
            let btn_radius = (radius - 2.0).max(2.0);
            let ripple_scale = luma_ui::click_feedback::strength_scale(self.tokens.ripple_strength);

            // Base-layer click ripple (only on window background)
            canvas.draw_ripples_for_layer(&self.ripples, RippleLayer::Base, &palette, ripple_scale);

            // ================= LEFT LIVE TUNER =================
            canvas.fill_rect(RectF::new(0.0, 0.0, TUNER_W, self.height_dip), palette.sidebar_bg);
            canvas.fill_rect(RectF::new(TUNER_W - 1.0, 0.0, 1.0, self.height_dip), palette.divider);

            let lx = 16.0;
            let lw = TUNER_W - 32.0;
            let mut ly = 16.0;

            canvas.draw_text("luma-ui Studio", RectF::new(lx, ly, lw, 26.0), TextStyle::Title, palette.text_primary);
            ly += 27.0;
            canvas.draw_text("统一组件库 · 动效与交互微调台", RectF::new(lx, ly, lw, 16.0), TextStyle::Caption, palette.text_muted);
            ly += 24.0;

            let half_w = (lw - 8.0) * 0.5;
            for (i, (label, is_dark)) in [("深色 Mica", true), ("浅色 Mica", false)].into_iter().enumerate() {
                let id = 10 + i as u32;
                let r = RectF::new(lx + i as f32 * (half_w + 8.0), ly, half_w, 28.0);
                let tone = if self.tokens.dark_mode == is_dark { ButtonTone::Primary } else { ButtonTone::Secondary };
                canvas.draw_button_rounded(r, btn_radius, label, tone, &palette, self.hover_deck.hover_amount(id), self.hover_deck.press_amount(id), 1.0);
                self.hits.push(HitRegion { id, rect: r, action: Action::SetDark(is_dark), overlay: false });
            }
            ly += 36.0;

            let third_w = (lw - 12.0) / 3.0;
            for (i, (label, lvl)) in [("完整", 2u8), ("精简", 1u8), ("关闭", 0u8)].into_iter().enumerate() {
                let id = 20 + i as u32;
                let r = RectF::new(lx + i as f32 * (third_w + 6.0), ly, third_w, 26.0);
                let tone = if self.tokens.motion_level == lvl { ButtonTone::Primary } else { ButtonTone::Secondary };
                canvas.draw_button_rounded(r, btn_radius, label, tone, &palette, self.hover_deck.hover_amount(id), self.hover_deck.press_amount(id), 1.0);
                self.hits.push(HitRegion { id, rect: r, action: Action::SetMotion(lvl), overlay: false });
            }
            ly += 34.0;

            let id=61_000;
            let rect=RectF::new(lx,ly,lw,32.);
            canvas.draw_button(rect,&format!("调色板   #{:06X}",luma_ui::color_picker::rgb(self.tokens.accent_color())),ButtonTone::Tinted,&palette,self.hover_deck.hover_amount(id),self.hover_deck.press_amount(id),1.);
            self.hits.push(HitRegion{id,rect,action:Action::PickAccent,overlay:false});
            ly+=42.;

            let tuner_sliders: [(u32, SliderKind, &str, f32, String); 6] = [
                (40, SliderKind::Stiffness, "弹簧刚度 Stiffness", (self.tokens.stiffness - 120.0) / 480.0, format!("{:.0}", self.tokens.stiffness)),
                (41, SliderKind::Damping, "弹簧阻尼 Damping", (self.tokens.damping - 10.0) / 40.0, format!("{:.0}", self.tokens.damping)),
                (42, SliderKind::Radius, "卡片圆角 Radius", (self.tokens.radius - 2.0) / 16.0, format!("{:.0}px", self.tokens.radius)),
                (43, SliderKind::RevealRadius, "辉光半径 Reveal", (self.tokens.reveal_radius - 50.0) / 190.0, format!("{:.0}px", self.tokens.reveal_radius)),
                (44, SliderKind::RevealIntensity, "边缘辉光强度", self.tokens.reveal_intensity / 1.2, format!("{:.0}%", self.tokens.reveal_intensity * 100.0)),
                (45, SliderKind::Ripple, "淡白涟漪强度", self.tokens.ripple_strength / 0.45, format!("{:.0}%", self.tokens.ripple_strength * 100.0)),
            ];
            for (id, kind, label, norm, val_str) in tuner_sliders {
                canvas.draw_text(label, RectF::new(lx, ly, lw - 52.0, 16.0), TextStyle::Caption, palette.text_secondary);
                canvas.draw_text(&val_str, RectF::new(lx + lw - 48.0, ly, 48.0, 16.0), TextStyle::BodyBold, palette.accent);
                ly += 17.0;
                let sr = RectF::new(lx, ly, lw, 20.0);
                let _ = norm;
                let disp_v = self.slider_springs[kind.index()].value.clamp(0.0, 1.0);
                let dragging = self.dragging_slider.map(|(k, _, _, _)| k == kind).unwrap_or(false);
                canvas.draw_slider(sr, disp_v, &palette, self.hover_deck.hover_amount(id), dragging, 1.0);
                self.sliders.push(SliderRegion { id, rect: sr, kind });
                ly += 26.0;
            }

            ly += 2.0;
            canvas.draw_text("点击反馈效果（实时切换对比）", RectF::new(lx, ly, lw, 16.0), TextStyle::Caption, palette.text_secondary);
            ly += 18.0;
            let ce_w = (lw - 6.0) * 0.5;
            for (ci, style) in ClickEffectStyle::ALL.into_iter().enumerate() {
                let id = 52 + ci as u32;
                let r = RectF::new(lx + (ci % 2) as f32 * (ce_w + 6.0), ly + (ci / 2) as f32 * 28.0, ce_w, 24.0);
                let tone = if self.ripples.style == style { ButtonTone::Primary } else { ButtonTone::Secondary };
                canvas.draw_button_rounded(r, 6.0, style.label(), tone, &palette, self.hover_deck.hover_amount(id), self.hover_deck.press_amount(id), 1.0);
                self.hits.push(HitRegion { id, rect: r, action: Action::SetClickEffect(style), overlay: false });
            }
            ly += 60.0;
            let replay_r = RectF::new(lx, ly, lw, 32.0);
            canvas.draw_button_rounded(replay_r, btn_radius, "重播整页进场动效", ButtonTone::Primary, &palette, self.hover_deck.hover_amount(50), self.hover_deck.press_amount(50), 1.0);
            self.hits.push(HitRegion { id: 50, rect: replay_r, action: Action::ReplayEntrance, overlay: false });
            ly += 38.0;

            let exp_r = RectF::new(lx, ly, half_w, 30.0);
            canvas.draw_button_rounded(exp_r, btn_radius, "导出 JSON", ButtonTone::Secondary, &palette, self.hover_deck.hover_amount(51), self.hover_deck.press_amount(51), 1.0);
            self.hits.push(HitRegion { id: 51, rect: exp_r, action: Action::ExportTokens, overlay: false });

            let rst_r = RectF::new(lx + half_w + 8.0, ly, half_w, 30.0);
            canvas.draw_button_rounded(rst_r, btn_radius, "恢复默认", ButtonTone::Danger, &palette, self.hover_deck.hover_amount(52), self.hover_deck.press_amount(52), 1.0);
            self.hits.push(HitRegion { id: 52, rect: rst_r, action: Action::ResetDefaults, overlay: false });

            if !self.toast.is_empty() {
                let tr = RectF::new(lx, self.height_dip - 38.0, lw, 26.0);
                canvas.fill_rounded(tr, 6.0, palette.accent_soft);
                canvas.draw_text_centered(&self.toast, tr, TextStyle::Badge, palette.accent);
            }

            // ================= TOP CATEGORY BAR =================
            let gx = TUNER_W + 24.0;
            let gw = (self.width_dip - TUNER_W - 48.0).max(520.0);
            canvas.fill_rect(RectF::new(TUNER_W, 0.0, self.width_dip - TUNER_W, TOP_BAR_H), palette.window_bg);
            canvas.fill_rect(RectF::new(TUNER_W, TOP_BAR_H - 1.0, self.width_dip - TUNER_W, 1.0), palette.divider);

            let cat_width = (self.width_dip - gx - 24.0).clamp(392.0, 760.0);
            let cat_rect = RectF::new(gx, 10.0, cat_width, 36.0);
            let cat_rects = canvas.draw_segmented_control(
                cat_rect,
                btn_radius,
                &CATEGORY_TABS,
                self.active_cat,
                &self.cat_indicator,
                &palette,
                1.0,
            );
            for (i, r) in cat_rects.into_iter().enumerate() {
                self.hits.push(HitRegion { id: 60 + i as u32, rect: r, action: Action::SelectCategory(i), overlay: false });
            }

            // ================= SCROLLABLE GALLERY VIEWPORT =================
            let viewport = RectF::new(TUNER_W, TOP_BAR_H, self.width_dip - TUNER_W, self.height_dip - TOP_BAR_H);
            canvas.push_clip(viewport);

            let page_alpha = self.page_transition.opacity();
            let page_dy = self.page_transition.offset_y();
            let wave = StaggerWave::new(page_alpha);
            let scroll_y = self.scroll.offset();
            let mut y = TOP_BAR_H + 18.0 + page_dy - scroll_y;
            let mut sec_idx = 0usize;

            let show_actions = self.active_cat == 0 || self.active_cat == 1;
            let show_inputs = self.active_cat == 0 || self.active_cat == 2;
            let show_nav = self.active_cat == 0 || self.active_cat == 3;
            let show_status = self.active_cat == 0 || self.active_cat == 4;
            let show_shell = self.active_cat == 0 || self.active_cat == 5;
            if !show_shell {
                self.demo_side_nav_rect = RectF::default();
                self.dock_hover.reset();
                self.dock_pill_rect = RectF::default();
            }

            let draw_mid_card = |canvas: &LumaCanvas, card_rects: &mut Vec<RectF>, r: RectF, alpha: f32, ripples: &RipplePool| {
                canvas.draw_card_rounded(r, radius, &palette, 0.0, 0.0, alpha);
                // Mid-layer ripples render strictly clipped inside the rounded card, UNDERNEATH upper-layer controls!
                canvas.draw_ripples_for_card(ripples, r, &palette, ripple_scale);
                card_rects.push(r);
            };

            // ---- GROUP 1: ACTIONS & MENUS ----
            if show_actions {
                let (a, dy) = wave.item_transform(sec_idx);
                sec_idx += 1;
                canvas.draw_text("操作与菜单 · 三层裁切淡白涟漪、边缘辉光按钮与动画下拉菜单", RectF::new(gx, y + dy, gw, 22.0), TextStyle::Heading, palette.text_primary.mul_alpha(a));
                y += 28.0;

                let card = RectF::new(gx, y + dy, gw, 170.0);
                draw_mid_card(&canvas, &mut self.card_rects, card, a, &self.ripples);

                let tones = [
                    ("Primary 主按钮", ButtonTone::Primary),
                    ("Secondary 次按钮", ButtonTone::Secondary),
                    ("Tinted 着色", ButtonTone::Tinted),
                    ("Danger 危险", ButtonTone::Danger),
                    ("Ghost 幽灵", ButtonTone::Ghost),
                ];
                let bw = (card.w - 32.0 - 40.0) / 5.0;
                for (i, (label, tone)) in tones.into_iter().enumerate() {
                    let id = 200 + i as u32;
                    let r = RectF::new(card.x + 16.0 + i as f32 * (bw + 10.0), card.y + 16.0, bw, 36.0);
                    canvas.draw_button_rounded(r, btn_radius, label, tone, &palette, self.hover_deck.hover_amount(id), self.hover_deck.press_amount(id), a);
                    self.hits.push(HitRegion { id, rect: r, action: Action::DemoButtonClick(label), overlay: false });
                }

                let popup_r = RectF::new(card.x + 16.0, card.y + 68.0, 260.0, 36.0);
                self.popup_btn_rect = popup_r;
                canvas.draw_popup_button_progress(
                    popup_r, btn_radius, POPUP_OPTIONS[self.popup_selected], self.ctx_menu.dropdown_progress(220),
                    &palette, self.hover_deck.hover_amount(220), self.hover_deck.press_amount(220), a,
                );
                self.hits.push(HitRegion { id: 220, rect: popup_r, action: Action::TogglePopupMenu, overlay: false });

                let tool_x = popup_r.right() + 12.0;
                let menu_demos: [(&str, u8, f32); 5] = [
                    ("一级菜单", 0, 82.0),
                    ("三级菜单", 2, 82.0),
                    ("五级级联", 3, 86.0),
                    ("超长36项", 4, 88.0),
                    ("勾选/禁用", 5, 92.0),
                ];
                let mut mx_acc = tool_x;
                for (i, (t, mode, w)) in menu_demos.into_iter().enumerate() {
                    let id = 230 + i as u32;
                    let r = RectF::new(mx_acc, card.y + 68.0, w, 36.0);
                    if r.right() <= card.right() - 10.0 {
                        canvas.draw_button_rounded(r, 18.0, t, ButtonTone::Tinted, &palette, self.hover_deck.hover_amount(id), self.hover_deck.press_amount(id), a);
                        self.hits.push(HitRegion {
                            id,
                            rect: r,
                            action: Action::ShowUnifiedMenu(r.x, r.bottom() + 6.0, mode),
                            overlay: false,
                        });
                    }
                    mx_acc += w + 8.0;
                }
                for (i, title) in ["打开方式…", "无历史记录"].iter().enumerate() {
                    let id = 236 + i as u32;
                    let r = RectF::new(card.x + 16. + i as f32 * 136., card.y + 118., 124., 34.);
                    canvas.draw_button(r, title, if i == 0 { ButtonTone::Tinted } else { ButtonTone::Secondary },
                        &palette, self.hover_deck.hover_amount(id), self.hover_deck.press_amount(id), a);
                    self.hits.push(HitRegion { id, rect: r, action: Action::OpenWith(i == 1), overlay: false });
                }
                if card.w > 510. {
                    canvas.draw_text("项目说明.txt · 模拟应用，仅本次演示有效",
                        RectF::new(card.x + 294., card.y + 118., card.w - 310., 34.),
                        TextStyle::Caption, palette.text_secondary.mul_alpha(a));
                }
                y += 184.0;

                // Spring Sandbox
                let (a2, dy2) = wave.item_transform(sec_idx);
                sec_idx += 1;
                let sb = RectF::new(gx, y + dy2, gw, 118.0);
                draw_mid_card(&canvas, &mut self.card_rects, sb, a2, &self.ripples);
                let pill_rects = canvas.draw_segmented_control(
                    RectF::new(sb.x + 16.0, sb.y + 14.0, sb.w - 32.0, 38.0),
                    btn_radius,
                    &["停靠点 A", "停靠点 B", "停靠点 C", "停靠点 D"],
                    self.pill_stop,
                    &self.pill_indicator,
                    &palette,
                    a2,
                );
                for (i, r) in pill_rects.into_iter().enumerate() {
                    self.hits.push(HitRegion { id: 250 + i as u32, rect: r, action: Action::SelectPillStop(i), overlay: false });
                }
                let bbtn = RectF::new(sb.x + 16.0, sb.y + 66.0, 114.0, 36.0);
                canvas.draw_button_rounded(bbtn, btn_radius, "点击弹射", ButtonTone::Tinted, &palette, self.hover_deck.hover_amount(260), self.hover_deck.press_amount(260), a2);
                self.hits.push(HitRegion { id: 260, rect: bbtn, action: Action::BounceBall, overlay: false });
                let rail = RectF::new(sb.x + 146.0, sb.y + 82.0, sb.w - 178.0, 4.0);
                canvas.fill_rounded(rail, 2.0, palette.toggle_off_track.mul_alpha(a2));
                let bx = rail.x + self.ball_spring.value * rail.w;
                let bst = (self.ball_spring.velocity.abs() * 2.4).min(12.0);
                canvas.fill_rounded(RectF::new(bx - 12.0 - bst * 0.5, sb.y + 72.0, 24.0 + bst, 24.0), 12.0, palette.accent.mul_alpha(a2));
                y += 134.0;
            }

            // ---- GROUP 2: SELECTION & INPUT ----
            if show_inputs {
                let (a, dy) = wave.item_transform(sec_idx);
                sec_idx += 1;
                canvas.draw_text("选择与输入 · 弹簧开关、滚轮步进器、原生搜索框（光标/选区/右键）与粒子标签", RectF::new(gx, y + dy, gw, 22.0), TextStyle::Heading, palette.text_primary.mul_alpha(a));
                y += 28.0;

                let seg_card = RectF::new(gx, y + dy, gw, 62.0);
                draw_mid_card(&canvas, &mut self.card_rects, seg_card, a, &self.ripples);
                let seg_rects = canvas.draw_segmented_control(
                    RectF::new(seg_card.x + 14.0, seg_card.y + 12.0, seg_card.w - 28.0, 38.0),
                    btn_radius,
                    &["图标视图", "列表视图", "分栏视图", "双栏画廊"],
                    self.demo_segment,
                    &self.seg_indicator,
                    &palette,
                    a,
                );
                for (i, r) in seg_rects.into_iter().enumerate() {
                    self.hits.push(HitRegion { id: 300 + i as u32, rect: r, action: Action::SelectSegment(i), overlay: false });
                }
                y += 74.0;

                let half = (gw - 12.0) * 0.5;
                let left_box = RectF::new(gx, y + dy, half, 174.0);
                let right_box = RectF::new(gx + half + 12.0, y + dy, half, 174.0);
                draw_mid_card(&canvas, &mut self.card_rects, left_box, a, &self.ripples);
                draw_mid_card(&canvas, &mut self.card_rects, right_box, a, &self.ripples);

                for (i, lbl) in ["启用硬件加速合成", "自动隐藏任务栏", "半选态示例 (Indeterminate)"].into_iter().enumerate() {
                    let id = 320 + i as u32;
                    let r = RectF::new(left_box.x + 16.0, left_box.y + 14.0 + i as f32 * 28.0, left_box.w - 32.0, 24.0);
                    let (prog, _) = self.hover_deck.toggle_state(id, self.demo_checks[i]);
                    canvas.draw_checkbox(r, lbl, prog, i == 2 && self.demo_checks[i], &palette, self.hover_deck.hover_amount(id), a);
                    self.hits.push(HitRegion { id, rect: r, action: Action::ToggleCheckbox(i), overlay: false });
                    self.ripple_bounds_map.insert(id, (RectF::new(r.x, r.y + (r.h - 19.0) * 0.5, 19.0, 19.0), 5.0));
                }
                let rw = (left_box.w - 32.0) / 3.0;
                for (i, lbl) in ["优先性能", "均衡", "极致节能"].into_iter().enumerate() {
                    let id = 330 + i as u32;
                    let r = RectF::new(left_box.x + 16.0 + i as f32 * rw, left_box.y + 116.0, rw - 6.0, 26.0);
                    let (prog, _) = self.hover_deck.toggle_state(id, self.demo_radio == i);
                    canvas.draw_radio(r, lbl, prog, &palette, self.hover_deck.hover_amount(id), a);
                    self.hits.push(HitRegion { id, rect: r, action: Action::SelectRadio(i), overlay: false });
                    self.ripple_bounds_map.insert(id, (RectF::new(r.x, r.y + (r.h - 19.0) * 0.5, 19.0, 19.0), 9.5));
                }

                // Toggles with true live spring overshoot!
                for (i, lbl) in ["Q 弹弹簧开关 A（联动刚度/阻尼）", "Q 弹弹簧开关 B（拇指拉伸）"].into_iter().enumerate() {
                    let id = 340 + i as u32;
                    let r = RectF::new(right_box.x + 16.0, right_box.y + 16.0 + i as f32 * 44.0, right_box.w - 32.0, 34.0);
                    let (tv, ts) = self.hover_deck.toggle_state_raw(id, self.demo_toggles[i]);
                    canvas.draw_text(lbl, RectF::new(r.x, r.y + 7.0, r.w - 56.0, 20.0), TextStyle::Body, palette.text_primary.mul_alpha(a));
                    let toggle_r = RectF::new(r.right() - 44.0, r.y + 5.0, 44.0, 24.0);
                    canvas.draw_toggle(toggle_r, &palette, tv, ts, self.hover_deck.hover_amount(id), a);
                    self.hits.push(HitRegion { id, rect: r, action: Action::ToggleDemo(i), overlay: false });
                    self.ripple_bounds_map.insert(id, (toggle_r, toggle_r.h * 0.5));
                }

                // Stepper with mouse wheel support!
                canvas.draw_text("步进器（悬停支持滚轮调值）", RectF::new(right_box.x + 16.0, right_box.y + 118.0, right_box.w - 150.0, 20.0), TextStyle::Body, palette.text_primary.mul_alpha(a));
                let pulse_dy = self.stepper_pulse.value * -2.2;
                let step_r = RectF::new(right_box.right() - 134.0, right_box.y + 112.0 + pulse_dy, 118.0, 34.0);
                self.stepper_rect = step_r;
                let (m_r, p_r) = canvas.draw_stepper(step_r, btn_radius, &self.stepper_val.to_string(), &palette, self.hover_deck.hover_amount(350), self.hover_deck.hover_amount(351), a);
                self.hits.push(HitRegion { id: 350, rect: m_r, action: Action::StepDelta(-1), overlay: false });
                self.hits.push(HitRegion { id: 351, rect: p_r, action: Action::StepDelta(1), overlay: false });
                y += 188.0;

                // Full Native Search Field + Particle/Split Token Field
                let io_card = RectF::new(gx, y + dy, gw, 118.0);
                draw_mid_card(&canvas, &mut self.card_rects, io_card, a, &self.ripples);
                let search_r = RectF::new(io_card.x + 16.0, io_card.y + 14.0, io_card.w - 110.0, 36.0);
                self.search_rect = search_r;
                canvas.draw_text_field_state(
                    search_r,
                    btn_radius,
                    &self.search_field,
                    "原生搜索框（矢量图标 / 渐变光环 / 拖拽选区 / Ctrl+C/V / 右键菜单）",
                    true,
                    &palette,
                    a,
                );
                self.hits.push(HitRegion { id: 360, rect: search_r, action: Action::FocusSearch, overlay: false });
                let clr_r = RectF::new(search_r.right() + 10.0, io_card.y + 14.0, 68.0, 36.0);
                canvas.draw_button_rounded(clr_r, btn_radius, "清空", ButtonTone::Secondary, &palette, self.hover_deck.hover_amount(361), self.hover_deck.press_amount(361), a);
                self.hits.push(HitRegion { id: 361, rect: clr_r, action: Action::ClearSearch, overlay: false });

                // Animated Token Pills (smooth reflow + particle dissolve + split-create rename)
                let base_tx = io_card.x + 16.0;
                let ty = io_card.y + 66.0;
                let tags_snap = self.tag_items.clone();
                for t in tags_snap {
                    let id = 370 + t.id;
                    let text = if t.renaming { &self.rename_field.text } else { &t.label };
                    let tw = (text.chars().count().max(4) as f32 * 9.5 + 48.0).clamp(84.0, 156.0);
                    let sc = t.scale_spring.value.clamp(0.2, 1.15);
                    let h = 28.0 * sc.min(1.0);
                    let tr = RectF::new(base_tx + t.x_spring.value, ty + (28.0 - h) * 0.5, tw * sc.min(1.0), h);
                    if t.renaming {
                        self.rename_rect = tr;
                        canvas.draw_text_field_state(tr, 14.0, &self.rename_field, "名称…", false, &palette, a);
                    } else {
                        canvas.draw_token_pill(tr, &t.label, t.color, &palette, self.hover_deck.hover_amount(id), a);
                        self.hits.push(HitRegion {
                            id,
                            rect: tr,
                            action: Action::RemoveToken(t.id, tr, t.color),
                            overlay: false,
                        });
                    }
                }
                let add_r = RectF::new(base_tx + self.add_btn_x_spring.value, ty, 84.0, 28.0);
                if add_r.right() <= io_card.right() - 12.0 {
                    canvas.draw_button_rounded(add_r, 14.0, "+ 标签", ButtonTone::Tinted, &palette, self.hover_deck.hover_amount(399), self.hover_deck.press_amount(399), a);
                    self.hits.push(HitRegion { id: 399, rect: add_r, action: Action::SplitNewToken(add_r), overlay: false });
                }
                canvas.draw_particles(&self.particles);
                y += 134.0;
            }

            // ---- GROUP 3: NAVIGATION & LAYOUT ----
            if show_nav {
                let (a, dy) = wave.item_transform(sec_idx);
                sec_idx += 1;
                canvas.draw_text("导航与布局 · 渐变滑移面包屑、弹簧列表选框与矢量旋转折叠箭头", RectF::new(gx, y + dy, gw, 22.0), TextStyle::Heading, palette.text_primary.mul_alpha(a));
                y += 28.0;

                // Breadcrumbs with smooth gliding SlideIndicator!
                let bc_card = RectF::new(gx, y + dy, gw, 50.0);
                draw_mid_card(&canvas, &mut self.card_rects, bc_card, a, &self.ripples);
                let mut cx_rel = 14.0f32;
                let mut crumb_layout = Vec::new();
                for (i, c) in CRUMBS.iter().enumerate() {
                    let cw = (c.chars().count() as f32 * 9.0 + 26.0).max(58.0);
                    crumb_layout.push((i, *c, cx_rel, cw));
                    if !self.crumb_inited && i == self.breadcrumb_active {
                        self.crumb_indicator.snap(cx_rel, cw);
                        self.crumb_inited = true;
                    }
                    cx_rel += cw + 22.0;
                }
                // Gliding active blue highlight behind active breadcrumb
                let active_bc_r = RectF::new(
                    bc_card.x + self.crumb_indicator.pos.value,
                    bc_card.y + 10.0,
                    self.crumb_indicator.extent.value.max(40.0),
                    30.0,
                );
                canvas.fill_rounded(active_bc_r, 7.0, palette.accent_soft.mul_alpha(a));
                canvas.stroke_rounded(active_bc_r, 7.0, 1.0, palette.accent.with_alpha(0.45 * a));

                for (i, c, rel_x, cw) in crumb_layout {
                    let id = 400 + i as u32;
                    let r = RectF::new(bc_card.x + rel_x, bc_card.y + 10.0, cw, 30.0);
                    let h = self.hover_deck.hover_amount(id);
                    if i != self.breadcrumb_active && h > 0.01 {
                        canvas.fill_rounded(r, 7.0, palette.card_hover.with_alpha(h * 0.55 * a));
                    }
                    canvas.draw_proximity_reveal(r, 7.0, &palette, a, false);
                    let fg = if i == self.breadcrumb_active { palette.accent } else { palette.text_secondary.lerp(palette.text_primary, h) };
                    canvas.draw_text_centered(c, r, TextStyle::BodyBold, fg.mul_alpha(a));
                    self.hits.push(HitRegion { id, rect: r, action: Action::ClickBreadcrumb(i, rel_x, cw), overlay: false });
                    if i + 1 < CRUMBS.len() {
                        canvas.draw_chevron(r.right() + 11.0, r.y + r.h * 0.5, 6.0, 0.0, 1.3, palette.text_muted.mul_alpha(a));
                    }
                }
                y += 62.0;

                // Grouped List with gliding SlideIndicator + Vector Rotating Disclosure Chevron
                let half = (gw - 12.0) * 0.5;
                let list_items: [(&str, Option<&str>, bool); 6] = [
                    ("Accessibility", Some("5"), true),
                    ("Accessories", Some("5"), true),
                    ("Administrative Tools", Some("22"), true),
                    ("Adobe After Effects 2024", None, false),
                    ("Adobe Photoshop 2024", None, false),
                    ("Android Studio", Some("1"), true),
                ];
                let list_h = list_items.len() as f32 * 38.0 + 16.0;
                let list_card = RectF::new(gx, y + dy, half, list_h);
                draw_mid_card(&canvas, &mut self.card_rects, list_card, a, &self.ripples);

                // Gliding active selection pill behind list rows
                let list_stretch = self.list_indicator.stretch_bonus();
                let sel_pill = RectF::new(
                    list_card.x + 8.0,
                    list_card.y + 8.0 + self.list_indicator.pos.value - list_stretch * 0.5,
                    list_card.w - 16.0,
                    34.0 + list_stretch,
                );
                canvas.fill_rounded(sel_pill, btn_radius, palette.accent_soft.mul_alpha(a));
                canvas.fill_rounded(RectF::new(sel_pill.x + 2.0, sel_pill.y + 8.0, 3.0, sel_pill.h - 16.0), 1.5, palette.accent.mul_alpha(a));

                for (i, (title, badge, chev)) in list_items.into_iter().enumerate() {
                    let id = 420 + i as u32;
                    let rr = RectF::new(list_card.x + 8.0, list_card.y + 8.0 + i as f32 * 38.0, list_card.w - 16.0, 34.0);
                    let h = self.hover_deck.hover_amount(id);
                    // Draw row without duplicating selection bg (handled by gliding pill above)
                    if i != self.list_selected && h > 0.01 {
                        canvas.fill_rounded(rr, btn_radius, palette.card_hover.with_alpha(h * 0.55 * a));
                    }
                    canvas.draw_proximity_reveal(rr, btn_radius, &palette, a, true);
                    let fg = if i == self.list_selected { palette.accent } else { palette.text_primary };
                    canvas.draw_text(title, RectF::new(rr.x + 14.0, rr.y + 8.0, rr.w - 80.0, 20.0), if i == self.list_selected { TextStyle::BodyBold } else { TextStyle::Body }, fg.mul_alpha(a));
                    if let Some(b) = badge {
                        canvas.draw_badge(RectF::new(rr.right() - if chev { 62.0 } else { 44.0 }, rr.y + 7.0, 34.0, 20.0), b, palette.pill_bg, palette.text_secondary, a);
                    }
                    if chev {
                        canvas.draw_chevron(rr.right() - 15.0, rr.y + 17.0, 7.0, 0.0, 1.5, palette.text_muted.lerp(palette.text_primary, h).mul_alpha(a));
                    }
                    self.hits.push(HitRegion { id, rect: rr, action: Action::SelectListRow(i), overlay: false });
                }

                // Disclosure Group with smooth 0° -> 90° vector chevron rotation!
                let disc_t = self.disclosure_spring.value.clamp(0.0, 1.0);
                let disc_extra = disc_t * 124.0;
                let disc_card = RectF::new(gx + half + 12.0, y + dy, half, 54.0 + disc_extra);
                draw_mid_card(&canvas, &mut self.card_rects, disc_card, a, &self.ripples);
                let hdr_r = RectF::new(disc_card.x + 8.0, disc_card.y + 8.0, disc_card.w - 16.0, 38.0);
                let hh = self.hover_deck.hover_amount(450);
                if hh > 0.01 {
                    canvas.fill_rounded(hdr_r, btn_radius, palette.card_hover.with_alpha(hh * 0.55 * a));
                }
                canvas.draw_proximity_reveal(hdr_r, btn_radius, &palette, a, true);
                canvas.draw_chevron(
                    hdr_r.x + 16.0,
                    hdr_r.y + hdr_r.h * 0.5,
                    8.0,
                    disc_t * core::f32::consts::FRAC_PI_2,
                    1.8,
                    palette.accent.mul_alpha(a),
                );
                canvas.draw_text(
                    "高级渲染与动效细节（矢量旋转箭头）",
                    RectF::new(hdr_r.x + 32.0, hdr_r.y + 10.0, hdr_r.w - 40.0, 20.0),
                    TextStyle::BodyBold,
                    palette.text_primary.mul_alpha(a),
                );
                self.hits.push(HitRegion { id: 450, rect: hdr_r, action: Action::ToggleDisclosure, overlay: false });
                self.ripple_bounds_map.insert(450, (disc_card, radius));
                if disc_extra > 12.0 {
                    let da = disc_t * a;
                    canvas.draw_text("• 矢量 D2D1 旋转箭头：0° → 90° 平滑插值", RectF::new(disc_card.x + 20.0, disc_card.y + 58.0, disc_card.w - 36.0, 20.0), TextStyle::Body, palette.text_secondary.mul_alpha(da));
                    canvas.draw_text("• 列表选框与面包屑均采用 SlideIndicator 弹簧滑移", RectF::new(disc_card.x + 20.0, disc_card.y + 84.0, disc_card.w - 36.0, 20.0), TextStyle::Body, palette.text_secondary.mul_alpha(da));
                    canvas.draw_text("• VSync 顺滑循环，彻底消除 WM_TIMER 顿挫", RectF::new(disc_card.x + 20.0, disc_card.y + 110.0, disc_card.w - 36.0, 20.0), TextStyle::Body, palette.text_secondary.mul_alpha(da));
                }
                y += list_h.max(54.0 + disc_extra) + 16.0;

                // Unified File Manager Public Controls: Standard Tab Bar (`LumaTabBar`) + Multi-Column ListView (`LumaListView`)
                let fm_card_h = 334.0;
                let fm_card = RectF::new(gx, y + dy, gw, fm_card_h);
                draw_mid_card(&canvas, &mut self.card_rects, fm_card, a, &self.ripples);
                canvas.draw_text(
                    "共享公共控件 · 标准标签栏 (LumaTabBar) 与可配置多列列表 (LumaListView)",
                    RectF::new(fm_card.x + 14.0, fm_card.y + 10.0, fm_card.w - 312.0, 18.0),
                    TextStyle::Caption,
                    palette.text_secondary.mul_alpha(a),
                );
                let fm_mode_btn = RectF::new(fm_card.right() - 196.0, fm_card.y + 6.0, 88.0, 22.0);
                let devices_btn = RectF::new(fm_card.right() - 290., fm_card.y + 6., 88., 22.);
                canvas.draw_button_rounded(devices_btn, 6., "此电脑分栏", if self.demo_list_mode >= 2 { ButtonTone::Tinted } else { ButtonTone::Secondary }, &palette, self.hover_deck.hover_amount(457), 0., a);
                self.hits.push(HitRegion { id: 457, rect: devices_btn, action: Action::SwitchListSchema(2), overlay: false });
                let tm_mode_btn = RectF::new(fm_card.right() - 102.0, fm_card.y + 6.0, 88.0, 22.0);
                canvas.draw_button_rounded(fm_mode_btn, 6.0, "文件管理器列", if self.demo_list_mode == 0 { ButtonTone::Tinted } else { ButtonTone::Secondary }, &palette, self.hover_deck.hover_amount(458), 0.0, a);
                canvas.draw_button_rounded(tm_mode_btn, 6.0, "任务管理器列", if self.demo_list_mode == 1 { ButtonTone::Tinted } else { ButtonTone::Secondary }, &palette, self.hover_deck.hover_amount(459), 0.0, a);
                self.hits.push(HitRegion { id: 458, rect: fm_mode_btn, action: Action::SwitchListSchema(0), overlay: false });
                self.hits.push(HitRegion { id: 459, rect: tm_mode_btn, action: Action::SwitchListSchema(1), overlay: false });
                let tab_bar_r = RectF::new(fm_card.x + 14.0, fm_card.y + 34.0, fm_card.w - 28.0, 36.0);
                // Connected content shell directly flush underneath the tab strip so the active tab fuses seamlessly into it!
                let tab_body_r = RectF::new(fm_card.x + 14.0, tab_bar_r.bottom() - 1.0, fm_card.w - 28.0, fm_card_h - 82.0);
                let connected_bg = palette.card_bg.lerp(palette.card_hover, 0.22).with_alpha(1.0).mul_alpha(a);
                canvas.fill_rounded(tab_body_r, 8.0, connected_bg);
                canvas.stroke_rounded(tab_body_r, 8.0, 1.0, palette.card_border_hover.mul_alpha(0.85 * a));
                let lv_r = RectF::new(tab_body_r.x + 8.0, tab_body_r.y + 8.0, tab_body_r.w - 16.0, (tab_body_r.h - 16.0).max(60.0));
                self.list_view_rect = lv_r;
                let lv_hits = if self.demo_list_mode >= 2 {
                    use luma_ui::device_grid::{DeviceGrid, Section};
                    let collapsed = self.demo_list_mode == 3;
                    let section = Section { label: "设备和驱动器", count: 2, folders: false, collapsed };
                    for (i, cell) in DeviceGrid::animated(lv_r.w,[section],|s|self.device_fold.amount(&0,!s.collapsed)).cells.into_iter().enumerate() {
                        let cell = cell.place(lv_r.x, lv_r.y, 1.);
                        let id = 4950 + i as u32;
                        cell.draw(&canvas, &palette, if i == 1 { "本地磁盘 (C:)" } else { "数据盘 (D:)" },
                            if i == 1 { "64 GB 可用 / 256 GB" } else { "8 GB 可用 / 128 GB" },
                            Some(if i == 1 { 0.75 } else { 0.9375 }), None, false,
                            self.hover_deck.hover_amount(id), self.hover_deck.press_amount(id));
                        if i == 0 {
                            self.hits.push(HitRegion { id, rect: cell.rect, action: Action::SwitchListSchema(if collapsed { 2 } else { 3 }), overlay: false });
                        }
                    }
                    vec![]
                } else {
                    canvas.draw_list_view(&mut self.demo_list_view, lv_r, &palette, self.cursor_pos, a)
                };
                // Draw tab bar AFTER the connected content shell so the active tab cleanly erases the seam and welds into tab_body_r!
                let tab_hits = canvas.draw_tab_bar(&mut self.demo_tab_bar, tab_bar_r, &palette, self.cursor_pos, a);
                for (ti, th) in tab_hits.into_iter().enumerate() {
                    let act = match th.kind {
                        TabBarHitKind::Select(idx) => Action::SelectStdTab(idx),
                        TabBarHitKind::Close(idx) => Action::CloseStdTab(idx),
                        TabBarHitKind::NewTab => Action::NewStdTab,
                    };
                    self.hits.push(HitRegion { id: 460 + ti as u32, rect: th.rect, action: act, overlay: false });
                }
                for (li, lh) in lv_hits.into_iter().enumerate() {
                    let act = match lh.kind {
                        ListViewHitKind::SortColumn(col) => Action::SortListCol(col),
                        ListViewHitKind::SelectRow(idx) => Action::SelectFileListRow(idx),
                        _ => continue,
                    };
                    self.hits.push(HitRegion { id: 490 + li as u32, rect: lh.rect, action: act, overlay: false });
                }
                y += fm_card_h + 16.0;
            }

            // ---- GROUP 4: STATUS, GAUGES & HERO-MORPH PRESENTATION ----
            if show_status {
                let (a, dy) = wave.item_transform(sec_idx);
                sec_idx += 1;
                canvas.draw_text("状态、仪表与连贯变形浮层 · Hero-Morph Popover / Modal Sheet & 独立属性窗口", RectF::new(gx, y + dy, gw, 22.0), TextStyle::Heading, palette.text_primary.mul_alpha(a));
                y += 28.0;

                let g_card = RectF::new(gx, y + dy, gw, 126.0);
                draw_mid_card(&canvas, &mut self.card_rects, g_card, a, &self.ripples);
                let pct = self.demo_progress_spring.value.clamp(0.0, 1.0);
                canvas.draw_gauge_ring(g_card.x + 62.0, g_card.y + 63.0, 37.0, 6.0, pct, &format!("{:.0}%", pct * 100.0), &palette, a);
                canvas.draw_gauge_ring(g_card.x + 164.0, g_card.y + 63.0, 37.0, 6.0, (pct * 0.72 + 0.18).min(1.0), "CPU", &palette, a);
                let rx = g_card.x + 228.0;
                let rw = (g_card.right() - rx - 18.0).max(160.0);
                let demo_sr = RectF::new(rx, g_card.y + 18.0, rw, 22.0);
                let d_drag = self.dragging_slider.map(|(k, _, _, _)| k == SliderKind::DemoSlider).unwrap_or(false);
                let d_disp = self.slider_springs[SliderKind::DemoSlider.index()].value.clamp(0.0, 1.0);
                canvas.draw_slider(demo_sr, d_disp, &palette, self.hover_deck.hover_amount(500), d_drag, a);
                self.sliders.push(SliderRegion { id: 500, rect: demo_sr, kind: SliderKind::DemoSlider });
                canvas.draw_progress(RectF::new(rx, g_card.y + 52.0, rw, 8.0), pct, &palette, a);
                for (i, (lbl, v)) in [("25%", 0.25f32), ("60%", 0.60), ("90%", 0.90), ("100%", 1.0)].into_iter().enumerate() {
                    let id = 510 + i as u32;
                    let br = RectF::new(rx + i as f32 * 72.0, g_card.y + 74.0, 64.0, 28.0);
                    if br.right() <= g_card.right() - 12.0 {
                        canvas.draw_button_rounded(br, btn_radius, lbl, ButtonTone::Secondary, &palette, self.hover_deck.hover_amount(id), self.hover_deck.press_amount(id), a);
                        self.hits.push(HitRegion { id, rect: br, action: Action::SetProgress(v), overlay: false });
                    }
                }
                y += 140.0;

                let demo=RectF::new(gx,y+dy,gw,104.);
                draw_mid_card(&canvas,&mut self.card_rects,demo,a,&self.ripples);
                canvas.draw_text("媒体预览 · 模拟时间轴",RectF::new(gx+16.,demo.y+40.,166.,24.),TextStyle::Body,palette.text_primary.mul_alpha(a));
                let area=RectF::new(gx+184.,demo.y+12.,gw-204.,78.);
                if let Some(l)=luma_ui::media_transport::Layout::fit(area,self.media_demo.mode){
                    let (x,y)=self.cursor_pos.unwrap_or((-1.,-1.));
                    self.media_demo.hover(Some(l),x,y);
                    self.media_demo.draw(&canvas,l,&palette,a);
                    self.hits.push(HitRegion{id:515,rect:l.toggle,action:Action::MediaDemo(false),overlay:false});
                    if let Some(rect)=l.stop{self.hits.push(HitRegion{id:516,rect,action:Action::MediaDemo(true),overlay:false});}
                    if let Some(rect)=l.track{self.sliders.push(SliderRegion{id:517,rect,kind:SliderKind::MediaSeek});}
                }
                y+=118.;
                let half = (gw - 12.0) * 0.5;
                canvas.draw_banner(RectF::new(gx, y + dy, half, 54.0), radius, "提示 Banner (Info)", "支持 Info / Success / Warning / Danger 四种语义状态", BannerTone::Info, &palette, a);
                canvas.draw_banner(RectF::new(gx + half + 12.0, y + dy, half, 54.0), radius, "警告 Banner (Warning)", "高风险操作前可用于内联提醒或确认提示", BannerTone::Warning, &palette, a);
                y += 66.0;

                let pres_card = RectF::new(gx, y + dy, gw, 66.0);
                draw_mid_card(&canvas, &mut self.card_rects, pres_card, a, &self.ripples);
                let pop_btn = RectF::new(pres_card.x + 16.0, pres_card.y + 15.0, 178.0, 36.0);
                self.popover_btn_rect = pop_btn;
                if !self.popover.visible() {
                    canvas.draw_button_rounded(pop_btn, btn_radius, "原地展开 Popover", ButtonTone::Tinted, &palette, self.hover_deck.hover_amount(550), self.hover_deck.press_amount(550), a);
                    self.hits.push(HitRegion { id: 550, rect: pop_btn, action: Action::TogglePopover, overlay: false });
                }

                let sheet_btn = RectF::new(pop_btn.right() + 12.0, pres_card.y + 15.0, 196.0, 36.0);
                self.sheet_btn_rect = sheet_btn;
                if self.sheet_spring.value < 0.05 {
                    canvas.draw_button_rounded(sheet_btn, btn_radius, "居中变形 Modal Sheet", ButtonTone::Primary, &palette, self.hover_deck.hover_amount(551), self.hover_deck.press_amount(551), a);
                    self.hits.push(HitRegion { id: 551, rect: sheet_btn, action: Action::OpenSheet, overlay: false });
                }

                let props_btn = RectF::new(sheet_btn.right() + 12.0, pres_card.y + 15.0, 206.0, 36.0);
                canvas.draw_button_rounded(props_btn, btn_radius, "打开独立属性浮层 (独立窗)", ButtonTone::Secondary, &palette, self.hover_deck.hover_amount(552), self.hover_deck.press_amount(552), a);
                self.hits.push(HitRegion { id: 552, rect: props_btn, action: Action::OpenStandaloneProps, overlay: false });
                y += 82.0;
            }

            // ---- GROUP 5: SHELL EXCLUSIVE COMPONENTS (Unified Adaptive Flyout + 1:1 Embedded Dock + Grouped Start App Scroller + Unified Context Menu) ----
            if show_shell {
                let (a, dy) = wave.item_transform(sec_idx);
                canvas.draw_text("Shell 专属组件", RectF::new(gx, y + dy, gw, 22.0), TextStyle::Heading, palette.text_primary.mul_alpha(a));
                y += 28.0;

                {
                    let mut painter = PanelPainter {
                        hover_deck: &mut self.hover_deck,
                        seg_indicators: &mut self.panel_indicators,
                        hits: Vec::new(),
                    };
                    let volume_h = if gw < 545. { 108. } else { 56. };
                    PanelPainter::<Action>::demo_group(&canvas, &palette,
                        RectF::new(gx, y+dy, gw,112.+2.*volume_h), &[56.,112.,112.+volume_h], a);
                    for sample in [self.panel_demo.sample(self.panel_enabled), self.desktop_demo.desktop()] {
                        let row=RectF::new(gx,y+dy,gw,56.);
                        if let Some(surface)=painter.row_demo(&canvas,&palette,sample,row,false,a,&self.ripples,ripple_scale) {
                            self.card_rects.push(surface.rect);
                        }
                        y+=row.h;
                    }
                    for input in [false, true] {
                        let kind = SliderKind::PanelVolume(input);
                        let progress = self.slider_springs[kind.index()].value;
                        let dragging = self.dragging_slider.is_some_and(|(k, ..)| k == kind);
                        let sample = PanelDemo::volume(input, self.panel_muted[input as usize], progress, dragging);
                        let row = RectF::new(gx, y + dy, gw, volume_h);
                        if let Some(surface) = painter.row_demo(&canvas, &palette, sample, row, false, a, &self.ripples, ripple_scale) {
                            self.card_rects.push(surface.rect);
                        }
                        y += row.h;
                    }
                    y+=12.;
                    let phase=if luma_ui::effective_motion_level()==0 {0.8}else{(self.clock_elapsed/1.35).fract()};
                    let demo_w=if gw>=660. {gw-282.}else{gw};
                    PanelPainter::<Action>::demo_group(&canvas,&palette,RectF::new(gx,y+dy,demo_w,112.),&[56.],a);
                    for (i,widget) in [
                        PanelWidget::PendingToggle(true,phase),
                        PanelWidget::WirelessHeader{label:"附近网络",refresh:Action::ShowPanel(PanelDemo::Overview),busy:true},
                    ].into_iter().enumerate(){
                        let sample=PanelRow{id:8200+i as u32*8,title:"移动热点".into(),detail:"正在等待设备确认".into(),widget,selected:false,locate:None};
                        if let Some(surface) = painter.row_demo(&canvas, &palette, sample,RectF::new(gx,y+dy+i as f32*56.,demo_w,56.),false,a, &self.ripples, ripple_scale) {
                            self.card_rects.push(surface.rect);
                        }
                    }
                    let tray = if gw >= 660. {
                        RectF::new(gx + demo_w + 14., y + dy, 268., 144.)
                    } else {
                        y += 124.;
                        RectF::new(gx, y + dy, gw, 144.)
                    };
                    let drawer = luma_ui::tray_drag::draw_tray_demo(&canvas, &palette, tray, phase, self.cursor_pos,
                        self.pressed_id.is_some_and(|id| (38210..38215).contains(&id)));
                    if self.cursor_pos.is_some_and(|(x, y)| tray.contains(x, y)) {
                        for (i, label) in ["VPN", "充电", "打印机", "系统更新", "无图标应用"].into_iter().enumerate() {
                            if let Some(rect) = luma_ui::flat_app::clipped(drawer.cell(i), tray) {
                                self.hits.push(HitRegion { id: 38210 + i as u32, rect,
                                    action: Action::DemoButtonClick(label), overlay: false });
                            }
                        }
                    }
                    y+=159.;
                    let sample=luma_ui::control_panel::device_panel::Overview::Identity{model:"Luma  ·  UI Studio".into(),system:"设备概览  ·  示例数据".into()};
                    let h=luma_ui::control_panel::device_panel::section_height(gw);
                    sample.draw(&canvas,&palette,RectF::new(gx,y+dy,gw,h-14.),a,"设计工作站");
                    y+=h;
                    let cols=if gw>=604. {2}else{1};
                    let step=(gw+10.)/cols as f32;
                    for (i,(name,detail)) in [("Studio Headphones","已连接 · 82% · 音频"),("蓝牙键盘","已连接 · 54% · BLE")].into_iter().enumerate(){
                        let r=RectF::new(gx+(i%cols) as f32*step,y+dy+(i/cols) as f32*76.,step-10.,68.);
                        let sample=PanelRow{id:8456+i as u32*8,title:name.into(),detail:detail.into(),selected:false,locate:None,
                            widget:PanelWidget::BluetoothDevice{connected:Some(true),action:Action::DemoButtonClick("设备选项"),link:None}};
                        if let Some(surface)=painter.row_demo(&canvas,&palette,sample,r,false,a,&self.ripples,ripple_scale){
                            self.card_rects.push(surface.rect);
                        }
                    }
                    y+=76.*(3-cols) as f32;
                    let anchor = RectF::new(gx, y + dy, gw, 56.);
                    PanelPainter::<Action>::demo_group(&canvas,&palette,anchor,&[],a);
                    if let Some(surface) = painter.row_demo(&canvas, &palette, PanelRow {
                        id: 8150,
                        title: "Luma UI Studio".into(),
                        detail: "已安装应用".into(),
                        widget: PanelWidget::App(None, Action::AppPopover(anchor)),
                        selected: false,
                        locate: None,
                    }, anchor, false, a, &self.ripples, ripple_scale) {
                        self.card_rects.push(surface.rect);
                    }
                    y += anchor.h + 12.;
                    y += painter.category_grid(
                        (&canvas, &palette, a),
                        RectF::new(gx, y + dy, gw, 0.),
                        self.panel_category, Action::SelectPanelCategory,
                    );
                    let demo = RectF::new(gx, y + dy, gw, 138.);
                    let cursor = self.cursor_pos.filter(|&(x, y)| demo.contains(x, y));
                    let pin = cursor.unwrap_or((demo.x + demo.w * 0.5, demo.y + 19.));
                    let label = if cursor.is_some() { "复制 2 项 → 示例文件夹" } else { "移动 2 项" };
                    let drag = luma_ui::drag_capsule::Capsule::layout(pin, demo, label, 0.);
                    drag.draw(&canvas.target, &canvas.fmt_badge, label, cursor.is_some());
                    y += demo.h + 8.;
                    let monitor_x = gx + ((gw - luma_ui::monitor::MONITOR_POPUP_WIDTH_DIP) * 0.5).max(0.);
                    let actions = luma_ui::monitor::draw_monitor_demo(&canvas, &palette, (monitor_x, y + dy),
                        &self.monitor_demo, self.cursor_pos, self.pressed_id.is_some_and(|i| (38300..38305).contains(&i)));
                    for (i, (act, rect)) in actions.into_iter().enumerate() {
                        self.hits.push(HitRegion { id: 38300 + i as u32, rect, action: Action::MonitorDemo(act), overlay: false });
                    }
                    y += 46. + luma_ui::monitor::MONITOR_POPUP_HEIGHT_DIP;
                    PanelPainter::<Action>::demo_group(&canvas,&palette,RectF::new(gx,y+dy,gw,112.),&[56.],a);
                    for (i, title) in ["触摸键盘", "笔菜单"].into_iter().enumerate() {
                        if let Some(surface) = painter.row_demo(&canvas, &palette, PanelRow {
                            id: 38310 + 8 * i as u32, title: title.into(), detail: "托盘图标 · 仅影响演示".into(),
                            widget: PanelWidget::Toggle(self.tray_switch_demo[i], Action::TraySwitchDemo(i)),
                            selected: false, locate: None,
                        }, RectF::new(gx, y + dy, gw, 56.), false, a, &self.ripples, ripple_scale) {
                            self.card_rects.push(surface.rect);
                        }
                        y += 56.;
                    }
                    y+=12.;
                    for hit in painter.hits {
                        let surface = hit.control_surface().unwrap_or_else(|| {
                            hit.feedback_surface(hit.rect.x + hit.rect.w * 0.5, hit.rect.y + hit.rect.h * 0.5, radius)
                        });
                        self.ripple_bounds_map.insert(hit.id, (surface.rect, surface.radius));
                        match hit.action {
                            Action::PanelSlider(input) => self.sliders.push(SliderRegion {
                                id: hit.id, rect: hit.rect, kind: SliderKind::PanelVolume(input),
                            }),
                            action => self.hits.push(HitRegion {
                                id: hit.id, rect: hit.rect, action, overlay: false,
                            }),
                        }
                    }
                    y += 12.;
                }

                // Row 0: BRAND-NEW ANIMATION-MAXED NOTIFICATION CENTER (`LumaNotificationCenter`)
                let nc_card_h = 468.0;
                let nc_card = RectF::new(gx, y + dy, gw, nc_card_h);
                draw_mid_card(&canvas, &mut self.card_rects, nc_card, a, &self.ripples);
                canvas.draw_text(
                    "通知中心 · 触摸示例　轻点展开分组，纵向滑动列表，向右滑动移除通知",
                    RectF::new(nc_card.x + 14.0, nc_card.y + 10.0, nc_card.w - 28.0, 18.0),
                    TextStyle::Caption,
                    palette.text_secondary.mul_alpha(a),
                );
                let deck_w = 216.0;
                let deck_x = nc_card.x + 14.0;
                let deck_y = nc_card.y + 38.0;
                let nc_btns: [(&str, ButtonTone, Action, u32); 6] = [
                    ("推送新消息 (飞入 + 摇铃)", ButtonTone::Tinted, Action::PushCenterNotif(0), 870),
                    ("推送紧急告警 (强摆动)", ButtonTone::Danger, Action::PushCenterNotif(1), 871),
                    ("微信堆叠群组 +1", ButtonTone::Secondary, Action::PushCenterNotif(2), 872),
                    ("重播瀑布流弹簧进场", ButtonTone::Secondary, Action::ReplayNotifCenter, 873),
                    ("恢复完整示例数据", ButtonTone::Secondary, Action::PushCenterNotif(3), 874),
                    (if self.notif_drawer_open { "收起右侧全高抽屉" } else { "右侧滑出抽屉预览 →" }, ButtonTone::Primary, Action::ToggleNotifDrawer, 875),
                ];
                for (bi, (lbl, tone, act, id)) in nc_btns.into_iter().enumerate() {
                    let br = RectF::new(deck_x, deck_y + bi as f32 * 42.0, deck_w, 34.0);
                    canvas.draw_button_rounded(
                        br,
                        btn_radius,
                        lbl,
                        tone,
                        &palette,
                        self.hover_deck.hover_amount(id),
                        self.hover_deck.press_amount(id),
                        a,
                    );
                    self.hits.push(HitRegion { id, rect: br, action: act, overlay: false });
                }
                let hint_box = RectF::new(deck_x, deck_y + 6.0 * 42.0 + 6.0, deck_w, 154.0);
                canvas.fill_rounded(hint_box, 10.0, palette.sidebar_bg.mul_alpha(a * 0.72));
                canvas.stroke_rounded(hint_box, 10.0, 0.8, palette.card_border.mul_alpha(a * 0.7));
                canvas.draw_text("交互动效清单", RectF::new(hint_box.x + 12.0, hint_box.y + 10.0, hint_box.w - 24.0, 18.0), TextStyle::BodyBold, palette.accent.mul_alpha(a));
                let tips = [
                    "• 右键任意卡片：原生桌面快捷菜单",
                    "• 点击折叠堆叠：同应用原地展开",
                    "• 点击单条卡片 / 右下角弹窗：直达应用",
                    "• 悬停右上角 ×：桌面单点精准消除",
                    "• 拖拽卡片右滑：保留跟手粒子消除",
                    "• 勿扰 / 全部清除：月亮变形 & 瀑布",
                ];
                for (ti, tip) in tips.iter().enumerate() {
                    canvas.draw_text(tip, RectF::new(hint_box.x + 10.0, hint_box.y + 32.0 + ti as f32 * 19.0, hint_box.w - 20.0, 17.0), TextStyle::Caption, palette.text_secondary.mul_alpha(a));
                }

                let nc_panel_r = RectF::new(deck_x + deck_w + 16.0, nc_card.y + 36.0, (nc_card.w - deck_w - 44.0).max(260.0), nc_card_h - 50.0);
                if self.notif_drawer_spring.value <= 0.02 {
                    canvas.draw_notification_center(nc_panel_r, &mut self.demo_notif_center, self.cursor_pos, &palette, radius, a);
                } else {
                    canvas.fill_rounded(nc_panel_r, radius, palette.sidebar_bg.mul_alpha(a * 0.6));
                    canvas.stroke_rounded(nc_panel_r, radius, 1.0, palette.card_border.mul_alpha(a * 0.6));
                    canvas.draw_text_centered("已在右侧全高抽屉中打开预览", nc_panel_r, TextStyle::Body, palette.text_secondary.mul_alpha(a));
                }
                y += nc_card_h + 16.0;

                // Row 1: Unified Adaptive Status-Bar Flyout Controller (Control Center / Clock / Volume / Custom share ONE FlyoutContainer!)
                let fly_card = RectF::new(gx, y + dy, gw, 108.0);
                draw_mid_card(&canvas, &mut self.card_rects, fly_card, a, &self.ripples);
                canvas.draw_text("统一自适应展开容器 (FlyoutContainer) — 控制中心 / 时钟日历 / 音量快捷共用同一容器，切换内容平滑变尺寸，自动防出界翻转", RectF::new(fly_card.x + 14.0, fly_card.y + 10.0, fly_card.w - 28.0, 18.0), TextStyle::Caption, palette.text_secondary.mul_alpha(a));

                // Direction selector row
                let dirs = [
                    (FlyoutDirection::Up, "向上展开"),
                    (FlyoutDirection::Down, "向下展开"),
                    (FlyoutDirection::Left, "向左展开"),
                    (FlyoutDirection::Right, "向右展开"),
                ];
                for (i, (d, lbl)) in dirs.into_iter().enumerate() {
                    let id = 660 + i as u32;
                    let r = RectF::new(fly_card.x + 14.0 + i as f32 * 86.0, fly_card.y + 32.0, 78.0, 26.0);
                    let tone = if self.flyout_dir == d { ButtonTone::Primary } else { ButtonTone::Secondary };
                    canvas.draw_button_rounded(r, 6.0, lbl, tone, &palette, self.hover_deck.hover_amount(id), self.hover_deck.press_amount(id), a);
                    self.hits.push(HitRegion { id, rect: r, action: Action::SetFlyoutDir(d), overlay: false });
                }

                // Simulated Status-Bar trigger strip (4 content payloads into ONE shared FlyoutContainer)
                let payloads = ["控制中心 (动效图标)", "时钟日历", "音量快捷", "自定义托盘列表"];
                let pw = (fly_card.w - 28.0 - 30.0) / 4.0;
                for (i, lbl) in payloads.into_iter().enumerate() {
                    let id = 670 + i as u32;
                    let r = RectF::new(fly_card.x + 14.0 + i as f32 * (pw + 10.0), fly_card.y + 66.0, pw, 32.0);
                    let active = self.shell_flyouts[i.min(3)].open;
                    let tone = if active { ButtonTone::Primary } else { ButtonTone::Tinted };
                    canvas.draw_button_rounded(r, btn_radius, lbl, tone, &palette, self.hover_deck.hover_amount(id), self.hover_deck.press_amount(id), a);
                    self.hits.push(HitRegion { id, rect: r, action: Action::OpenShellFlyout(i, r), overlay: false });
                }
                y += 120.0;

                // Row 2: Left = Control Center + 1:1 Embedded Luma Dock (gpu_raw); Right = Start Menu Grouped Scrollable List!
                let half = (gw - 12.0) * 0.5;
                let left_shell = RectF::new(gx, y + dy, half, 312.0);
                draw_mid_card(&canvas, &mut self.card_rects, left_shell, a, &self.ripples);

                let meta = [("wifi","Wi-Fi"),("bluetooth","蓝牙"),("night_light","夜间模式"),("theme","主题")];
                let tiles=std::array::from_fn(|i|luma_ui::control_center::CcTileVisual {
                    id:meta[i].0.into(), label:meta[i].1.into(), glyph:String::new(), active:self.cc_tiles[i],
                    subtitle: if self.cc_tiles[i] {"已开启"} else {"已关闭"}.into()
                });
                let kinds=[SliderKind::CcVolume,SliderKind::CcBrightness];
                let levels=kinds.map(|kind|self.slider_springs[kind.index()].value.clamp(0.0,1.0));
                let dragging=kinds.map(|kind|self.dragging_slider.is_some_and(|(k,_,_,_)|k==kind));
                let regions=luma_ui::control_center::view::render_compact_control_center(
                    &canvas,&palette,left_shell,&tiles,levels,dragging,&mut self.hover_deck,600,a);
                for (i,rect) in regions[..4].iter().copied().enumerate() {
                    self.hits.push(HitRegion{id:600+i as u32,rect,action:Action::ToggleCcTile(i),overlay:false});
                }
                for (i,kind) in kinds.into_iter().enumerate() {
                    self.sliders.push(SliderRegion{id:610+i as u32,rect:regions[4+i],kind});
                }

                // Bottom half of left_shell: 1:1 Embedded Luma Dock (gpu_raw math + tooltip + right-click unified menu)
                canvas.fill_rect(RectF::new(left_shell.x + 12.0, left_shell.y + 180.0, left_shell.w - 24.0, 1.0), palette.divider.mul_alpha(a));
                canvas.draw_text("1:1 内嵌 Luma Dock（右键图标对比统一菜单）", RectF::new(left_shell.x + 12.0, left_shell.y + 190.0, left_shell.w - 196.0, 18.0), TextStyle::Caption, palette.text_secondary.mul_alpha(a));
                let exp_btn = RectF::new(left_shell.right() - 180.0, left_shell.y + 186.0, 80.0, 24.0);
                canvas.draw_button_rounded(exp_btn, 6.0, if self.dock_group_expanded { "收起分组" } else { "展开分组" }, ButtonTone::Tinted, &palette, self.hover_deck.hover_amount(629), self.hover_deck.press_amount(629), a);
                self.hits.push(HitRegion { id: 629, rect: exp_btn, action: Action::ToggleDockGroup, overlay: false });
                let fm_menu_btn = RectF::new(left_shell.right() - 94.0, left_shell.y + 186.0, 82.0, 24.0);
                canvas.draw_button_rounded(fm_menu_btn, 6.0, "文件右键", ButtonTone::Secondary, &palette, self.hover_deck.hover_amount(628), self.hover_deck.press_amount(628), a);
                self.hits.push(HitRegion { id: 628, rect: fm_menu_btn, action: Action::ShowUnifiedMenu(fm_menu_btn.x, fm_menu_btn.y - 160.0, 2), overlay: false });

                let gp = self.dock_group_presence.value.clamp(0.0, 1.0);
                let presences = [1.0f32, 1.0, gp, gp, 1.0, 1.0];
                let dock_canvas_w = (left_shell.w - 24.0).max(200.0);
                let pill_w = compute_dock_live_width_dip(&presences, dock_canvas_w, true);
                let pill_h = dock_height_dip_styled(true);
                let pill_x = left_shell.x + 12.0 + (dock_canvas_w - pill_w) * 0.5;
                let dock_pill = RectF::new(pill_x, left_shell.y + 240.0, pill_w, pill_h);
                if self.dock_pill_rect != dock_pill {
                    self.dock_hover.leave();
                }
                self.dock_pill_rect = dock_pill;
                canvas.draw_flat_dock_panel(dock_pill, &palette, a);

                let mut hover_lifts = [0.0; 6];
                let mut live = 0;
                for (i, (_, width)) in gpu_raw::compute_dock_slot_rects_dip(&presences, dock_canvas_w, pill_w, true)
                    .into_iter().enumerate()
                {
                    if width >= 4.0 && presences[i] >= 0.04 {
                        hover_lifts[i] = self.dock_hover.lift(live);
                        if matches!(i, 2 | 3) {
                            hover_lifts[i] = hover_lifts[i].max(luma_ui::edge_shelf::dock_entry_lift(self.dock_group_presence.value));
                        }
                        live += 1;
                    }
                }
                let zero_offs = [0.0f32; 6];
                let visual_slots = compute_dock_visual_slots_dip(
                    &presences,
                    &hover_lifts,
                    &zero_offs,
                    dock_canvas_w,
                    pill_w,
                    pill_h,
                    true,
                );
                use luma_ui::icons::LumaIcon as Symbol;
                use luma_ui::flat_app::{Feedback, Row};
                let dock_meta = [
                    ("Luma Files", Symbol::Folder),
                    ("浏览器", Symbol::Network),
                    ("工作标签 A", Symbol::File),
                    ("工作标签 B", Symbol::PreviewPane),
                    ("Windows 终端", Symbol::Monitor),
                    ("Luma 设置", Symbol::Settings),
                ];
                let dock_ox = left_shell.x + 12.0;
                let mut hovered_tooltip: Option<(f32, &str)> = None;
                for (i, (vs, (full_name, symbol))) in visual_slots.into_iter().zip(dock_meta.into_iter()).enumerate() {
                    if !vs.visible {
                        continue;
                    }
                    let id = 630 + i as u32;
                    let card_r = RectF::new(
                        dock_ox + vs.left + 2.0,
                        dock_pill.y + vs.card_top + 1.0,
                        (vs.right - vs.left - 4.0).max(8.0),
                        (vs.card_bottom - vs.card_top - 2.0).max(8.0),
                    );
                    let is_hov = self.cursor_pos.map(|(mx, my)| card_r.contains(mx, my)).unwrap_or(false);
                    let is_active = self.dock_active_idx == i;
                    let glow = self.hover_deck.hover_amount(id);
                    let alpha = a * vs.presence;
                    canvas.draw_dock_uplight(dock_pill, 14., card_r, palette.accent, if is_active { 1. } else { 0. }, glow, alpha);
                    if is_hov {
                        hovered_tooltip = Some((dock_ox + vs.cx, full_name));
                    }
                    let icon_r = RectF::new(dock_ox + vs.icon_x, dock_pill.y + vs.icon_y, vs.icon_sz, vs.icon_sz);
                    canvas.draw_flat_symbol(icon_r, symbol, palette.text_primary.mul_alpha(alpha));
                    if is_active || i == 0 || i == 1 || i == 4 {
                        canvas.draw_flat_indicator(dock_ox + vs.cx, dock_pill.bottom(), is_active, &palette, alpha);
                    }
                    self.hits.push(HitRegion { id, rect: card_r, action: Action::FocusDockApp(i), overlay: false });
                }
                // Floating Dock tooltip bubble above hovered icon (exact parity with shell-host!)
                if let Some((tx, name)) = hovered_tooltip {
                    let tw = (name.chars().count() as f32 * 9.0 + 20.0).max(58.0);
                    let tip = RectF::new((tx - tw * 0.5).clamp(left_shell.x + 8.0, left_shell.right() - tw - 8.0), dock_pill.y - 26.0, tw, 22.0);
                    canvas.fill_rounded(tip, 6.0, palette.card_bg.mul_alpha(0.96 * a));
                    canvas.stroke_rounded(tip, 6.0, 1.0, palette.card_border_hover.mul_alpha(a));
                    canvas.draw_text_centered(name, tip, TextStyle::Badge, palette.text_primary.mul_alpha(a));
                }

                // Right: Start Menu Grouped Scrollable App List (带分组的滑动框 + 右侧快速跳转索引)
                let start_card = RectF::new(gx + half + 12.0, y + dy, half, 312.0);
                draw_mid_card(&canvas, &mut self.card_rects, start_card, a, &self.ripples);
                let mut start = luma_ui::flat_app::StartButton::new(36., false);
                start.surface.rect = start.surface.rect.translate(start_card.x, start_card.y + 2.);
                let start_id = 38220;
                let state = Feedback::new(self.hover_deck.hover_amount(start_id), self.hover_deck.press_amount(start_id));
                start.draw(&canvas, &palette, palette.card_bg, self.dpi, state, a);
                self.hits.push(HitRegion { id: start_id, rect: start.surface.rect, action: Action::JumpStartGroup(0), overlay: false });
                canvas.draw_text("开始菜单 · 应用列表与分组跳转", RectF::new(start_card.x + 44., start_card.y + 12., (start_card.w - 58.).max(0.), 18.), TextStyle::Caption, palette.text_secondary.mul_alpha(a));

                let list_vp = RectF::new(start_card.x + 12.0, start_card.y + 36.0, start_card.w - 56.0, start_card.h - 48.0);
                self.start_list_rect = list_vp;
                canvas.set_reveal(self.cursor_pos, self.tokens.reveal_radius, self.tokens.reveal_intensity);
                canvas.push_clip(list_vp);
                let sy = self.start_scroll.offset();

                let sel_y = list_vp.y + 4.0 + self.start_indicator.pos.value - sy;
                let selected = Row::Application.bounds(RectF::new(list_vp.x, sel_y, list_vp.w, 32.), false);
                canvas.draw_flat_selection(selected, &palette, a);

                let mut cy_acc = 4.0f32;
                let mut app_idx = 0usize;
                for (_, g_title, apps) in START_GROUPS {
                    let hdr_y = list_vp.y + cy_acc - sy;
                    let header = Row::Header.bounds(RectF::new(list_vp.x, hdr_y, list_vp.w, 24.), false);
                    canvas.draw_flat_row(header, Row::Header, g_title, false, &palette, Feedback::new(0., 0.), a, |_| false);
                    cy_acc += 24.;
                    for (app_name, tag) in apps {
                        let id = 680 + app_idx as u32;
                        let row = Row::Application.bounds(RectF::new(list_vp.x, list_vp.y + cy_acc - sy, list_vp.w, 32.), false);
                        if let Some(rect) = luma_ui::flat_app::clipped(row, list_vp) {
                            let state = Feedback::new(self.hover_deck.hover_amount(id), self.hover_deck.press_amount(id));
                            let symbol = match *tag {
                                "文件" => Symbol::Folder,
                                "网络" => Symbol::Network,
                                "系统" => Symbol::Settings,
                                "CLI" | "监控" => Symbol::Monitor,
                                "媒体" => Symbol::Volume,
                                "工具" => Symbol::Paste,
                                _ => Symbol::ViewGrid,
                            };
                            canvas.draw_flat_row(row, Row::Application, app_name, false, &palette, state, a, |dst| {
                                canvas.draw_flat_symbol(dst, symbol, palette.accent.mul_alpha(a));
                                true
                            });
                            self.hits.push(HitRegion { id, rect, action: Action::SelectStartApp(app_idx), overlay: false });
                        }
                        cy_acc += 32.0;
                        app_idx += 1;
                    }
                    cy_acc += 6.0;
                }
                self.start_scroll.set_max_scroll((cy_acc - list_vp.h + 8.0).max(0.0));
                canvas.pop_clip();

                // Right-side Quick-Jump Group Index Bar
                let jx = list_vp.right() + 8.0;
                for (gi, (short_lbl, _, _)) in START_GROUPS.iter().enumerate() {
                    let id = 695 + gi as u32;
                    let jr = RectF::new(jx, start_card.y + 44.0 + gi as f32 * 38.0, 28.0, 30.0);
                    canvas.draw_button_rounded(jr, 7.0, short_lbl, ButtonTone::Secondary, &palette, self.hover_deck.hover_amount(id), self.hover_deck.press_amount(id), a);
                    self.hits.push(HitRegion { id, rect: jr, action: Action::JumpStartGroup(gi), overlay: false });
                }

                y += 328.0;
                let width = gw.min(460.);
                let tiles = luma_ui::start_tiles::layout([true, false, false].into_iter(), gx, y + dy, width);
                for (i, (name, symbol)) in [("文件管理器", Symbol::Folder), ("设置", Symbol::Settings),
                    ("实时监控", Symbol::Monitor)].into_iter().enumerate() {
                    let rect = tiles[i];
                    let id = 28500 + i as u32;
                    canvas.draw_start_tile(rect, name, &palette, self.hover_deck.hover_amount(id),
                        self.hover_deck.press_amount(id), a, |dst| {
                            canvas.draw_flat_symbol(dst, symbol, luma_ui::Rgba::new(1., 1., 1., a));
                            true
                        });
                    if i==0 {self.tile_grip.draw_with_radius(&canvas,rect,&palette,a,7.);}
                    self.hits.push(HitRegion { id, rect, action: Action::DemoButtonClick("开始菜单磁贴"), overlay: false });
                }
                y += tiles[0].h + 16.;

                // 展示独立文件菜单与子项的真实组件和命中区域。
                {
                    use luma_ui::file_menu::{FileMenu, FileRow, PopupOriginAnim};
                    let mut menu = FileMenu {
                        rows: vec![
                            FileRow { label: "打开".into(), hint: "Enter", fallback: "↗", ..Default::default() },
                            FileRow { label: "Shell 扩展".into(), active: true, hint: "›", ..Default::default() },
                            FileRow { label: "永久删除".into(), separator: true, danger: true, hint: "Shift+Del", icon: Some(luma_ui::icons::LumaIcon::Delete), ..Default::default() },
                        ],
                        multi_selection: true,
                        tags: vec![palette.danger, palette.accent],
                        ..Default::default()
                    };
                    if gw >= 568. {
                        menu.children = vec!["添加到压缩文件…".to_string(), "压缩并发送".to_string(), "校验文件".to_string()];
                        menu.child_separators = vec![false, false, true];
                    }
                    let size = menu.measure(320.);
                    let bounds = RectF::new(gx, y + dy, gw, size.height + 54.);
                    draw_mid_card(&canvas, &mut self.card_rects, bounds, a, &self.ripples);
                    canvas.draw_text("文件右键浮窗 · 多选、扩展与标记", RectF::new(gx + 14., bounds.y + 10., gw - 28., 20.),
                        TextStyle::Caption, palette.text_secondary.mul_alpha(a));
                    let origin = (gx + 14., bounds.y + 38.);
                    let mut anim = PopupOriginAnim::closed();
                    anim.opening = true;
                    anim.progress.snap(a.clamp(0., 1.));
                    let layout = menu.layout(size, origin, false, 0., 0., &anim, &anim, 1);
                    let start = 38100u32;
                    let hits: Vec<_> = layout.hits().collect();
                    let pressed = self.pressed_id.and_then(|id| id.checked_sub(start)).and_then(|i| hits.get(i as usize))
                        .map(|(_, r)| (r.x + r.w / 2., r.y + r.h / 2.));
                    canvas.draw_file_menu(&menu, &layout, &palette, self.cursor_pos.unwrap_or((-1., -1.)), pressed,
                        |r, _| hits.iter().position(|(_, rect)| *rect == r)
                            .map(|i| self.hover_deck.hover_amount(start + i as u32)).unwrap_or_default());
                    for (i, (_, rect)) in hits.into_iter().enumerate() {
                        self.hits.push(HitRegion { id: start + i as u32, rect, action: Action::DemoButtonClick("文件菜单示例"), overlay: false });
                    }
                    y += bounds.h + 16.;
                }

                {
                    use luma_ui::file_tags::{self, Item};
                    let mut items = vec![Item { id: 1u8, label: "待验收", rgb: (0.98, 0.75, 0.14), custom: false }];
                    if let Some(label) = self.tag_demo_name {
                        items.push(Item { id: 2, label, rgb: (0.70, 0.59, 1.), custom: true });
                    }
                    let bounds = RectF::new(gx, y + dy, gw, file_tags::height(2, true) + 56.);
                    draw_mid_card(&canvas, &mut self.card_rects, bounds, a, &self.ripples);
                    let current = items.iter().find(|item| Some(item.id) == self.tag_demo_applied)
                        .map(|item| item.label).unwrap_or("未标记");
                    canvas.draw_text(&format!("文件标记示例 · 已选项目「{current}」"), RectF::new(
                        gx + 14., bounds.y + 10., gw - 28., 20.), TextStyle::Caption, palette.text_secondary.mul_alpha(a));
                    let clip = RectF::new(gx + 14., bounds.y + 40., (gw - 28.).min(250.), bounds.h - 46.);
                    let hits = file_tags::draw(&canvas, &palette, clip, clip.y, &items, self.tag_demo_open,
                        self.tag_demo_filter, true, |r| (if self.cursor_pos.is_some_and(|(x, y)| r.contains(x, y)) { 1. } else { 0. },
                            if self.pressed_id.is_some_and(|id| (38200..38232).contains(&id))
                                && self.cursor_pos.is_some_and(|(x, y)| r.contains(x, y)){1.}else{0.}));
                    for (i, (rect, action)) in hits.into_iter().enumerate() {
                        self.hits.push(HitRegion { id: 38200 + i as u32, rect, action: Action::FileTag(action), overlay: false });
                    }
                    y += bounds.h + 16.;
                }

                // ---- NEW PUBLIC CONTROLS: LumaToolbar (命令工具栏) ----
                let pane_width = (gw - 34.) * 0.5;
                let pane_height = luma_ui::toolbar::pane_toolbar_height(pane_width, false);
                let tb_card = RectF::new(gx, y + dy, gw, 74.0 + pane_height);
                draw_mid_card(&canvas, &mut self.card_rects, tb_card, a, &self.ripples);
                canvas.draw_text("命令工具栏公共控件 (LumaToolbar) · 图标按钮 / 分隔线 / 主操作胶囊 / 禁用态", RectF::new(tb_card.x + 14.0, tb_card.y + 8.0, tb_card.w - 28.0, 18.0), TextStyle::Caption, palette.text_secondary.mul_alpha(a));
                let tb_items = [
                    LumaToolbarItem::icon_btn("后退", ToolbarIcon::Back, false),
                    LumaToolbarItem::icon_btn("前进", ToolbarIcon::Forward, true),
                    LumaToolbarItem::icon_btn("上级", ToolbarIcon::Up, false),
                    LumaToolbarItem::icon_btn("刷新", ToolbarIcon::Refresh, false),
                    LumaToolbarItem::separator(),
                    LumaToolbarItem::pill_btn("新建", "新建", ToolbarIcon::Plus, ButtonTone::Tinted),
                    LumaToolbarItem::icon_btn("剪切", ToolbarIcon::Cut, true),
                    LumaToolbarItem::icon_btn("复制", ToolbarIcon::Copy, false),
                    LumaToolbarItem::icon_btn("粘贴", ToolbarIcon::Paste, false),
                    LumaToolbarItem::icon_btn("重命名", ToolbarIcon::Rename, false),
                    LumaToolbarItem::icon_btn("删除", ToolbarIcon::Delete, false),
                    LumaToolbarItem::separator(),
                    LumaToolbarItem::pill_btn("全选", "全选", ToolbarIcon::SelectAll, ButtonTone::Secondary).with_active(true),
                    LumaToolbarItem::pill_btn("反选", "反选", ToolbarIcon::InvertSelect, ButtonTone::Secondary),
                    LumaToolbarItem::pill_btn("取消", "取消", ToolbarIcon::ClearSelect, ButtonTone::Secondary).with_disabled(true),
                    LumaToolbarItem::pill_btn("排序", "名称↑", ToolbarIcon::Sort, ButtonTone::Secondary),
                ];
                self.demo_tooltip_targets.clear();
                let tb_hits = canvas.draw_toolbar_motion(RectF::new(tb_card.x+14.,tb_card.y+32.,tb_card.w-28.,32.),&tb_items,7.,&palette,a,|i,_,_|{
                    let id=720+i as u32;
                    (self.hover_deck.hover_amount(id),self.hover_deck.press_amount(id))
                });
                for (ti, th) in tb_hits.into_iter().enumerate() {
                    let sc = match th.id {
                        "后退" => Some("Alt+←"),
                        "前进" => Some("Alt+→"),
                        "上级" => Some("Alt+↑"),
                        "刷新" => Some("F5"),
                        "复制" => Some("Ctrl+C"),
                        "粘贴" => Some("Ctrl+V"),
                        "重命名" => Some("F2"),
                        "删除" => Some("Del"),
                        _ => None,
                    };
                    self.demo_tooltip_targets.push((format!("tb_{}", th.id), th.rect, format!("{}（悬停气泡预览）", th.id), sc));
                    self.hits.push(HitRegion { id: 720 + ti as u32, rect: th.rect, action: Action::ToolbarCmd(th.id), overlay: false });
                }
                for (side, title) in ["文档", "图片"].into_iter().enumerate() {
                    let bar = RectF::new(tb_card.x + 14. + side as f32 * (pane_width + 6.), tb_card.y + 68., pane_width, pane_height);
                    let first = 32700 + side as u32 * 10;
                    let hits = canvas.draw_pane_toolbar(bar, side == 0, title, side == 0, &palette, a, |i, _| {
                        let id = first + i as u32;
                        (self.hover_deck.hover_amount(id), self.hover_deck.press_amount(id))
                    });
                    for (i, item) in hits.into_iter().enumerate() {
                        self.hits.push(HitRegion { id: first + i as u32, rect: item.rect, action: Action::ToolbarCmd(item.id), overlay: false });
                    }
                }
                y += 88.0 + pane_height;

                // ---- NEW PUBLIC CONTROLS: LumaReorderBoard (可拖拽重排磁贴板) + LumaCalendar & LumaClock ----
                let bot_h = 286.0;
                let reorder_card = RectF::new(gx, y + dy, half, bot_h);
                draw_mid_card(&canvas, &mut self.card_rects, reorder_card, a, &self.ripples);
                canvas.draw_text("可拖拽磁贴与跨区飞移控件 (LumaReorderBoard) · 拖动换位 / 点 - 移除 / 点池添加", RectF::new(reorder_card.x + 14.0, reorder_card.y + 10.0, reorder_card.w - 28.0, 18.0), TextStyle::Caption, palette.text_secondary.mul_alpha(a));
                let active_zone = RectF::new(reorder_card.x + 14.0, reorder_card.y + 34.0, reorder_card.w - 28.0, 128.0);
                canvas.draw_text("可添加磁贴池（点击或拖入上方）", RectF::new(reorder_card.x + 14.0, reorder_card.y + 174.0, reorder_card.w - 28.0, 16.0), TextStyle::Caption, palette.text_muted.mul_alpha(a));
                let pool_zone = RectF::new(reorder_card.x + 14.0, reorder_card.y + 196.0, reorder_card.w - 28.0, 76.0);
                canvas.draw_reorder_board(&mut self.demo_reorder_board, active_zone, pool_zone, 9.0, &palette, self.cursor_pos, a);

                // Right: Date Picker (`LumaCalendar`) + Live Clock (`LumaClock`)
                let dt_card = RectF::new(gx + half + 12.0, y + dy, half, bot_h);
                draw_mid_card(&canvas, &mut self.card_rects, dt_card, a, &self.ripples);
                canvas.draw_text("日期选择器 (LumaCalendar) 与实时模拟/数字时钟 (LumaClock)", RectF::new(dt_card.x + 14.0, dt_card.y + 10.0, dt_card.w - 28.0, 18.0), TextStyle::Caption, palette.text_secondary.mul_alpha(a));
                let cal_w = (dt_card.w - 36.0) * 0.56;
                let cal_r = RectF::new(dt_card.x + 14.0, dt_card.y + 34.0, cal_w, bot_h - 48.0);
                let cal_hits = canvas.draw_calendar(&self.demo_calendar, cal_r, 9.0, &palette, self.cursor_pos, a);
                for (ci, ch) in cal_hits.into_iter().enumerate() {
                    self.hits.push(HitRegion { id: 750 + ci as u32, rect: ch.rect, action: Action::CalendarAct(ch.kind), overlay: false });
                }
                let clk_r = RectF::new(cal_r.right() + 10.0, dt_card.y + 34.0, (dt_card.right() - cal_r.right() - 24.0).max(120.0), bot_h - 48.0);
                let base_sec = 53 * 60 + 50 + self.clock_elapsed as u32;
                let clk_t = LumaClockTime { hour: (base_sec / 3600) % 24, minute: (base_sec / 60) % 60, second: base_sec % 60 };
                let date_lbl = self.demo_calendar.formatted_selected();
                canvas.draw_clock_widget(clk_t, &date_lbl, clk_r, 9.0, &palette, a);

                y += bot_h + 16.0;

                // ---- NEW P0 & P1 CONTROLS: LumaTitleBar + LumaDialog / LumaToastStack / LumaTooltip Triggers ----
                let trigger_width = (self.width_dip - gx - 52.).clamp(240., gw - 28.);
                let columns = ((trigger_width + 8.) / 126.).floor().clamp(2., 6.) as usize;
                let chrome_h = 114. + 36. * (9usize.div_ceil(columns) - 1) as f32;
                let chrome_card = RectF::new(gx, y + dy, gw, chrome_h);
                draw_mid_card(&canvas, &mut self.card_rects, chrome_card, a, &self.ripples);
                canvas.draw_text("统一无边框标题栏 (LumaTitleBar) · 模态对话框 (LumaDialog) · 通知队列 (LumaToastStack) · 悬停提示 (LumaTooltip)", RectF::new(chrome_card.x + 14.0, chrome_card.y + 8.0, chrome_card.w - 28.0, 18.0), TextStyle::Caption, palette.text_secondary.mul_alpha(a));
                let tb_preview_r = RectF::new(chrome_card.x + 14.0, chrome_card.y + 30.0, chrome_card.w - 28.0, 34.0);
                let tb_lay = canvas.draw_title_bar(tb_preview_r, &self.demo_title_bar, self.cursor_pos, &palette, a);
                self.hits.push(HitRegion { id: 810, rect: tb_lay.minimize_rect, action: Action::TitleBarAct(TitleBarButton::Minimize), overlay: false });
                self.hits.push(HitRegion { id: 811, rect: tb_lay.maximize_rect, action: Action::TitleBarAct(TitleBarButton::MaximizeRestore), overlay: false });
                self.hits.push(HitRegion { id: 812, rect: tb_lay.close_rect, action: Action::TitleBarAct(TitleBarButton::Close), overlay: false });
                self.demo_tooltip_targets.push(("win_min".to_string(), tb_lay.minimize_rect, "最小化窗口".to_string(), None));
                self.demo_tooltip_targets.push(("win_max".to_string(), tb_lay.maximize_rect, if self.demo_title_bar.maximized { "还原窗口" } else { "最大化窗口" }.to_string(), None));
                self.demo_tooltip_targets.push(("win_cls".to_string(), tb_lay.close_rect, "关闭窗口".to_string(), Some("Alt+F4")));

                let trig_y = chrome_card.y + 74.0;
                let trig_defs: [(&str, ButtonTone, Action, u32); 9] = [
                    ("选区遮罩演示", ButtonTone::Tinted, Action::DemoRegion, 9020),
                    ("同名冲突", ButtonTone::Secondary, Action::OpenConflictDialog, 9019),
                    ("设备传输记录", ButtonTone::Secondary, Action::OpenReportDialog, 9021),
                    ("多行粘贴确认", ButtonTone::Secondary, Action::OpenPasteDialog, 899),
                    ("删除确认弹窗", ButtonTone::Danger, Action::OpenDangerDialog, 813),
                    ("重命名输入弹窗", ButtonTone::Tinted, Action::OpenPromptDialog, 814),
                    ("推送成功通知", ButtonTone::Secondary, Action::PushDemoToast(0), 815),
                    ("推送警告通知", ButtonTone::Secondary, Action::PushDemoToast(1), 816),
                    (if self.demo_split_pane.collapsed { "展开树形侧栏" } else { "折叠树形侧栏" }, ButtonTone::Secondary, Action::ToggleSplitCollapse, 817),
                ];
                let pitch = ((trigger_width + 8.) / columns as f32).min(152.);
                for (i, (lbl, tone, act, id)) in trig_defs.into_iter().enumerate() {
                    let x = chrome_card.x + 14. + (i % columns) as f32 * pitch;
                    let y = trig_y + (i / columns) as f32 * 36.;
                    let br = RectF::new(x, y, pitch - 8., 28.);
                    canvas.draw_button_rounded(br, 7., lbl, tone, &palette, self.hover_deck.hover_amount(id), self.hover_deck.press_amount(id), a);
                    if matches!(act, Action::DemoRegion) {
                        self.demo_tooltip_targets.push(("region_demo".into(), br, "拖动框选，按 Esc 取消。仅演示遮罩，不截图、不复制。".into(), None));
                    }
                    self.hits.push(HitRegion { id, rect: br, action: act, overlay: false });
                }
                y += chrome_h + 14.0;

                // 按当前缩放比例排列终端块字符示例。
                let blocks = RectF::new(gx, y + dy, trigger_width + 28., 126.);
                if blocks.y < viewport.bottom() && blocks.bottom() > viewport.y {
                    draw_mid_card(&canvas, &mut self.card_rects, blocks, a, &self.ripples);
                    let label = RectF::new(blocks.x + 14., blocks.y + 11., blocks.w - 130., 20.);
                    canvas.draw_text("终端块字符与全高状态符", label, TextStyle::Caption, palette.text_secondary.mul_alpha(a));
                    let button = RectF::new(blocks.right() - 104., blocks.y + 7., 90., 26.);
                    let text = if self.demo_block_accent { "切换正文色" } else { "切换强调色" };
                    canvas.draw_button_rounded(button, 6., text, ButtonTone::Secondary, &palette,
                        self.hover_deck.hover_amount(898), self.hover_deck.press_amount(898), a);
                    self.hits.push(HitRegion { id: 898, rect: button, action: Action::ToggleBlockInk, overlay: false });
                    let scale = self.dpi / 96.;
                    let dx = ((trigger_width / 31.).min(13.) * scale).floor() / scale;
                    let dy = (24. * scale).round() / scale;
                    let ink = if self.demo_block_accent { palette.accent } else { palette.text_primary };
                    let mut buf = [0u8; 4];
                    for (i, ch) in "✢✳✶✻✽".chars().enumerate() {
                        let cell = RectF::new(label.x + (26 + i) as f32 * dx, blocks.y + 40., dx, dy);
                        canvas.draw_terminal_spinner(ch.encode_utf8(&mut buf), cell, scale, ink.mul_alpha(a));
                    }
                    for (row, line) in BLOCK_SAMPLE.iter().enumerate() {
                        for (col, ch) in line.chars().enumerate() {
                            if ch == ' ' { continue; }
                            let cell = RectF::new(label.x + col as f32 * dx, blocks.y + 40. + row as f32 * dy, dx, dy);
                            canvas.draw_terminal_block(ch.encode_utf8(&mut buf), cell, scale, ink.mul_alpha(a), palette.card_bg.mul_alpha(a));
                        }
                    }
                }
                y += blocks.h + 14.;

                let previews = RectF::new(gx, y + dy, trigger_width + 28., 166.);
                if previews.y < viewport.bottom() && previews.bottom() > viewport.y {
                    draw_mid_card(&canvas, &mut self.card_rects, previews, a, &self.ripples);
                    canvas.draw_text("Alt+Tab · 无快照窗口", RectF::new(previews.x + 14., previews.y + 10., trigger_width, 20.),
                        TextStyle::Caption, palette.text_secondary.mul_alpha(a));
                    for (i, (app, title)) in [("Luma", "文件"), ("Terminal", "终端"), ("Studio", "设计")].iter().enumerate() {
                        let pitch = trigger_width / 3.;
                        let face = RectF::new(previews.x + 14. + i as f32 * pitch, previews.y + 36., pitch - 6., 116.);
                        canvas.draw_switcher_identity(face, app, title, &palette, a, |_| false);
                    }
                }
                y += previews.h + 14.;


                // ---- NEW P0 & P1 CONTROLS: LumaSplitPane × LumaTreeView × LumaSparkline ----
                let split_card_h = 304.0;
                let split_card = RectF::new(gx, y + dy, gw, split_card_h);
                draw_mid_card(&canvas, &mut self.card_rects, split_card, a, &self.ripples);
                canvas.draw_text("可拖拽分栏 (LumaSplitPane) × 树形侧边栏 (LumaTreeView) × 实时性能折线图 (LumaSparkline)", RectF::new(split_card.x + 14.0, split_card.y + 10.0, split_card.w - 220.0, 18.0), TextStyle::Caption, palette.text_secondary.mul_alpha(a));
                let m0 = RectF::new(split_card.right() - 184.0, split_card.y + 7.0, 82.0, 22.0);
                let m1 = RectF::new(split_card.right() - 96.0, split_card.y + 7.0, 82.0, 22.0);
                canvas.draw_button_rounded(m0, 6.0, "目录树", if self.demo_tree_mode == 0 { ButtonTone::Tinted } else { ButtonTone::Secondary }, &palette, 0.0, 0.0, a);
                canvas.draw_button_rounded(m1, 6.0, "进程树", if self.demo_tree_mode == 1 { ButtonTone::Tinted } else { ButtonTone::Secondary }, &palette, 0.0, 0.0, a);
                self.hits.push(HitRegion { id: 818, rect: m0, action: Action::SwitchTreeMode(0), overlay: false });
                self.hits.push(HitRegion { id: 819, rect: m1, action: Action::SwitchTreeMode(1), overlay: false });

                let split_bounds = RectF::new(split_card.x + 14.0, split_card.y + 36.0, split_card.w - 28.0, split_card_h - 50.0);
                self.demo_split_bounds = split_bounds;
                let slay = self.demo_split_pane.layout(split_bounds);
                if slay.first.w > 24.0 {
                    canvas.draw_tree_view(slay.first, &self.demo_tree_view, self.cursor_pos, &palette, a);
                    let rows = self.demo_tree_view.flatten();
                    for (ri, row) in rows.iter().enumerate() {
                        if row.visibility < 0.5 { continue; }
                        let ry = slay.first.y + row.y_offset;
                        if ry + self.demo_tree_view.row_height > slay.first.bottom() - 2.0 { break; }
                        let rr = RectF::new(slay.first.x + 4.0, ry, slay.first.w - 8.0, self.demo_tree_view.row_height - 2.0);
                        let chev_w = 18.0 + row.depth as f32 * self.demo_tree_view.indent_px;
                        if row.has_children {
                            let tr = RectF::new(rr.x, rr.y, chev_w.min(rr.w), rr.h);
                            self.hits.push(HitRegion { id: 820 + ri as u32 * 2, rect: tr, action: Action::TreeClick(row.id, TreeHitKind::Toggle), overlay: false });
                            let sr = RectF::new(rr.x + chev_w, rr.y, (rr.w - chev_w).max(0.0), rr.h);
                            self.hits.push(HitRegion { id: 821 + ri as u32 * 2, rect: sr, action: Action::TreeClick(row.id, TreeHitKind::Select), overlay: false });
                        } else {
                            self.hits.push(HitRegion { id: 821 + ri as u32 * 2, rect: rr, action: Action::TreeClick(row.id, TreeHitKind::Select), overlay: false });
                        }
                    }
                }
                canvas.draw_split_divider(slay.divider, self.demo_split_pane.orientation, self.demo_split_pane.dragging, self.demo_split_pane.hover_t, &palette, a);
                if slay.second.w > 60.0 {
                    let ch_h = (slay.second.h - 10.0) * 0.5;
                    let cpu_r = RectF::new(slay.second.x, slay.second.y, slay.second.w, ch_h);
                    let xfer_r = RectF::new(slay.second.x, slay.second.y + ch_h + 10.0, slay.second.w, ch_h);
                    canvas.draw_sparkline(cpu_r, &self.demo_cpu_chart, self.cursor_pos, &palette, a);
                    canvas.draw_sparkline(xfer_r, &self.demo_xfer_chart, self.cursor_pos, &palette, a);
                }

                y += split_card_h + 16.0;

                // ---- 通用靠近放大滚动条 (LumaScrollBar: 纵向 + 横向) ----
                let sb_card_h = 186.0;
                let sb_card = RectF::new(gx, y + dy, gw, sb_card_h);
                draw_mid_card(&canvas, &mut self.card_rects, sb_card, a, &self.ripples);
                canvas.draw_text(
                    "通用滚动条 (LumaScrollBar) · 靠近自动放大、离开自动缩回 · 纵向与横向共用动效",
                    RectF::new(sb_card.x + 14.0, sb_card.y + 10.0, sb_card.w - 28.0, 18.0),
                    TextStyle::Caption,
                    palette.text_secondary.mul_alpha(a),
                );
                let inner_y = sb_card.y + 36.0;
                let inner_h = sb_card_h - 50.0;
                let half_w = ((sb_card.w - 40.0) * 0.5).max(120.0);

                // 左侧：纵向演示框
                let v_box = RectF::new(sb_card.x + 14.0, inner_y, half_w, inner_h);
                canvas.fill_rounded(v_box, 8.0, palette.card_bg.mul_alpha(0.75 * a));
                canvas.stroke_rounded(v_box, 8.0, 1.0, palette.card_border.mul_alpha(0.6 * a));
                let v_max = (20.0 * 24.0 - v_box.h).max(0.0);
                let v_off = self.demo_v_scroll_offset.clamp(0.0, v_max);
                let vm = ScrollMetrics::vertical(v_box, v_max, v_off);
                self.demo_v_scroll_metrics = vm;
                canvas.push_clip(v_box);
                for idx in 0..20usize {
                    let row_y = v_box.y + 8.0 + idx as f32 * 24.0 - v_off;
                    if row_y + 22.0 < v_box.y || row_y > v_box.bottom() { continue; }
                    let rr = RectF::new(v_box.x + 10.0, row_y, (v_box.w - 28.0).max(20.0), 20.0);
                    if idx % 2 == 0 {
                        canvas.fill_rounded(rr, 4.0, palette.card_hover.mul_alpha(0.35 * a));
                    }
                    canvas.draw_text(
                        &format!("纵向滚动条目 #{:02} · 靠近右侧边缘放大", idx + 1),
                        RectF::new(rr.x + 8.0, rr.y + 2.0, rr.w - 12.0, 16.0),
                        TextStyle::Caption,
                        palette.text_primary.mul_alpha(0.88 * a),
                    );
                }
                self.demo_v_scrollbar.draw_styled(&canvas, vm, palette.text_secondary, palette.accent, a);
                canvas.pop_clip();

                // 右侧：横向演示框
                let h_box = RectF::new(v_box.right() + 12.0, inner_y, half_w, inner_h);
                canvas.fill_rounded(h_box, 8.0, palette.card_bg.mul_alpha(0.75 * a));
                canvas.stroke_rounded(h_box, 8.0, 1.0, palette.card_border.mul_alpha(0.6 * a));
                let h_max = (12.0 * 110.0 - h_box.w).max(0.0);
                let h_off = self.demo_h_scroll_offset.clamp(0.0, h_max);
                let hm = ScrollMetrics::horizontal(h_box, h_max, h_off);
                self.demo_h_scroll_metrics = hm;
                canvas.push_clip(h_box);
                for idx in 0..12usize {
                    let col_x = h_box.x + 10.0 + idx as f32 * 110.0 - h_off;
                    if col_x + 100.0 < h_box.x || col_x > h_box.right() { continue; }
                    let cr = RectF::new(col_x, h_box.y + 12.0, 98.0, (h_box.h - 32.0).max(24.0));
                    canvas.fill_rounded(cr, 6.0, palette.card_hover.mul_alpha(0.45 * a));
                    canvas.stroke_rounded(cr, 6.0, 1.0, palette.card_border.mul_alpha(0.45 * a));
                    canvas.draw_text(
                        &format!("列 #{:02}", idx + 1),
                        RectF::new(cr.x + 10.0, cr.y + 10.0, cr.w - 20.0, 18.0),
                        TextStyle::Caption,
                        palette.text_primary.mul_alpha(0.9 * a),
                    );
                    canvas.draw_text(
                        "底部靠近放大",
                        RectF::new(cr.x + 10.0, cr.y + 34.0, cr.w - 20.0, 16.0),
                        TextStyle::Caption,
                        palette.text_secondary.mul_alpha(0.8 * a),
                    );
                }
                self.demo_h_scrollbar.draw_styled(&canvas, hm, palette.text_secondary, palette.accent, a);
                canvas.pop_clip();

                y += sb_card_h + 16.0;

                // ---- 共享侧栏导航行 (SideNavRow) ----
                let sn_card_h = 156.0;
                let sn_card = RectF::new(gx, y + dy, gw, sn_card_h);
                draw_mid_card(&canvas, &mut self.card_rects, sn_card, a, &self.ripples);
                canvas.draw_text(
                    "侧栏导航行 (SideNavRow) · 悬停弹簧 / 按下位移 / 视口裁剪 · 框内滚轮滚动",
                    RectF::new(sn_card.x + 14.0, sn_card.y + 10.0, sn_card.w - 28.0, 18.0),
                    TextStyle::Caption,
                    palette.text_secondary.mul_alpha(a),
                );
                let sn_vp = RectF::new(sn_card.x + 14.0, sn_card.y + 36.0, 236.0, 104.0);
                self.demo_side_nav_rect = sn_vp;
                canvas.fill_rounded(sn_vp, 8.0, palette.card_bg.mul_alpha(0.75 * a));
                canvas.stroke_rounded(sn_vp, 8.0, 1.0, palette.card_border.mul_alpha(0.6 * a));
                self.demo_side_nav_scroll = self.demo_side_nav_scroll.clamp(0.0, side_nav_demo_max_scroll(sn_vp.h));
                let sn_off = self.demo_side_nav_scroll;
                for (i, (label, icon)) in SIDE_NAV_DEMO.iter().enumerate() {
                    let bounds = RectF::new(
                        sn_vp.x + 8.0,
                        sn_vp.y + 4.0 + i as f32 * luma_ui::SIDE_NAV_ROW_STRIDE - sn_off,
                        (sn_vp.w - 16.0).max(0.0),
                        luma_ui::SIDE_NAV_ROW_HEIGHT,
                    );
                    let id = 8600 + i as u32;
                    let visible = luma_ui::SideNavRow::visible_rect(bounds, sn_vp);
                    let hovered = visible.is_some_and(|r| self.cursor_pos.is_some_and(|(cx, cy)| r.contains(cx, cy)));
                    let row = &mut self.demo_side_nav_rows[i];
                    row.set_hover(hovered);
                    row.set_pressed(self.pressed_id == Some(id) && hovered);
                    let spec = luma_ui::SideNavRowSpec {
                        label,
                        icon: *icon,
                        selected: self.demo_side_nav_selected == i,
                    };
                    if let Some(hit) = canvas.draw_side_nav_row(bounds, sn_vp, &spec, row, &palette, a) {
                        self.hits.push(HitRegion { id, rect: hit, action: Action::SelectSideNav(i), overlay: false });
                    }
                }
                canvas.draw_text(
                    "悬停此处预览下拉建议，移开收起",
                    RectF::new(
                        sn_vp.right() + 16.0,
                        sn_vp.y + 4.0,
                        (sn_card.right() - sn_vp.right() - 30.0).max(0.0),
                        18.0,
                    ),
                    TextStyle::Caption,
                    palette.text_muted.mul_alpha(a),
                );
                if sn_card.right()-sn_vp.right()>202. {
                    let ptr=self.cursor_pos.unwrap_or((-1.,-1.));
                    let area=RectF::new(sn_vp.right()+16.,sn_vp.y,(sn_card.right()-sn_vp.right()-30.).min(310.),sn_vp.h);
                    let labels=["搜索此文件夹".to_owned(),"最近修改".to_owned()];
                    self.demo_suggest.draw(&canvas,&palette,RectF::new(area.x,area.y+26.,area.w,0.),
                        if area.contains(ptr.0,ptr.1){&labels}else{&[]},0,None,false,true,ptr,false,false,
                        &self.demo_suggest_rows,&Default::default(),&Default::default(),|_,_|{});
                }
                y += sn_card_h + 16.0;
                {
                    use luma_ui::preference_group::{Item::*,PreferenceGroup};
                    let sample=[Section(luma_ui::LumaIcon::Folder,"文件夹选项".into(),"切换上方导航项目，预览开关反馈".into()),
                        Toggle("导航窗格","示例与导航选择关联",self.demo_side_nav_selected==0,()),
                        Views("视图预览",vec![("详细信息",true,()),("列表",false,()),("分栏",false,())])];
                    let area=RectF::new(gx,y+dy,gw,PreferenceGroup::height(&sample));
                    self.demo_preferences.draw(&canvas,&palette,area,area.y,self.cursor_pos.unwrap_or((-1.,-1.)),None,&sample,|_,_|{});
                    y+=area.h+16.;
                }
                {
                    let data=vec![vec!["地区".into(),"数量".into(),"季度".into()],vec!["上海".into(),(22+self.demo_sheet_page).to_string(),"春季".into()]];
                    let sheet=luma_ui::sheet_grid::Sheet{name:if self.demo_sheet_page==0{"计划"}else{"完成"},rows:data.len(),columns:data[0].len(),value:&|r,c|data[r][c].as_str(),page:self.demo_sheet_page,count:2,truncated:false,has_original:false};
                    let mut id=48500;
                    self.demo_grid.draw(&canvas,&palette,RectF::new(gx,y+dy,gw.min(420.),158.),sheet,self.demo_sheet_cursor,0.,
                        self.cursor_pos.unwrap_or((-1.,-1.)),self.pressed_id.and(self.cursor_pos),|rect,a|{
                            self.hits.push(HitRegion{id,rect,action:Action::DemoSheet(a),overlay:false});id+=1;
                        });
                    y+=174.;
                    for (rect, delta) in self.demo_pager.draw(&palette, self.pressed_id.and(self.cursor_pos),
                        &canvas, gx, gx+gw.min(420.), y+dy, self.demo_sheet_page, 2, self.cursor_pos.unwrap_or((-1.,-1.))) {
                        if let Some(page) = luma_ui::document::next_page(self.demo_sheet_page, 2, delta) {
                            let action = Action::DemoSheet(luma_ui::sheet_grid::Action::Sheet(page));
                            self.hits.push(HitRegion { id, rect, action, overlay: false });
                            id += 1;
                        }
                    }
                    y+=44.;
                }
                let mut id=28600;
                for (rect,action) in self.demo_view.sample(&canvas,&palette,RectF::new(gx,y+dy,gw.min(420.),204.),self.cursor_pos.unwrap_or((-1.,-1.))){
                    self.hits.push(HitRegion{id,rect,action:Action::DemoView(action),overlay:false});
                    id+=1;
                }
                y+=220.;
                let inspector = luma_ui::file_inspector::Inspector {
                    name: "旅行计划.pdf", kind: "PDF 文档", icon: luma_ui::LumaIcon::File,
                    stats: [("大小", "2.4 MiB"), ("扩展名", "PDF")],
                    fields: &[("位置", "文档"), ("修改时间", "2026/12/26 09:00")],
                };
                canvas.draw_file_inspector(RectF::new(gx,y+dy,gw.min(286.),288.),&inspector,&palette,a);
                y += 304.;
            }

            let total_h = (y + scroll_y - page_dy) - TOP_BAR_H + 36.0;
            self.scroll.set_max_scroll((total_h - (self.height_dip - TOP_BAR_H)).max(0.0));

            // Top-layer click ripple (strictly clipped inside the clicked button/control!)
            canvas.draw_ripples_for_layer(&self.ripples, RippleLayer::Top, &palette, ripple_scale);

            self.popover.draw(&canvas, &palette, viewport, None);

            canvas.pop_clip();

            // ---- HERO-MORPH MODAL SHEET (图7: Button flies to center & expands into Sheet!) ----
            if self.sheet_spring.value > 0.02 {
                let t = self.sheet_spring.value.clamp(0.0, 1.0);
                canvas.fill_rect(RectF::new(0.0, 0.0, self.width_dip, self.height_dip), Rgba::new(0.0, 0.0, 0.0, 0.48 * t));
                let target_r = RectF::new((self.width_dip - 460.0) * 0.5, (self.height_dip - 220.0) * 0.5, 460.0, 220.0);
                let cur_r = self.sheet_btn_rect.lerp(target_r, t);
                let cur_rad = btn_radius + (radius + 2.0 - btn_radius) * t;
                if self.sheet_open {
                    self.overlay_panel_rects.push((cur_r, cur_rad));
                }
                let bg = palette.accent.lerp(palette.card_bg, t);
                canvas.fill_rounded(cur_r, cur_rad, bg);
                canvas.stroke_rounded(cur_r, cur_rad, 1.2, palette.card_border_hover.mul_alpha(t));
                canvas.draw_proximity_reveal(cur_r, cur_rad, &palette, 1.0, false);

                let tx = cur_r.x + 22.0 * t + (cur_r.w * 0.5 - 78.0) * (1.0 - t);
                let ty = cur_r.y + 20.0 * t + (cur_r.h * 0.5 - 12.0) * (1.0 - t);
                canvas.draw_text("居中变形 Modal Sheet", RectF::new(tx, ty, cur_r.w - 44.0, 26.0), TextStyle::Title, palette.text_on_accent.lerp(palette.text_primary, t));

                if t > 0.35 {
                    let ba = ((t - 0.35) / 0.65).clamp(0.0, 1.0);
                    canvas.draw_text("触发按钮直接飞移至屏幕正中心并无缝放大，标题与正文连贯过渡。", RectF::new(cur_r.x + 22.0, cur_r.y + 64.0, cur_r.w - 44.0, 22.0), TextStyle::Body, palette.text_secondary.mul_alpha(ba));
                    canvas.draw_text("点击「收起」或按 Esc 键，窗口会平滑飞回原按钮位置。", RectF::new(cur_r.x + 22.0, cur_r.y + 92.0, cur_r.w - 44.0, 22.0), TextStyle::Caption, palette.text_muted.mul_alpha(ba));
                    let ok_r = RectF::new(cur_r.right() - 110.0, cur_r.bottom() - 52.0, 88.0, 34.0);
                    canvas.draw_button_rounded(ok_r, btn_radius, "收起", ButtonTone::Primary, &palette, self.hover_deck.hover_amount(950), 0.0, ba);
                    if self.sheet_open {
                        self.hits.push(HitRegion { id: 950, rect: ok_r, action: Action::CloseSheet, overlay: true });
                    }
                }
            }

            // ---- UNIFIED ADAPTIVE STATUS-BAR FLYOUT OVERLAYS (Per-Button Independent FlyoutContainers) ----
            let win_vp = RectF::new(TUNER_W, TOP_BAR_H, self.width_dip - TUNER_W, self.height_dip - TOP_BAR_H);
            let flyout_order: Vec<usize> = (0..4)
                .filter(|&fi| !self.shell_flyouts[fi].open)
                .chain((0..4).filter(|&fi| self.shell_flyouts[fi].open))
                .collect();
            for fi in flyout_order {
                let is_open_fi = self.shell_flyouts[fi].open;
                if let Some((fr, eff_dir, fa)) = canvas.draw_flyout_shell(&self.shell_flyouts[fi], win_vp, radius, &palette) {
                if is_open_fi {
                    self.overlay_panel_rects.push((fr, radius));
                }
                canvas.push_clip(fr);
                if fi == 0 {
                    use luma_ui::control_center::{ControlCenterAction as A, ControlLayout, ControlCenterExtras, CcTileVisual, view::render_luma_control_center_modular};
                    let mut nav=luma_ui::control_center::CenterNav::default();
                    let ids=["wifi".into(),"bluetooth".into(),"night_light".into(),"theme".into()];
                    let devices=["brightness".into(),"volume".into()];
                    let mut spans=luma_ui::control_center::grid::Saved::new();
                    if !self.cc_tiles[0]{spans.insert("wifi".into(),[0,0,1,2,0]);}
                    if !self.cc_tiles[1]{spans.insert("bluetooth".into(),[1,0,2,2,0]);}
                    let mut grid=luma_ui::control_center::grid::Board::resolve(fr.w,&ids,&devices,&spans,nav.sizes,0,false);
                    grid.animate(&mut self.cc_motion,&ids,&devices);
                    nav.board=Some(grid);
                    let layout = ControlLayout::new(fr.w,fr.h,4,1,true,false).with_nav(&nav);
                    let tiles: Vec<_> = [("wifi","Wi-Fi"),("bluetooth","蓝牙"),("night_light","夜间模式"),("theme","主题")].into_iter().enumerate().map(|(i,(id,label))| CcTileVisual {
                        id:id.into(), label:label.into(), glyph:String::new(), active:self.cc_tiles[i],
                        subtitle: if self.cc_tiles[i] {"已开启"} else {"已关闭"}.into()
                    }).collect();
                    let hovered = self.cursor_pos.and_then(|(x,y)|layout.hit(x-fr.x,y-fr.y)).map(|v|v.0).unwrap_or(A::None);
                    let extras = ControlCenterExtras {nav,media_label: ["雨后 · 钢琴","夜航 · 弦乐","风声 · 原野"][self.cc_media.0].into(),..Default::default()};
                    canvas.set_translation(fr.x,fr.y);
                    render_luma_control_center_modular(&canvas,&palette,fr.w,fr.h,&[("显示器亮度".into(),self.cc_brightness)],self.cc_volume,self.cc_muted,self.cc_media.1,
                        &Default::default(),&extras,&tiles,false,hovered,self.pressed_id.is_some()||self.dragging_slider.is_some(),fa,false,0,0.0,&Default::default(),None);
                    canvas.reset_transform();
                    if is_open_fi {
                        for (i,(action,region,_)) in layout.controls().into_iter().enumerate() {
                            let rect=region.translate(fr.x,fr.y);
                            match action {
                                A::VolumeSlider(_) => self.sliders.push(SliderRegion{id:19610,rect,kind:SliderKind::CcVolume}),
                                A::MonitorBrightnessSlider(..) => self.sliders.push(SliderRegion{id:19611,rect,kind:SliderKind::CcBrightness}),
                                _ => self.hits.push(HitRegion{id:19700+i as u32,rect,action:Action::ControlDemo(action),overlay:true})
                            }
                        }
                    }
                    canvas.pop_clip();
                    continue;
                }
                let hdr_title = match fi {
                    0 => "控制中心 · FlyoutContainer",
                    1 => "时钟与日历 · FlyoutContainer",
                    2 => "音量快捷 · FlyoutContainer",
                    _ => "托盘快捷列表 · FlyoutContainer",
                };
                canvas.draw_text(hdr_title, RectF::new(fr.x + 14.0, fr.y + 10.0, fr.w - 92.0, 20.0), TextStyle::BodyBold, palette.text_primary.mul_alpha(fa));
                canvas.draw_badge(RectF::new(fr.right() - 78.0, fr.y + 10.0, 66.0, 20.0), eff_dir.label(), palette.accent_soft, palette.accent, fa);

                match fi {
                    1 => {
                        canvas.draw_text("23:37:28", RectF::new(fr.x + 14.0, fr.y + 36.0, fr.w - 28.0, 26.0), TextStyle::Title, palette.accent.mul_alpha(fa));
                        canvas.draw_text("2026年12月10日 · 星期四", RectF::new(fr.x + 14.0, fr.y + 66.0, fr.w - 28.0, 18.0), TextStyle::Caption, palette.text_secondary.mul_alpha(fa));
                        let cell_w = (fr.w - 28.0) / 7.0;
                        for (di, d) in ["一", "二", "三", "四", "五", "六", "日"].into_iter().enumerate() {
                            canvas.draw_text_centered(d, RectF::new(fr.x + 14.0 + di as f32 * cell_w, fr.y + 92.0, cell_w, 18.0), TextStyle::Caption, palette.text_muted.mul_alpha(fa));
                        }
                        for day in 7..=20 {
                            let idx = (day - 7) as usize;
                            let r = RectF::new(fr.x + 14.0 + (idx % 7) as f32 * cell_w, fr.y + 114.0 + (idx / 7) as f32 * 30.0, cell_w - 4.0, 24.0);
                            if day == 10 {
                                canvas.fill_rounded(r, 6.0, palette.accent.mul_alpha(fa));
                            }
                            canvas.draw_text_centered(&day.to_string(), r, TextStyle::Badge, if day == 10 { palette.text_on_accent } else { palette.text_primary }.mul_alpha(fa));
                        }
                    }
                    2 => {
                        let v_disp = self.slider_springs[SliderKind::CcVolume.index()].value.clamp(0.0, 1.0);
                        draw_volume_icon(&canvas, fr.x + 24.0, fr.y + 58.0, 18.0, v_disp, palette.accent.mul_alpha(fa), palette.text_muted.mul_alpha(fa));
                        canvas.draw_progress(RectF::new(fr.x + 48.0, fr.y + 54.0, fr.w - 64.0, 8.0), v_disp, &palette, fa);
                        canvas.draw_text(&format!("主输出设备 · {:.0}%", v_disp * 100.0), RectF::new(fr.x + 48.0, fr.y + 70.0, fr.w - 64.0, 18.0), TextStyle::Caption, palette.text_secondary.mul_alpha(fa));
                    }
                    _ => {
                        for (i, item) in ["输入法：中文 (简体)", "网络：Wi-Fi 6E", "安全中心：已保护"].into_iter().enumerate() {
                            let rr = RectF::new(fr.x + 10.0, fr.y + 38.0 + i as f32 * 32.0, fr.w - 20.0, 28.0);
                            canvas.draw_list_row(rr, 6.0, item, None, true, false, &palette, 0.0, fa);
                        }
                    }
                }
                let close_r = RectF::new(fr.right() - 72.0, fr.bottom() - 34.0, 60.0, 24.0);
                canvas.draw_button_rounded(close_r, 6.0, "关闭", ButtonTone::Secondary, &palette, self.hover_deck.hover_amount(979), 0.0, fa);
                if is_open_fi {
                    self.hits.push(HitRegion { id: 979, rect: close_r, action: Action::CloseShellFlyout, overlay: true });
                }
                canvas.pop_clip();
                }
            }

            // ---- RIGHT-EDGE FULL-HEIGHT SLIDE-IN NOTIFICATION CENTER DRAWER OVERLAY ----
            if self.notif_drawer_spring.value > 0.01 {
                let dt_val = self.notif_drawer_spring.value.clamp(0.0, 1.08);
                let dim_a = (dt_val.min(1.0) * 0.42).clamp(0.0, 0.42);
                canvas.fill_rect(RectF::new(0.0, 0.0, self.width_dip, self.height_dip), Rgba::new(0.0, 0.0, 0.0, dim_a));
                let drawer_w = 404.0f32.min(self.width_dip - 40.0);
                let drawer_h = (self.height_dip - 28.0).max(240.0);
                let slide_offset = (1.0 - dt_val) * (drawer_w + 36.0);
                let dr = RectF::new(self.width_dip - drawer_w - 14.0 + slide_offset, 14.0, drawer_w, drawer_h);
                self.overlay_panel_rects.push((dr, radius + 4.0));
                canvas.draw_notification_center(dr, &mut self.demo_notif_center, self.cursor_pos, &palette, radius + 4.0, dt_val.min(1.0));
            }

            // ---- UNIFIED CONTEXT MENU OVERLAY (`LumaMenu`: 100% Identical across Dock, File Manager & Search) ----
            canvas.draw_luma_menu(&self.ctx_menu, radius, &palette);

            // ---- NEW P0/P1 OVERLAYS: LumaToastStack, LumaDialog, LumaTooltip ----
            let vp = RectF::new(0.0, 0.0, self.width_dip, self.height_dip);
            canvas.draw_toast_stack(vp, &self.demo_toast_stack, self.cursor_pos, &palette);
            canvas.draw_dialog(vp, &self.demo_dialog, self.cursor_pos, &palette);
            // Overlay-layer click ripple (renders ABOVE Popover, Modal Sheet, Flyout, Menu & Dialog!)
            canvas.draw_ripples_for_layer(&self.ripples, RippleLayer::Overlay, &palette, ripple_scale);
            if self.open_with.active() {
                self.open_with.draw(&canvas, vp, &palette, ripple_scale);
            } else {
                canvas.draw_tooltip(vp, &self.demo_tooltip, &palette);
            }

            if let Some(p)=&self.picker{p.draw(&canvas,&palette,self.width_dip,self.height_dip);}
            let _ = canvas.end_draw();
            self.canvas = Some(canvas);
        }
    }

    fn px_to_dip(px: i16, dpi: f32) -> f32 {
        px as f32 * 96.0 / dpi.max(96.0)
    }

    // ================= STANDALONE FLOATING PROPERTIES WINDOW =================
    unsafe extern "system" fn props_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if let Some(result) = luma_ui::touch::handle(hwnd, msg, wparam, lparam, luma_ui::touch::Mode::Tap) {
            return result;
        }
        match msg {
            WM_ERASEBKGND => return LRESULT(1),
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let _ = unsafe { BeginPaint(hwnd, &mut ps) };
                PROPS_WIN.with(|cell| {
                    if let Some(pw) = cell.borrow_mut().as_mut() {
                        let palette = LumaPalette::for_dark_mode(pw.dark_mode).with_accent(pw.accent);
                        if let Some(mut canvas) = pw.canvas.take() {
                            canvas.set_reveal(pw.cursor_pos, pw.tokens_snapshot.reveal_radius, pw.tokens_snapshot.reveal_intensity);
                            canvas.begin_draw(palette.window_bg);
                            let w = pw.width_dip;
                            let h = pw.height_dip;
                            let tabs = ["常规", "动效参数", "关于组件库"];
                            let tw = (w - 40.0) / 3.0;
                            for (i, lbl) in tabs.into_iter().enumerate() {
                                let r = RectF::new(16.0 + i as f32 * (tw + 4.0), 14.0, tw, 32.0);
                                pw.tab_rects[i] = r;
                                let tone = if pw.active_tab == i { ButtonTone::Primary } else { ButtonTone::Secondary };
                                canvas.draw_button_rounded(r, 8.0, lbl, tone, &palette, 0.0, 0.0, 1.0);
                            }
                            let body = RectF::new(16.0, 58.0, w - 32.0, h - 118.0);
                            canvas.draw_card_rounded(body, 10.0, &palette, 0.0, 0.0, 1.0);
                            match pw.active_tab {
                                0 => {
                                    canvas.draw_text("独立属性浮层窗口（类似 Explorer 属性）", RectF::new(body.x + 16.0, body.y + 16.0, body.w - 32.0, 22.0), TextStyle::Heading, palette.text_primary);
                                    canvas.draw_text("类型：独立原生 Win32 顶层浮窗 (DWM Mica + LumaCanvas)", RectF::new(body.x + 16.0, body.y + 48.0, body.w - 32.0, 20.0), TextStyle::Body, palette.text_secondary);
                                    canvas.draw_text("可自由拖动到主窗口之外，互不阻塞消息循环。", RectF::new(body.x + 16.0, body.y + 76.0, body.w - 32.0, 20.0), TextStyle::Body, palette.text_secondary);
                                }
                                1 => {
                                    let t = &pw.tokens_snapshot;
                                    canvas.draw_text(&format!("Stiffness = {:.0}   |   Damping = {:.0}", t.stiffness, t.damping), RectF::new(body.x + 16.0, body.y + 18.0, body.w - 32.0, 22.0), TextStyle::BodyBold, palette.accent);
                                    canvas.draw_text(&format!("Radius = {:.0}px   |   Reveal = {:.0}px ({:.0}%)", t.radius, t.reveal_radius, t.reveal_intensity * 100.0), RectF::new(body.x + 16.0, body.y + 48.0, body.w - 32.0, 22.0), TextStyle::Body, palette.text_secondary);
                                }
                                _ => {
                                    canvas.draw_text("luma-ui 统一组件库", RectF::new(body.x + 16.0, body.y + 18.0, body.w - 32.0, 22.0), TextStyle::Heading, palette.text_primary);
                                    canvas.draw_text("统一驱动 shell-host / luma-files / luma-settings / 未来任务管理器。", RectF::new(body.x + 16.0, body.y + 48.0, body.w - 32.0, 20.0), TextStyle::Body, palette.text_secondary);
                                }
                            }
                            let close_r = RectF::new(w - 104.0, h - 46.0, 88.0, 32.0);
                            pw.close_rect = close_r;
                            canvas.draw_button_rounded(close_r, 8.0, "确定", ButtonTone::Primary, &palette, 0.0, 0.0, 1.0);
                            let _ = canvas.end_draw();
                            pw.canvas = Some(canvas);
                        }
                    }
                });
                let _ = unsafe { EndPaint(hwnd, &ps) };
                return LRESULT(0);
            }
            WM_MOUSEMOVE => {
                let x_px = (lparam.0 & 0xFFFF) as i16;
                let y_px = ((lparam.0 >> 16) & 0xFFFF) as i16;
                PROPS_WIN.with(|cell| {
                    if let Some(pw) = cell.borrow_mut().as_mut() {
                        pw.cursor_pos = Some((px_to_dip(x_px, pw.dpi), px_to_dip(y_px, pw.dpi)));
                        let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
                    }
                });
                return LRESULT(0);
            }
            WM_LBUTTONUP => {
                let x_px = (lparam.0 & 0xFFFF) as i16;
                let y_px = ((lparam.0 >> 16) & 0xFFFF) as i16;
                let mut should_close = false;
                PROPS_WIN.with(|cell| {
                    if let Some(pw) = cell.borrow_mut().as_mut() {
                        let x = px_to_dip(x_px, pw.dpi);
                        let y = px_to_dip(y_px, pw.dpi);
                        for (i, r) in pw.tab_rects.iter().enumerate() {
                            if r.contains(x, y) {
                                pw.active_tab = i;
                                let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
                            }
                        }
                        if pw.close_rect.contains(x, y) {
                            should_close = true;
                        }
                    }
                });
                if should_close {
                    let _ = unsafe { DestroyWindow(hwnd) };
                }
                return LRESULT(0);
            }
            WM_DESTROY => {
                PROPS_WIN.with(|cell| {
                    *cell.borrow_mut() = None;
                });
                return LRESULT(0);
            }
            _ => {}
        }
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    fn open_standalone_props_window(owner: HWND, tokens: StudioTokens, accent: Rgba) {
        let existing = PROPS_WIN.with(|c| c.borrow().as_ref().map(|p| p.hwnd));
        if let Some(hwnd) = existing {
            unsafe { let _ = SetForegroundWindow(hwnd); }
            return;
        }
        unsafe {
            let hinst = GetModuleHandleW(None).unwrap_or_default();
            let cls = w!("LumaUiPropsFloatClass");
            let wc = WNDCLASSW {
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(props_wnd_proc),
                hIcon: luma_ui::application_icon().unwrap_or_default(),
                hInstance: hinst.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: cls,
                ..Default::default()
            };
            RegisterClassW(&wc);
            let Ok(hwnd) = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                cls,
                w!("属性 — LumaShell 组件浮层"),
                WS_POPUP | WS_CAPTION | WS_SYSMENU,
                220,
                180,
                460,
                320,
                Some(owner),
                None,
                Some(hinst.into()),
                None,
            ) else {
                return;
            };
            luma_ui::set_window_icons(hwnd);
            let dark: i32 = if tokens.dark_mode { 1 } else { 0 };
            let backdrop: i32 = 2;
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark as *const i32 as *const _, 4);
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, &backdrop as *const i32 as *const _, 4);

            let dpi = GetDpiForWindow(hwnd).max(96) as f32;
            let mut rc = RECT::default();
            let _ = GetClientRect(hwnd, &mut rc);
            let w_px = (rc.right - rc.left).max(1) as u32;
            let h_px = (rc.bottom - rc.top).max(1) as u32;
            let canvas = LumaCanvas::new(hwnd, w_px, h_px, dpi).ok();
            PROPS_WIN.with(|cell| {
                *cell.borrow_mut() = Some(PropsWindowState {
                    hwnd,
                    canvas,
                    width_dip: w_px as f32 * 96.0 / dpi,
                    height_dip: h_px as f32 * 96.0 / dpi,
                    dpi,
                    dark_mode: tokens.dark_mode,
                    accent,
                    active_tab: 0,
                    tokens_snapshot: tokens,
                    cursor_pos: None,
                    tab_rects: [RectF::default(); 3],
                    close_rect: RectF::default(),
                });
            });
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
    }

    // ================= MAIN STUDIO WINDOW PROC =================
    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        use luma_ui::touch::{self, Mode};
        let mode = touch::down_dip(hwnd, msg, wparam).and_then(|(x, y)| {
            STUDIO.with(|cell| {
                let guard = cell.try_borrow().ok()?;
                let st = guard.as_ref()?;
                if st.picker.is_some(){return Some(Mode::Drag);}
                Some(if st.open_with.active() || st.terminal_demo.panel.is_some() || st.demo_dialog.is_visible()
                    || st.popover.visible() || st.ctx_menu.is_visible() {
                    Mode::Scroll
                } else if st.slider_hit_test(x, y).is_some()
                    || (!st.is_point_in_overlay(x, y) && !st.sheet_open && !st.notif_drawer_open
                        && [st.demo_v_scroll_metrics, st.demo_h_scroll_metrics, st.demo_list_view.v_metrics, st.demo_list_view.h_metrics]
                            .into_iter().any(|m| m.is_scrollable() && m.hit_rect().contains(x, y)))
                {
                    Mode::Drag
                } else if st.demo_notif_center.hit_test_card(x, y).is_some() {
                    Mode::Horizontal
                } else { Mode::Context })
            })
        }).unwrap_or(Mode::Scroll);
        if let Some(result) = touch::handle(hwnd, msg, wparam, lparam, mode) { return result; }
        if luma_ui::color_picker::handles(msg) && STUDIO.with(|cell|{
            let Ok(mut guard)=cell.try_borrow_mut() else{return false};
            let Some(st)=guard.as_mut() else{return false};
            let Some(p)=st.picker.as_mut() else{return false};
            let (handled,event)=p.input(st.canvas.as_ref(),(st.width_dip,st.height_dip,st.dpi),msg,wparam,lparam,
                |s|{clipboard_set_text(hwnd,s);true},||clipboard_get_text(hwnd));
            if let Some(e)=event{
                if let luma_ui::color_picker::Event::Apply(rgb)=e{st.tokens.accent_rgb=Some(rgb);}
                p.close();if p.done(){st.picker=None;}
            }
            st.dirty=true;
            handled
        }){
            unsafe{
                if matches!(msg,WM_LBUTTONDOWN|WM_LBUTTONDBLCLK){let _=SetCapture(hwnd);}
                if msg==WM_LBUTTONUP{let _=ReleaseCapture();}
            }
            return LRESULT(0);
        }
        if msg == windows::Win32::UI::WindowsAndMessaging::WM_SETTINGCHANGE {
            luma_ui::set_os_reduce_motion(luma_ui::motion::query_os_reduce_motion());
        }
        match msg {
            WM_GETMINMAXINFO => {
                let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
                let mut rc = RECT {
                    right: (630 * dpi).div_ceil(96) as i32,
                    bottom: (274 * dpi).div_ceil(96) as i32,
                    ..Default::default()
                };
                let _ = unsafe { AdjustWindowRectExForDpi(&mut rc, WS_OVERLAPPEDWINDOW, false, WINDOW_EX_STYLE::default(), dpi) };
                let info = unsafe { &mut *(lparam.0 as *mut MINMAXINFO) };
                info.ptMinTrackSize.x = rc.right - rc.left;
                info.ptMinTrackSize.y = rc.bottom - rc.top;
                return LRESULT(0);
            }
            WM_ERASEBKGND => return LRESULT(1),
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let _ = unsafe { BeginPaint(hwnd, &mut ps) };
                STUDIO.with(|cell| {
                    if let Some(st) = cell.borrow_mut().as_mut() {
                        st.render();
                    }
                });
                let _ = unsafe { EndPaint(hwnd, &ps) };
                return LRESULT(0);
            }
            WM_SIZE => {
                let w_px = (lparam.0 & 0xFFFF) as u32;
                let h_px = ((lparam.0 >> 16) & 0xFFFF) as u32;
                let mut release = false;
                STUDIO.with(|cell| {
                    if let Some(st) = cell.borrow_mut().as_mut() {
                        if w_px > 0 && h_px > 0 {
                            st.width_dip = w_px as f32 * 96.0 / st.dpi.max(96.0);
                            st.height_dip = h_px as f32 * 96.0 / st.dpi.max(96.0);
                            if let Some(c) = &st.canvas {
                                c.resize(w_px, h_px, st.dpi);
                            }
                            if st.open_with.active() {
                                st.open_with.cancel_pointer();
                                release = true;
                            } else if st.demo_dialog.open {
                                st.demo_dialog.cancel_pointer();
                                release = true;
                            } else if let Some(panel) = &mut st.terminal_demo.panel {
                                release = panel.set_bounds(RectF::new(0., 0., st.width_dip, st.height_dip));
                            }
                            st.dirty = true;
                        }
                    }
                });
                if release && unsafe { GetCapture() == hwnd } {
                    let _ = unsafe { ReleaseCapture() };
                }
                return LRESULT(0);
            }
            WM_DPICHANGED => {
                luma_ui::set_window_icons(hwnd);
                let new_dpi = (wparam.0 & 0xFFFF) as f32;
                let mut release = false;
                STUDIO.with(|cell| {
                    if let Some(st) = cell.borrow_mut().as_mut() {
                        st.dpi = new_dpi.max(96.0);
                        let mut rc = RECT::default();
                        let _ = unsafe { GetClientRect(hwnd, &mut rc) };
                        let w_px = (rc.right - rc.left).max(1) as u32;
                        let h_px = (rc.bottom - rc.top).max(1) as u32;
                        st.width_dip = w_px as f32 * 96.0 / st.dpi;
                        st.height_dip = h_px as f32 * 96.0 / st.dpi;
                        if let Some(c) = &st.canvas {
                            c.resize(w_px, h_px, st.dpi);
                        }
                        if st.open_with.active() {
                            st.open_with.cancel_pointer();
                            release = true;
                        } else if st.demo_dialog.open {
                            st.demo_dialog.cancel_pointer();
                            release = true;
                        } else if let Some(panel) = &mut st.terminal_demo.panel {
                            release = panel.set_bounds(RectF::new(0., 0., st.width_dip, st.height_dip));
                        }
                        st.dirty = true;
                    }
                });
                if release && unsafe { GetCapture() == hwnd } {
                    let _ = unsafe { ReleaseCapture() };
                }
                return LRESULT(0);
            }
            WM_MOUSEMOVE => {
                let x_px = (lparam.0 & 0xFFFF) as i16;
                let y_px = ((lparam.0 >> 16) & 0xFFFF) as i16;
                STUDIO.with(|cell| {
                    if let Some(st) = cell.borrow_mut().as_mut() {
                        if !st.tracking_mouse {
                            let mut tme = TRACKMOUSEEVENT {
                                cbSize: core::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                                dwFlags: TME_LEAVE,
                                hwndTrack: hwnd,
                                dwHoverTime: 0,
                            };
                            let _ = unsafe { TrackMouseEvent(&mut tme) };
                            st.tracking_mouse = true;
                        }
                        let x = px_to_dip(x_px, st.dpi);
                        let y = px_to_dip(y_px, st.dpi);
                        st.cursor_pos = Some((x, y));
                        if st.open_with.active() {
                            st.open_with.pointer(x, y);
                            st.dirty = true;
                            return;
                        }
                        st.sample_dock(x, y, unsafe { windows::Win32::UI::WindowsAndMessaging::GetMessageTime() as u32 });
                        if st.popover.visible() {
                            let vp = st.popover_viewport();
                            st.popover.pointer_move(vp, x, y);
                            st.dirty = true;
                            return;
                        }
                        if let Some(panel) = &mut st.terminal_demo.panel {
                            panel.pointer_move(x, y);
                            st.dirty = true;
                            return;
                        }
                        if st.demo_dialog.is_visible() {
                            let vp = RectF::new(0., 0., st.width_dip, st.height_dip);
                            st.demo_dialog.pointer_move(vp, x, y);
                            st.dirty = true;
                            return;
                        }
                        if st.demo_notif_center.on_pointer_move(x, y) {
                            st.dirty = true;
                            if st.demo_notif_center.is_dragging() {
                                return;
                            }
                        }
                        if st.demo_tab_bar.on_pointer_move(x, y) {
                            st.dirty = true;
                            return;
                        }
                        if st.demo_split_pane.update_drag(st.demo_split_bounds, x, y) {
                            st.dirty = true;
                            return;
                        }
                        if let Some(off) = st.demo_v_scrollbar.move_to(st.demo_v_scroll_metrics, x, y) {
                            st.demo_v_scroll_offset = off;
                            st.dirty = true;
                            return;
                        }
                        if let Some(off) = st.demo_h_scrollbar.move_to(st.demo_h_scroll_metrics, x, y) {
                            st.demo_h_scroll_offset = off;
                            st.dirty = true;
                            return;
                        }
                        if st.demo_list_view.update_vscroll_drag(x, y) || st.demo_list_view.update_hscroll_drag(x) {
                            st.dirty = true;
                            return;
                        }
                        if st.demo_reorder_board.on_pointer_move(x, y) {
                            st.dirty = true;
                            return;
                        }
                        if let Some((k, r, txt, sc)) = st.demo_tooltip_targets.iter().find(|(_, r, _, _)| r.contains(x, y)) {
                            st.demo_tooltip.set_target(k, *r, txt.clone(), *sc);
                        } else if !st.demo_tooltip.active_key.is_empty() {
                            st.demo_tooltip.clear();
                        }
                        if let Some((kind, rect, start_x, mut dragged)) = st.dragging_slider {
                            if !dragged && (x - start_x).abs() > 3.0 {
                                dragged = true;
                                st.dragging_slider = Some((kind, rect, start_x, true));
                            }
                            if dragged {
                                let norm = (x - rect.x) / rect.w.max(1.0);
                                st.update_slider_value(kind, norm, true);
                            }
                            return;
                        }
                        if st.selecting_search && st.search_field.focused {
                            if let Some(c) = &st.canvas {
                                let local_x = x - (st.search_rect.x + 34.0);
                                st.search_field.caret = c.hit_test_text_char(&st.search_field.text, local_x);
                                st.search_field.blink_phase = 0.0;
                            }
                            st.dirty = true;
                            return;
                        }
                        if st.ctx_menu.open {
                            st.ctx_menu.update_hover(x, y);
                        }
                        let hit_id = st
                            .slider_hit_test(x, y)
                            .map(|s| s.id)
                            .or_else(|| st.hit_test(x, y).map(|i| st.hits[i].id));
                        st.hover_deck.set_hovered(hit_id);
                        // NEVER call st.render() synchronously here — mark dirty so VSync loop / WM_PAINT coalesces!
                        st.dirty = true;
                    }
                });
                return LRESULT(0);
            }
            WM_MOUSELEAVE => {
                STUDIO.with(|cell| {
                    if let Some(st) = cell.borrow_mut().as_mut() {
                        st.tracking_mouse = false;
                        st.cursor_pos = None;
                        st.dock_hover.leave();
                        st.demo_v_scrollbar.leave();
                        st.demo_h_scrollbar.leave();
                        st.demo_list_view.pointer_leave();
                        if st.open_with.active() {
                            st.open_with.leave();
                            st.dirty = true;
                            return;
                        }
                        if st.popover.visible() {
                            st.popover.leave();
                            st.dirty = true;
                            return;
                        }
                        if st.demo_dialog.is_visible() {
                            st.demo_dialog.leave();
                            st.dirty = true;
                            return;
                        }
                        if let Some(panel) = &mut st.terminal_demo.panel {
                            panel.leave();
                            st.dirty = true;
                            return;
                        }
                        if st.dragging_slider.is_none() {
                            // 保留捕获中的按下目标，松开时核对命中位置。
                            if unsafe { GetCapture() != hwnd } {
                                st.pressed_id = None;
                            }
                            st.hover_deck.set_hovered(None);
                            st.hover_deck.set_pressed(None);
                            st.dirty = true;
                        }
                    }
                });
                return LRESULT(0);
            }
            WM_LBUTTONDBLCLK | WM_LBUTTONDOWN => {
                let is_dbl = msg == WM_LBUTTONDBLCLK;
                let x_px = (lparam.0 & 0xFFFF) as i16;
                let y_px = ((lparam.0 >> 16) & 0xFFFF) as i16;
                let mut need_capture = false;
                STUDIO.with(|cell| {
                    if let Some(st) = cell.borrow_mut().as_mut() {
                        let x = px_to_dip(x_px, st.dpi);
                        let y = px_to_dip(y_px, st.dpi);
                        st.cursor_pos = Some((x, y));

                        if st.ctx_menu.dropdown_open() {
                            st.ctx_menu.update_hover(x, y);
                            st.dirty = true;
                            return;
                        }
                        if st.open_with.active() {
                            need_capture = st.open_with.press(x, y);
                            st.dirty = true;
                            return;
                        }
                        if st.popover.visible() {
                            if !is_dbl {
                                let vp = st.popover_viewport();
                                st.popover.set_click_feedback(st.tokens.ripple_strength, st.ripples.style);
                            need_capture = st.popover.press(vp, x, y);
                            }
                            st.dirty = true;
                            return;
                        }
                        if let Some(panel) = &mut st.terminal_demo.panel {
                            need_capture = panel.press(x, y);
                            st.terminal_demo.capturing = need_capture;
                            st.dirty = true;
                            return;
                        }

                        if st.demo_dialog.is_visible() {
                            let vp = RectF::new(0., 0., st.width_dip, st.height_dip);
                            need_capture = st.demo_dialog.press(vp, x, y);
                            st.dirty = true;
                            return;
                        }

                        // Double-click inside Search Field selects all; EVERYWHERE ELSE processes as normal click so rapid clicks are NEVER swallowed!
                        if is_dbl && st.search_rect.contains(x, y) && !st.sheet_open && !st.ctx_menu.open {
                            st.search_field.set_focused(true);
                            st.search_field.select_all();
                            st.sync_ime_position();
                            st.dirty = true;
                            return;
                        }

                        // Proper focus blur when clicking anywhere outside search field
                        if !st.search_rect.contains(x, y) && !st.ctx_menu.open {
                            st.search_field.set_focused(false);
                        }

                        let vp = RectF::new(0.0, 0.0, st.width_dip, st.height_dip);
                        if let Some(th) = st.demo_toast_stack.hit_test(vp, x, y) {
                            match th.kind {
                                ToastHitKind::Close => st.demo_toast_stack.dismiss(th.id),
                                ToastHitKind::Body => {
                                    let title = st
                                        .demo_toast_stack
                                        .find(th.id)
                                        .map(|t| t.title.clone())
                                        .unwrap_or_else(|| "应用".to_string());
                                    st.toast = format!("已从右下角通知直接打开：{title}");
                                    st.demo_toast_stack.dismiss(th.id);
                                }
                                ToastHitKind::Action => {
                                    let title = st
                                        .demo_toast_stack
                                        .find(th.id)
                                        .map(|t| t.title.clone())
                                        .unwrap_or_else(|| "通知".to_string());
                                    st.toast = format!("已触发通知操作：{title}");
                                    st.demo_toast_stack.dismiss(th.id);
                                }
                            }
                            st.dirty = true;
                            return;
                        }
                        if !st.ctx_menu.open && st.demo_notif_center.on_pointer_down(x, y) {
                            need_capture = true;
                            st.dirty = true;
                            return;
                        }
                        let overlay_blocks_page = st.is_point_in_overlay(x, y) || st.sheet_open || st.ctx_menu.open || st.popover.visible() || st.notif_drawer_open;
                        if !overlay_blocks_page && st.demo_tab_bar.on_pointer_down(x, y) {
                            need_capture = true;
                            st.dirty = true;
                            return;
                        }
                        if !overlay_blocks_page {
                            if let Some(off) = st.demo_v_scrollbar.press(st.demo_v_scroll_metrics, x, y) {
                                st.demo_v_scroll_offset = off;
                                need_capture = true;
                                st.dirty = true;
                                return;
                            }
                            if let Some(off) = st.demo_h_scrollbar.press(st.demo_h_scroll_metrics, x, y) {
                                st.demo_h_scroll_offset = off;
                                need_capture = true;
                                st.dirty = true;
                                return;
                            }
                            if st.demo_list_view.v_metrics.is_scrollable()
                                && st.demo_list_view.v_metrics.hit_rect().contains(x, y)
                                && st.demo_list_view.begin_vscroll_drag(x, y)
                            {
                                need_capture = true;
                                st.dirty = true;
                                return;
                            }
                            if st.demo_list_view.h_metrics.is_scrollable()
                                && st.demo_list_view.h_metrics.hit_rect().contains(x, y)
                                && st.demo_list_view.begin_hscroll_drag(x)
                            {
                                need_capture = true;
                                st.dirty = true;
                                return;
                            }
                        }
                        if !overlay_blocks_page && st.demo_split_pane.begin_drag(st.demo_split_bounds, x, y) {
                            need_capture = true;
                            st.dirty = true;
                            return;
                        }
                        // Live drag-and-drop on LumaReorderBoard (exact grab offset & exact landing!)
                        if !overlay_blocks_page && st.demo_reorder_board.on_pointer_down(x, y) {
                            need_capture = true;
                            st.dirty = true;
                            return;
                        }
                        // Clicking a slider track smoothly spring-animates to the clicked position (`snap = false`)!
                        if let Some(sr) = st.slider_hit_test(x, y) {
                            st.dragging_slider = Some((sr.kind, sr.rect, x, false));
                            need_capture = true;
                            let norm = (x - sr.rect.x) / sr.rect.w.max(1.0);
                            st.update_slider_value(sr.kind, norm, false);
                            return;
                        }

                        if st.search_rect.contains(x, y) && !overlay_blocks_page {
                            st.search_field.set_focused(true);
                            if let Some(c) = &st.canvas {
                                let idx = c.hit_test_text_char(&st.search_field.text, x - (st.search_rect.x + 34.0));
                                st.search_field.caret = idx;
                                if !is_key_down(VK_SHIFT.0 as i32) {
                                    st.search_field.anchor = idx;
                                }
                                st.search_field.blink_phase = 0.0;
                            }
                            st.selecting_search = true;
                            st.sync_ime_position();
                            need_capture = true;
                            st.dirty = true;
                            return;
                        }

                        // 4-Layer Rounded-Corner-Clipped Hold-to-White Water-Fill Ripple Pool
                        let hit_idx = st.hit_test(x, y);
                        if !overlay_blocks_page && (st.dock_pill_rect.contains(x, y)
                            || hit_idx.is_some_and(|i| matches!(st.hits[i].action, Action::FocusDockApp(_))))
                        {
                            if let Some(i) = hit_idx {
                                st.pressed_id = Some(st.hits[i].id);
                                need_capture = true;
                            }
                        } else if let Some(hit_idx) = hit_idx {
                            let h = &st.hits[hit_idx];
                            st.pressed_id = Some(h.id);
                            st.hover_deck.set_pressed(Some(h.id));
                            if let Some(&(ctrl_r, ctrl_rad)) = st.ripple_bounds_map.get(&h.id) {
                                if ctrl_r.contains(x, y) {
                                    // Clicked directly inside the real visual control (toggle pill / checkbox / radio / swatch / disclosure card)
                                    let max_r = ctrl_r.w.max(ctrl_r.h) * 1.1;
                                    let layer = if h.overlay { RippleLayer::Overlay } else { RippleLayer::Top };
                                    st.ripples.trigger_layered(x, y, max_r, layer, ctrl_r.x, ctrl_r.y, ctrl_r.w, ctrl_r.h, ctrl_rad);
                                } else if let Some(&cr) = st.card_rects.iter().rev().find(|r| r.contains(x, y)) {
                                    // Clicked unboxed text label belonging to the underlying card layer -> ripple spreads across the entire card panel!
                                    let max_r = cr.w.max(cr.h) * 0.85;
                                    st.ripples.trigger_layered(x, y, max_r, RippleLayer::Mid, cr.x, cr.y, cr.w, cr.h, st.tokens.radius);
                                } else {
                                    st.ripples.trigger_layered(x, y, 160.0, RippleLayer::Base, TUNER_W, TOP_BAR_H, st.width_dip - TUNER_W, st.height_dip - TOP_BAR_H, 0.0);
                                }
                            } else {
                                let rad = if h.rect.h <= 30.0 {
                                    (h.rect.h * 0.5).min(st.tokens.radius)
                                } else {
                                    (st.tokens.radius - 2.0).max(4.0)
                                };
                                let max_r = h.rect.w.max(h.rect.h) * 1.1;
                                let layer = if h.overlay { RippleLayer::Overlay } else { RippleLayer::Top };
                                st.ripples.trigger_layered(x, y, max_r, layer, h.rect.x, h.rect.y, h.rect.w, h.rect.h, rad);
                            }
                            st.ripple_captured = true;
                            need_capture = true;
                        } else if let Some((pr, prad)) = st.hit_overlay_panel(x, y) {
                            // Strictly intercept interior overlay click: ripple renders ON TOP of overlay, never underneath!
                            let max_r = pr.w.max(pr.h) * 1.1;
                            st.ripples.trigger_layered(x, y, max_r, RippleLayer::Overlay, pr.x, pr.y, pr.w, pr.h, prad);
                            st.ripple_captured = true;
                            need_capture = true;
                        } else if !overlay_blocks_page {
                            if let Some(&cr) = st.card_rects.iter().rev().find(|r| r.contains(x, y)) {
                                let max_r = cr.w.max(cr.h) * 0.6;
                                st.ripples.trigger_layered(x, y, max_r, RippleLayer::Mid, cr.x, cr.y, cr.w, cr.h, st.tokens.radius);
                                st.ripple_captured = true;
                                need_capture = true;
                            } else if x >= TUNER_W {
                                st.ripples.trigger_layered(x, y, 160.0, RippleLayer::Base, TUNER_W, TOP_BAR_H, st.width_dip - TUNER_W, st.height_dip - TOP_BAR_H, 0.0);
                                st.ripple_captured = true;
                                need_capture = true;
                            }
                        }
                        st.dirty = true;
                    }
                });
                if need_capture {
                    unsafe { let _ = SetCapture(hwnd); }
                }
                return LRESULT(0);
            }
            WM_IME_STARTCOMPOSITION | WM_IME_COMPOSITION => {
                STUDIO.with(|cell| {
                    if let Some(st) = cell.borrow().as_ref() {
                        st.sync_ime_position();
                    }
                });
                return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
            }
            WM_CAPTURECHANGED | WM_KILLFOCUS | WM_CANCELMODE => {
                // If we ourselves are acquiring capture, do not release active ripples.
                if msg == WM_CAPTURECHANGED && lparam.0 == hwnd.0 as isize {
                    return LRESULT(0);
                }
                STUDIO.with(|cell| {
                    if let Ok(mut guard) = cell.try_borrow_mut()
                        && let Some(st) = guard.as_mut()
                    {
                        if st.open_with.active() {
                            st.open_with.cancel_pointer();
                            st.dirty = true;
                            return;
                        }
                        if st.popover.visible() {
                            st.popover.cancel_press();
                            if msg != WM_CAPTURECHANGED {
                                st.popover.close();
                            }
                            st.dirty = true;
                            return;
                        }
                        if st.demo_dialog.is_visible() {
                            st.demo_dialog.cancel_pointer();
                            if msg == WM_KILLFOCUS && st.demo_dialog.tone == luma_ui::DialogTone::Warning {
                                st.demo_dialog.close();
                            }
                            st.dirty = true;
                            return;
                        }
                        if let Some(panel) = &mut st.terminal_demo.panel {
                            if msg == WM_CAPTURECHANGED && !st.terminal_demo.capturing {
                                return;
                            }
                            st.terminal_demo.capturing = false;
                            panel.cancel_pointer();
                            if msg == WM_KILLFOCUS {
                                st.cursor_pos = None;
                            }
                            st.dirty = true;
                            return;
                        }
                        st.demo_v_scrollbar.release();
                        st.demo_h_scrollbar.release();
                        st.demo_list_view.end_vscroll_drag();
                        st.demo_list_view.end_hscroll_drag();
                        st.dragging_slider = None;
                        st.ripple_captured = false;
                        st.ripples.release_all();
                        st.pressed_id = None;
                        st.hover_deck.set_pressed(None);
                        st.dirty = true;
                    }
                });
                if msg != WM_CAPTURECHANGED && unsafe { GetCapture() == hwnd } {
                    let _ = unsafe { ReleaseCapture() };
                }
                return LRESULT(0);
            }
            WM_LBUTTONUP => {
                let x_px = (lparam.0 & 0xFFFF) as i16;
                let y_px = ((lparam.0 >> 16) & 0xFFFF) as i16;
                let mut need_release = false;
                STUDIO.with(|cell| {
                    if let Some(st) = cell.borrow_mut().as_mut() {
                        if st.open_with.active() {
                            need_release = unsafe { GetCapture() == hwnd };
                            st.open_with.release(px_to_dip(x_px, st.dpi), px_to_dip(y_px, st.dpi), need_release, &mut st.toast);
                            st.sync_ime_position();
                            st.dirty = true;
                            return;
                        }
                        if st.popover.visible() {
                            let vp = st.popover_viewport();
                            let (x, y) = (px_to_dip(x_px, st.dpi), px_to_dip(y_px, st.dpi));
                            need_release = unsafe { GetCapture() == hwnd };
                            if !need_release {
                                st.popover.cancel_press();
                            } else if let Some(event) = st.popover.release(vp, x, y) {
                                st.on_popover(event);
                            }
                            st.dirty = true;
                            return;
                        }
                        if let Some(panel) = &mut st.terminal_demo.panel {
                            let x = px_to_dip(x_px, st.dpi);
                            let y = px_to_dip(y_px, st.dpi);
                            need_release = unsafe { GetCapture() == hwnd };
                            st.terminal_demo.capturing = false;
                            if let Some(event) = panel.release(x, y) {
                                st.toast = st.terminal_demo.finish(event).to_owned();
                            }
                            st.dirty = true;
                            return;
                        }
                        if st.demo_dialog.is_visible() {
                            let vp = RectF::new(0., 0., st.width_dip, st.height_dip);
                            let (x, y) = (px_to_dip(x_px, st.dpi), px_to_dip(y_px, st.dpi));
                            need_release = unsafe { GetCapture() == hwnd };
                            if !need_release {
                                st.demo_dialog.cancel_pointer();
                            } else if let Some(hit) = st.demo_dialog.release(vp, x, y) {
                                st.finish_dialog(hit);
                            }
                            st.dirty = true;
                            return;
                        }
                        st.ripples.release_all();
                        if st.ripple_captured {
                            st.ripple_captured = false;
                            need_release = true;
                        }
                        let x_nc = px_to_dip(x_px, st.dpi);
                        let y_nc = px_to_dip(y_px, st.dpi);
                        let was_nc_drag = st.demo_notif_center.is_dragging();
                        let nc_accent = st.tokens.accent_color();
                        let nc_ev = st.demo_notif_center.on_pointer_up(x_nc, y_nc, nc_accent);
                        if was_nc_drag || !matches!(nc_ev, NotifEvent::None) {
                            if was_nc_drag {
                                need_release = true;
                            }
                            st.handle_notif_event(nc_ev);
                            st.pressed_id = None;
                            st.hover_deck.set_pressed(None);
                            st.dirty = true;
                            return;
                        }
                        if st.demo_tab_bar.on_pointer_up() {
                            need_release = true;
                            st.dirty = true;
                            return;
                        }
                        if st.demo_split_pane.end_drag() {
                            need_release = true;
                            st.dirty = true;
                            return;
                        }
                        if st.demo_v_scrollbar.dragging() || st.demo_h_scrollbar.dragging() {
                            st.demo_v_scrollbar.release();
                            st.demo_h_scrollbar.release();
                            need_release = true;
                            st.dirty = true;
                            return;
                        }
                        if st.demo_list_view.end_vscroll_drag() || st.demo_list_view.end_hscroll_drag() {
                            need_release = true;
                            st.dirty = true;
                            return;
                        }
                        if st.demo_reorder_board.on_pointer_up() {
                            need_release = true;
                            st.dirty = true;
                            return;
                        }
                        if st.dragging_slider.take().is_some() {
                            need_release = true;
                            st.dirty = true;
                            return;
                        }
                        if st.selecting_search {
                            st.selecting_search = false;
                            need_release = true;
                            st.dirty = true;
                            return;
                        }
                        let x = px_to_dip(x_px, st.dpi);
                        let y = px_to_dip(y_px, st.dpi);
                        // Unified LumaMenu click handling: clicking submenu parent ("打开方式") pins it open!
                        if st.ctx_menu.open {
                            st.pressed_id = None;
                            st.hover_deck.set_pressed(None);
                            match st.ctx_menu.handle_click(x, y) {
                                MenuClickResult::Action(cmd) => {
                                    st.execute_action(Action::ContextMenuCmd(cmd));
                                }
                                MenuClickResult::KeepOpen | MenuClickResult::Outside => {
                                    st.dirty = true;
                                }
                            }
                            return;
                        }
                        let action = st.hit_test(x, y).and_then(|i| {
                            if Some(st.hits[i].id) == st.pressed_id {
                                Some(st.hits[i].action.clone())
                            } else {
                                None
                            }
                        });
                        st.pressed_id = None;
                        st.hover_deck.set_pressed(None);
                        if let Some(act) = action {
                            st.execute_action(act);
                        } else {
                            // Only dismiss open floating overlays when clicking OUTSIDE them;
                            // clicking inside Popover / Popup / Flyout body NEVER penetrates or closes it!
                            if !st.is_point_in_overlay(x, y) {
                                if st.shell_flyouts.iter().any(|f| f.open) {
                                    for fl in &mut st.shell_flyouts { fl.close(); }
                                }
                                if st.notif_drawer_open {
                                    st.notif_drawer_open = false;
                                    st.notif_drawer_spring.set_target(0.0);
                                }
                            }
                            st.dirty = true;
                        }
                    }
                });
                if need_release {
                    let _ = unsafe { ReleaseCapture() };
                }
                return LRESULT(0);
            }
            WM_RBUTTONUP => {
                let x_px = (lparam.0 & 0xFFFF) as i16;
                let y_px = ((lparam.0 >> 16) & 0xFFFF) as i16;
                STUDIO.with(|cell| {
                    if let Some(st) = cell.borrow_mut().as_mut() {
                        let x = px_to_dip(x_px, st.dpi);
                        let y = px_to_dip(y_px, st.dpi);
                        if st.open_with.active() {
                            return;
                        }
                        if st.popover.visible() {
                            return;
                        }
                        if st.terminal_demo.panel.is_some() || st.demo_dialog.is_visible() {
                            return;
                        }
                        if let Some(hit) = st.demo_notif_center.hit_test_card(x, y) {
                            let vp = RectF::new(0.0, 0.0, st.width_dip, st.height_dip);
                            let mut items = vec![
                                LumaMenuItem::action_owned(format!("nc_open:{}", hit.id), format!("打开「{}」", hit.app), "Enter"),
                            ];
                            if hit.group_count > 1 {
                                let glbl = if hit.group_expanded {
                                    format!("折叠「{}」分组 ({} 条)", hit.app, hit.group_count)
                                } else {
                                    format!("展开「{}」分组 ({} 条)", hit.app, hit.group_count)
                                };
                                items.push(LumaMenuItem::action_owned(format!("nc_toggle_group:{}", hit.app), glbl, ""));
                            }
                            items.push(LumaMenuItem::separator());
                            items.push(LumaMenuItem::action_owned(format!("nc_copy:{}", hit.id), "复制通知内容", "Ctrl+C"));
                            items.push(LumaMenuItem::danger_owned(format!("nc_dismiss:{}", hit.id), "清除此条通知", "Del"));
                            if hit.group_count > 1 {
                                items.push(LumaMenuItem::danger_owned(
                                    format!("nc_clear_group:{}", hit.app),
                                    format!("清除「{}」全部 ({} 条)", hit.app, hit.group_count),
                                    "",
                                ));
                            }
                            st.ctx_menu.show(x, y, vp, format!("{} · 通知操作", hit.app), items);
                            st.dirty = true;
                        } else if st.search_rect.contains(x, y) {
                            st.search_field.set_focused(true);
                            st.execute_action(Action::ShowUnifiedMenu(x, y, 0));
                        } else if st.dock_pill_rect.contains(x, y) {
                            st.execute_action(Action::ShowUnifiedMenu(x, y, 1));
                        } else if x >= TUNER_W && y >= TOP_BAR_H {
                            st.execute_action(Action::ShowUnifiedMenu(x, y, 2));
                        }
                    }
                });
                return LRESULT(0);
            }
            WM_MOUSEWHEEL => {
                let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as f32;
                STUDIO.with(|cell| {
                    if let Some(st) = cell.borrow_mut().as_mut() {
                        let pan = touch::scroll_dip(hwnd);
                        let pos = touch::client_point(hwnd).map(|(x,y)| {
                            (x as f32 * 96. / st.dpi, y as f32 * 96. / st.dpi)
                        }).or(st.cursor_pos);
                        if st.open_with.active() {
                            st.open_with.wheel(delta);
                            st.dirty = true;
                            return;
                        }
                        if st.popover.visible() {
                            return;
                        }
                        if st.demo_dialog.is_visible() {
                            return;
                        }
                        if let Some(panel) = &mut st.terminal_demo.panel {
                            panel.wheel(delta as i32);
                            st.dirty = true;
                            return;
                        }
                        // If an ultra-long LumaMenu is open under the cursor, scroll the menu panel!
                        if let Some((cx, cy)) = pos
                            && st.ctx_menu.handle_wheel(cx, cy, -delta * 0.55)
                        {
                            st.dirty = true;
                            return;
                        }
                        if st.ctx_menu.dropdown_open() { return; }
                        // 图3: Hovering over Stepper -> mouse wheel increments/decrements Stepper!
                        if let Some((cx, cy)) = pos
                            && pan.is_none() && st.stepper_rect.contains(cx, cy)
                        {
                            let step = if delta > 0.0 { 1 } else { -1 };
                            st.execute_action(Action::StepDelta(step));
                            return;
                        }
                        if let Some((cx, cy)) = pos
                            && pan.is_none() && cy >= TOP_BAR_H
                            && st.demo_side_nav_rect.contains(cx, cy)
                        {
                            st.demo_side_nav_scroll = side_nav_demo_wheel(st.demo_side_nav_scroll, delta, st.demo_side_nav_rect.h);
                            st.dirty = true;
                            return;
                        }
                        if let Some((cx, cy)) = pos
                            && st.demo_notif_center.on_wheel(cx, cy, -delta * 0.55)
                        {
                            st.dirty = true;
                            return;
                        }
                        if let Some((cx, cy)) = pos
                            && st.list_view_rect.contains(cx, cy)
                        {
                            st.demo_list_view.scroll.scroll_by(-delta * 0.55);
                        } else if let Some((cx, cy)) = pos
                            && st.start_list_rect.contains(cx, cy)
                        {
                            st.start_scroll.scroll_by(-delta * 0.55);
                        } else {
                            if let Some(dy) = pan {
                                let raw = st.scroll.offset() - dy;
                                if raw <= 0. || raw >= st.scroll.max_scroll { touch::stop_scroll(hwnd); }
                                st.scroll.jump_to(raw);
                            } else { st.scroll.scroll_by(-delta * 0.72); }
                        }
                        st.dirty = true;
                    }
                });
                return LRESULT(0);
            }
            WM_CHAR => {
                let ch = char::from_u32(wparam.0 as u32);
                STUDIO.with(|cell| {
                    if let Some(st) = cell.borrow_mut().as_mut() {
                        if st.open_with.active() {
                            if let Some(ch) = ch { st.open_with.input(ch); }
                            st.sync_ime_position();
                            st.dirty = true;
                            return;
                        }
                        if st.popover.visible() {
                            return;
                        }
                        if st.terminal_demo.panel.is_some() || st.demo_dialog.is_visible() {
                            return;
                        }
                        if let Some(c) = ch {
                            if st.rename_field.focused {
                                if c == '\r' {
                                    st.commit_tag_rename(false);
                                } else if c == '\u{8}' {
                                    st.rename_field.backspace();
                                    st.reflow_tags();
                                } else if !c.is_control() {
                                    st.rename_field.insert_char(c);
                                    st.reflow_tags();
                                }
                                st.sync_ime_position();
                                st.dirty = true;
                            } else if st.search_field.focused {
                                if c == '\u{8}' {
                                    st.search_field.backspace();
                                } else if !c.is_control() {
                                    st.search_field.insert_char(c);
                                }
                                st.sync_ime_position();
                                st.dirty = true;
                            }
                        }
                    }
                });
                return LRESULT(0);
            }
            WM_KEYDOWN => {
                let vk = wparam.0;
                let ctrl = is_key_down(VK_CONTROL.0 as i32);
                let shift = is_key_down(VK_SHIFT.0 as i32);
                let mut need_release = false;
                STUDIO.with(|cell| {
                    if let Some(st) = cell.borrow_mut().as_mut() {
                        if st.ctx_menu.dropdown_open() {
                            if let Some(cmd) = st.ctx_menu.dropdown_key(vk as u16, lparam.0 & (1 << 30) != 0) {
                                st.execute_action(Action::ContextMenuCmd(cmd));
                            }
                            st.dirty = true;
                            return;
                        }
                        if st.open_with.active() {
                            if vk == 0x1B { need_release = unsafe { GetCapture() == hwnd }; }
                            st.open_with.key(vk as u16, shift, &mut st.toast);
                            st.sync_ime_position();
                            st.dirty = true;
                            return;
                        }
                        if st.popover.visible() {
                            if let Some(event) = st.popover.key(vk as u16, shift, lparam.0 & (1 << 30) != 0) {
                                need_release = unsafe { GetCapture() == hwnd };
                                st.on_popover(event);
                            }
                            st.dirty = true;
                            return;
                        }
                        if let Some(panel) = &mut st.terminal_demo.panel {
                            if vk == 0x1B && st.terminal_demo.capturing {
                                st.terminal_demo.capturing = false;
                                need_release = unsafe { GetCapture() == hwnd };
                            }
                            if let Some(event) = panel.key(vk as u32, ctrl, shift) {
                                need_release = unsafe { GetCapture() == hwnd };
                                st.toast = st.terminal_demo.finish(event).to_owned();
                            }
                            st.dirty = true;
                            return;
                        }
                        if st.demo_dialog.is_visible() {
                            if let Some(hit) = st.demo_dialog.key(vk as u32, lparam.0 & (1 << 30) != 0) {
                                need_release = unsafe { GetCapture() == hwnd };
                                st.finish_dialog(hit);
                            }
                            return;
                        }
                        if matches!(vk,0x1B|0x0D) && !st.has_any_overlay() && !st.notif_drawer_open {
                            let accept=vk==0x0D;
                            let action = if st.panel_demo == PanelDemo::Confirm {
                                Some(if accept { Action::CommitPanel } else { Action::ShowPanel(PanelDemo::Detail) })
                            } else if st.desktop_demo == PanelDemo::Confirm {
                                Some(if accept { Action::CommitDesktop } else { Action::DesktopDemo(PanelDemo::Detail) })
                            } else {None};
                            if let Some(action)=action {
                                if lparam.0 & (1 << 30) == 0 {st.execute_action(action);}
                                return;
                            }
                        }
                        if ctrl && vk == 0xBC && !st.has_any_overlay() && !st.notif_drawer_open
                            && unsafe { GetCapture() != hwnd }
                        {
                            st.execute_action(Action::SelectCategory(TERMINAL_DEMO));
                            return;
                        }
                        if vk == 0x1B {
                            if st.rename_field.focused {
                                st.commit_tag_rename(true);
                            } else if st.sheet_open {
                                st.execute_action(Action::CloseSheet);
                            } else if st.ctx_menu.open {
                                st.ctx_menu.close();
                            } else if st.notif_drawer_open {
                                st.execute_action(Action::ToggleNotifDrawer);
                            } else if st.shell_flyouts.iter().any(|f| f.open) {
                                for fl in &mut st.shell_flyouts { fl.close(); }
                            } else if st.search_field.focused {
                                st.search_field.set_focused(false);
                            }
                            st.dirty = true;
                            return;
                        }

                        if st.rename_field.focused {
                            match vk {
                                0x0D => st.commit_tag_rename(false),
                                0x25 => st.rename_field.move_left(shift),
                                0x27 => st.rename_field.move_right(shift),
                                0x2E => st.rename_field.delete_forward(),
                                _ => {}
                            }
                            st.dirty = true;
                            return;
                        }

                        if st.search_field.focused {
                            if ctrl {
                                match vk {
                                    0x41 => st.search_field.select_all(), // Ctrl+A
                                    0x43 => {
                                        let s = st.search_field.selected_text();
                                        clipboard_set_text(hwnd, &s);
                                    }
                                    0x58 => {
                                        let s = st.search_field.selected_text();
                                        clipboard_set_text(hwnd, &s);
                                        st.search_field.delete_selection();
                                    }
                                    0x56 => {
                                        if let Some(s) = clipboard_get_text(hwnd) {
                                            st.search_field.insert_str(&s);
                                        }
                                    }
                                    _ => {}
                                }
                            } else {
                                match vk {
                                    0x25 => st.search_field.move_left(shift),
                                    0x27 => st.search_field.move_right(shift),
                                    0x24 => st.search_field.move_home(shift),
                                    0x23 => st.search_field.move_end(shift),
                                    0x2E => st.search_field.delete_forward(),
                                    _ => {}
                                }
                            }
                            st.sync_ime_position();
                            st.dirty = true;
                        }
                    }
                });
                if need_release {
                    let _ = unsafe { ReleaseCapture() };
                }
                return LRESULT(0);
            }
            WM_DESTROY => {
                unsafe { PostQuitMessage(0) };
                return LRESULT(0);
            }
            _ => {}
        }
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    pub fn run() {
        luma_ui::set_os_reduce_motion(luma_ui::motion::query_os_reduce_motion());
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let hinst = GetModuleHandleW(None).unwrap_or_default();
            let class_name = w!("LumaUiStudioWindowClass");
            let wc = WNDCLASSW {
                style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
                lpfnWndProc: Some(wnd_proc),
                hIcon: luma_ui::application_icon().unwrap_or_default(),
                hInstance: hinst.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: class_name,
                ..Default::default()
            };
            RegisterClassW(&wc);

            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class_name,
                w!("luma-ui Studio — 统一组件库与 VSync 动效实验室"),
                WS_OVERLAPPEDWINDOW,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                1380,
                880,
                None,
                None,
                Some(hinst.into()),
                None,
            );
            let Ok(hwnd) = hwnd else {
                return;
            };

            luma_ui::set_window_icons(hwnd);
            let mut state = StudioState::new(hwnd);
            if std::env::args_os().any(|v| v == "--demo-transfer-report") {
                state.show_report_sample(false);
            }
            STUDIO.with(|cell| {
                *cell.borrow_mut() = Some(state);
            });

            let _ = ShowWindow(hwnd, SW_SHOW);

            // VSync-paced active loop + GetMessageW 0% idle sleep (ZERO WM_TIMER stutter!)
            let mut msg = MSG::default();
            let mut running = true;
            while running {
                let active = STUDIO.with(|c| {
                    let mut state = c.borrow_mut();
                    let Some(s) = state.as_mut() else { return false };
                    if let Some((message, tone)) = s.region_demo.poll(s.hwnd) {
                        s.toast = message.into();
                        s.demo_toast_stack.push("选区遮罩", message, tone, None, 3.5);
                        s.dirty = true;
                    }
                    s.any_animating() || s.dirty
                });
                if active {
                    while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                        if msg.message == WM_QUIT {
                            running = false;
                            break;
                        }
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                    if !running {
                        break;
                    }
                    STUDIO.with(|cell| {
                        if let Some(st) = cell.borrow_mut().as_mut() {
                            if st.any_animating() {
                                st.tick_animations();
                            }
                            if st.dirty {
                                st.render();
                            }
                        }
                    });
                } else {
                    STUDIO.with(|cell| {
                        if let Some(st) = cell.borrow_mut().as_mut() {
                            st.pacer.sleep();
                        }
                    });
                    if !GetMessageW(&mut msg, None, 0, 0).as_bool() {
                        break;
                    }
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn studio_tokens_clamp_and_roundtrip() {
        let raw = StudioTokens {
            dark_mode: false,
            motion_level: 9,
            accent_idx: 99,
            accent_rgb: None,
            surface_idx: 0,
            stiffness: 999.0,
            damping: 2.0,
            radius: 50.0,
            reveal_radius: 999.0,
            reveal_intensity: 5.0,
            ripple_strength: 1.5,
        };
        let clamped = raw.clamped();
        assert_eq!(clamped.motion_level, 2);
        assert_eq!(clamped.accent_idx, luma_ui::theme::ACCENT_PRESETS.len() - 1);
        assert!((clamped.stiffness - 600.0).abs() < 0.01);
        assert!((clamped.damping - 10.0).abs() < 0.01);
        assert!((clamped.radius - 18.0).abs() < 0.01);
        assert!((clamped.reveal_radius - 240.0).abs() < 0.01);
        assert!((clamped.reveal_intensity - 1.2).abs() < 0.01);
        assert!((clamped.ripple_strength - 0.45).abs() < 0.01);

        let json = serde_json::to_string(&clamped).unwrap();
        let back: StudioTokens = serde_json::from_str(&json).unwrap();
        assert_eq!(back, clamped);
    }
}

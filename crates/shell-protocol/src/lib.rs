//! Platform-independent protocol types, identifiers, events, commands,
//! recovery snapshots, and IPC framing contracts for the desktop shell.

pub mod menu_policy;
pub mod settings_page;

use bitflags::bitflags;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Generation-tagged window identifier to prevent HWND reuse state pollution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct WindowId {
    pub hwnd: isize,
    pub generation: u64,
}

impl WindowId {
    #[inline]
    pub const fn new(hwnd: isize, generation: u64) -> Self {
        Self { hwnd, generation }
    }
}

/// Logical monitor identifier (re-validated after WM_DISPLAYCHANGE).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MonitorId(pub u64);

/// Content-addressed icon key for the LRU icon cache.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct IconKey(pub u64);

/// Physical-pixel rectangle matching Win32 RECT semantics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    #[inline]
    pub const fn width(&self) -> i32 {
        self.right.saturating_sub(self.left)
    }

    #[inline]
    pub const fn height(&self) -> i32 {
        self.bottom.saturating_sub(self.top)
    }

    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.width() <= 0 || self.height() <= 0
    }

    /// Returns true if `self` covers `target` within `tolerance` pixels on every edge.
    #[inline]
    pub const fn covers(&self, target: &Rect, tolerance: i32) -> bool {
        self.left <= target.left + tolerance
            && self.top <= target.top + tolerance
            && self.right >= target.right - tolerance
            && self.bottom >= target.bottom - tolerance
    }
}

bitflags! {
    /// Fine-grained dirty mask to avoid unnecessary full-screen repaints.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
    pub struct DirtyFlags: u32 {
        const NONE          = 0;
        const TOPBAR_FOCUS  = 1 << 0;
        const TOPBAR_CLOCK  = 1 << 1;
        const TOPBAR_AUDIO  = 1 << 2;
        const TOPBAR_NET    = 1 << 3;
        const DOCK_WINDOWS  = 1 << 4;
        const MONITORS      = 1 << 5;
        const TRAY_ITEMS    = 1 << 6;
        const POWER_MODE    = 1 << 7;
        const THEME         = 1 << 8;
        const FULL_REPAINT  = 1 << 9;
    }
}

bitflags! {
    /// Categorized resync mask set when the critical inbox overflows.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
    pub struct ResyncFlags: u32 {
        const NONE     = 0;
        const WINDOWS  = 1 << 0;
        const MONITORS = 1 << 1;
        const DPI      = 1 << 2;
        const GRAPHICS = 1 << 3;
        const SHELL    = 1 << 4;
    }
}


/// Product display name for UI & diagnostics.
pub const APP_BRAND_NAME: &str = "LumaShell";

/// Visual style for the bottom Dock (3 distinct modes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum DockStyle {
    /// Merged compact cards: groups windows by application with a count badge (e.g. `×2`).
    MergedCompact,
    /// Expanded compact cards: one Mac-inspired rounded icon card per window.
    #[default]
    ExpandedCompact,
    /// Detailed info cards: bounded width with title snippets, adaptive shrink & overflow scroll.
    DetailedPill,
}

impl DockStyle {
    pub const fn next(self) -> Self {
        match self {
            Self::MergedCompact => Self::ExpandedCompact,
            Self::ExpandedCompact => Self::DetailedPill,
            Self::DetailedPill => Self::MergedCompact,
        }
    }

    pub const fn toggled(self) -> Self {
        self.next()
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::MergedCompact => "按应用合并小卡",
            Self::ExpandedCompact => "展开小卡 (一窗一卡)",
            Self::DetailedPill => "详细信息小卡",
        }
    }
}

/// Persisted user preferences saved to `%APPDATA%\LumaShell\config.json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TileSize {
    #[default]
    Small1x1,
    Wide2x1,
    Grid(u8,u8),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PinnedTileConfig {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub target_path: String,
    /// `"app"` | `"project"` | `"system"`
    pub kind: String,
    #[serde(default)]
    pub size: TileSize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
    System,
}

fn default_glass_opacity() -> f32 { 0.72 }
fn default_secondary_dock_delay() -> u32 { 500 }
fn default_true() -> bool {
    true
}

fn default_pinned_controls() -> Vec<String> { vec!["wifi".to_string(), "bluetooth".to_string(), "settings".to_string()] }
pub fn default_topbar_modules() -> Vec<String> {
    vec![
        "live_activity".to_string(),
        "tray".to_string(),
        "usb".to_string(),
        "monitor".to_string(),
        "pen".to_string(),
        "touch_kb".to_string(),
        "ime".to_string(),
        "network".to_string(),
        "bluetooth".to_string(),
        "volume".to_string(),
        "control_center".to_string(),
        "notif".to_string(),
        "clock".to_string(),
        "show_desktop".to_string(),
    ]
}

pub fn default_cc_tiles() -> Vec<String> {
    vec![
        "wifi".to_string(),
        "bluetooth".to_string(),
        "airplane".to_string(),
        "night_light".to_string(),
        "energy_saver".to_string(),
        "hotspot".to_string(),
        "mic".to_string(),
        "snip".to_string(),
        "project".to_string(),
        "dnd".to_string(),
    ]
}
fn default_stiffness_entrance() -> f32 { 320.0 }
fn default_damping_entrance() -> f32 { 36.0 }
fn default_stiffness_flight() -> f32 { 300.0 }
fn default_damping_flight() -> f32 { 35.0 }

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesktopFolderConfig {
    pub id: String,
    pub title: String,
    pub col: u16,
    pub row: u16,
    pub span_cols: u16,
    pub span_rows: u16,
    #[serde(default)]
    pub item_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PinnedDockApp {
    pub app_key: String,
    pub label: String,
    pub exe_path: String,
}

/// Global 3-tier motion & animation intensity persisted in `shell-config.json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum MotionLevel {
    /// Disable all springs, inertial scrolling, and hover glow.
    Off,
    /// Fast critically-damped transitions with subtle hover feedback and no overshoot.
    Reduced,
    /// Full 180Hz iOS/macOS damped springs, Flutter inertial scroll, and Fluent Reveal Highlight.
    #[default]
    Full,
}

impl MotionLevel {
    pub const fn as_u8(self) -> u8 {
        match self {
            Self::Off => 0,
            Self::Reduced => 1,
            Self::Full => 2,
        }
    }

    pub const fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::Off,
            1 => Self::Reduced,
            _ => Self::Full,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Off => "关闭",
            Self::Reduced => "弱",
            Self::Full => "全部",
        }
    }
}

/// How other windows are cleared during Dock thumbnail / Alt+Tab hover peek.
/// How the bottom Dock behaves when a normal window is maximized (true F11/games fullscreen always hides Dock).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DockMaximizeMode {
    /// Reserve bottom AppBar work area (Windows native taskbar parity): maximized windows stop above the Dock.
    ReserveWorkArea,
    /// No work area guardrail: Dock floats above maximized windows, smoothly compacting height + lowering opacity until hovered.
    #[default]
    FloatCompact,
    /// Auto-hide Dock when a window is maximized (reappears on bottom edge / Win key).
    AutoHide,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PeekOcclusionMode {
    /// Recommended default: hide other windows via `ShowWindow(SW_HIDE)` and restore
    /// visibility + Z-order losslessly on exit, window switch, or crash recovery.
    #[default]
    Hide,
    /// Legacy mode: dim other windows via temporary `WS_EX_LAYERED` alpha.
    Dim,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShellConfig {
    pub schema_version: u32,
    pub dock_style: DockStyle,
    #[serde(default)]
    pub pinned_tiles: Vec<PinnedTileConfig>,
    #[serde(default)]
    pub start_anchor: String,
    #[serde(default)]
    pub start_tiles_initialized: bool,
    #[serde(default = "default_pinned_controls")]
    pub pinned_controls: Vec<String>,
    #[serde(default = "default_topbar_modules")]
    pub topbar_modules: Vec<String>,
    #[serde(default = "default_cc_tiles")]
    pub cc_tiles: Vec<String>,
    #[serde(default)]
    pub cc_sizes: std::collections::BTreeMap<String, u8>,
    #[serde(default)]
    pub cc_modules: u8,
    #[serde(default)]
    pub cc_grid: std::collections::BTreeMap<String,[u8;5]>,
    #[serde(default)]
    pub cc_auto_fill: bool,
    #[serde(default)]
    pub merge_brightness: bool,
    #[serde(default = "default_true")]
    pub monitor_on_topbar: bool,
    #[serde(default = "default_true")]
    pub monitor_show_cpu: bool,
    #[serde(default = "default_true")]
    pub monitor_show_ram: bool,
    #[serde(default = "default_true")]
    pub monitor_show_net: bool,
    #[serde(default)]
    pub exposed_tray_apps: Vec<String>,
    #[serde(default = "default_true")]
    pub show_input_tools: bool,
    #[serde(default = "default_true")]
    pub show_notification_center: bool,
    #[serde(default)]
    pub clock_show_seconds: bool,
    #[serde(default = "default_true")]
    pub clock_show_date: bool,
    #[serde(default = "default_true")]
    pub clock_show_year: bool,
    #[serde(default)]
    pub clock_show_weekday: bool,
    /// How the bottom Dock behaves when a normal window is maximized (true fullscreen always hides it).
    #[serde(default)]
    pub dock_maximize_mode: DockMaximizeMode,
    // 副屏底边停留毫秒数，零表示关闭。
    #[serde(default = "default_secondary_dock_delay")]
    pub secondary_dock_delay_ms: u32,
    #[serde(default)]
    pub theme_mode: ThemeMode,
    #[serde(default)]
    pub alttab_hint_seen_count: u32,
    #[serde(default)]
    pub onboarding_completed: bool,
    #[serde(default = "default_true")]
    pub takeover_taskbar: bool,
    #[serde(default = "default_true")]
    pub takeover_desktop: bool,
    #[serde(default = "default_true")]
    pub takeover_file_manager: bool,
    #[serde(default)]
    pub takeover_win_i: bool,
    #[serde(default)]
    pub snap_zones: bool,
    #[serde(default)]
    pub hot_corners: bool,
    #[serde(default)]
    pub topbar_bottom: bool,
    #[serde(default)]
    pub alttab_group_stacks: bool,
    #[serde(default = "default_glass_opacity")]
    pub glass_opacity: f32,
    #[serde(default = "default_stiffness_entrance")]
    pub anim_stiffness_entrance: f32,
    #[serde(default = "default_damping_entrance")]
    pub anim_damping_entrance: f32,
    #[serde(default = "default_stiffness_flight")]
    pub anim_stiffness_flight: f32,
    #[serde(default = "default_damping_flight")]
    pub anim_damping_flight: f32,
    #[serde(default)]
    pub pinned_dock_apps: Vec<PinnedDockApp>,
    #[serde(default)]
    pub dock_order: Vec<String>,
    #[serde(default = "default_true")]
    pub show_desktop_icons: bool,
    #[serde(default)]
    pub desktop_positions: std::collections::HashMap<String, (u16, u16)>,
    #[serde(default)]
    pub desktop_folders: Vec<DesktopFolderConfig>,
    /// Opt-in global `Alt+Space` hotkey for opening the Start Menu / launcher.
    /// Defaults to `false` so LumaShell never hijacks the native Windows system
    /// window menu (`Alt+Space`) or third-party launchers (e.g. PowerToys Run).
    #[serde(default)]
    pub enable_alt_space_hotkey: bool,
    #[serde(default)]
    pub motion_level: MotionLevel,
    /// Self-diagnostic input/hook/watchdog/frame-stall log (%LOCALAPPDATA%\LumaShell\shell-input.log).
    #[serde(default = "default_true")]
    pub enable_input_log: bool,
    /// How other windows are cleared during Dock thumbnail / Alt+Tab hover peek.
    #[serde(default)]
    pub peek_occlusion_mode: PeekOcclusionMode,
}

impl Default for ShellConfig {
    fn default() -> Self {
        Self {
            schema_version: 1,
            dock_style: DockStyle::ExpandedCompact,
            pinned_tiles: Vec::new(),
            start_anchor: "auto".into(),
            start_tiles_initialized: false,
            pinned_controls: default_pinned_controls(),
            topbar_modules: default_topbar_modules(),
            cc_tiles: default_cc_tiles(),
            cc_sizes: Default::default(),
            cc_modules: 0,
            cc_grid: Default::default(),
            cc_auto_fill: false,
            merge_brightness: false,
            monitor_on_topbar: true,
            monitor_show_cpu: true,
            monitor_show_ram: true,
            monitor_show_net: true,
            exposed_tray_apps: Vec::new(),
            show_input_tools: true,
            show_notification_center: true,
            clock_show_seconds: false,
            clock_show_date: true,
            clock_show_year: true,
            clock_show_weekday: false,
            dock_maximize_mode: DockMaximizeMode::FloatCompact,
            secondary_dock_delay_ms: default_secondary_dock_delay(),
            theme_mode: ThemeMode::Dark,
            alttab_hint_seen_count: 0,
            onboarding_completed: false,
            takeover_taskbar: true,
            takeover_desktop: true,
            takeover_file_manager: true,
            takeover_win_i: false,
            snap_zones: false,
            hot_corners: false,
            topbar_bottom: false,
            alttab_group_stacks: false,
            glass_opacity: default_glass_opacity(),
            anim_stiffness_entrance: default_stiffness_entrance(),
            anim_damping_entrance: default_damping_entrance(),
            anim_stiffness_flight: default_stiffness_flight(),
            anim_damping_flight: default_damping_flight(),
            pinned_dock_apps: Vec::new(),
            dock_order: Vec::new(),
            show_desktop_icons: true,
            desktop_positions: std::collections::HashMap::new(),
            desktop_folders: Vec::new(),
            enable_alt_space_hotkey: false,
            motion_level: MotionLevel::Full,
            enable_input_log: true,
            peek_occlusion_mode: PeekOcclusionMode::Hide,
        }
    }
}

/// Shell takeover mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ShellHostMode {
    /// Stage 1 (default): keep explorer.exe running in background, hide taskbars.
    #[default]
    Hybrid,
    /// Stage 2 (experimental): replace Winlogon\Shell without explorer.exe.
    ExperimentalPure,
}

/// High-level render loop scheduling state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RenderState {
    #[default]
    Idle,
    Animating,
    FullscreenSuspended,
}

/// Auxiliary user notification state mapped from Win32 SHQueryUserNotificationState.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UserNotificationState {
    #[default]
    AcceptsNotifications,
    NotPresent,
    Busy,
    RunningD3dFullScreen,
    PresentationMode,
    QuietTime,
    App,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonitorInfo {
    pub id: MonitorId,
    pub device_name: String,
    pub is_primary: bool,
    pub dpi: u32,
    pub bounds: Rect,
    pub work_area: Rect,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ThemeConfig {
    pub dark_mode: bool,
    pub transparency_enabled: bool,
    pub high_contrast: bool,
    pub bar_height_dip: f32,
    pub margin_x_dip: f32,
    pub margin_y_dip: f32,
}

impl Default for ThemeConfig {
    fn default() -> Self {
        Self {
            dark_mode: true,
            transparency_enabled: true,
            high_contrast: false,
            bar_height_dip: 36.0,
            margin_x_dip: 12.0,
            margin_y_dip: 8.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayItem {
    pub id: u64,
    pub tooltip: Arc<str>,
    pub icon: Option<IconKey>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowEntry {
    pub id: WindowId,
    pub pid: u32,
    pub tid: u32,
    pub monitor: MonitorId,
    pub title: Arc<str>,
    pub app_id: Arc<str>,
    pub rect: Rect,
    pub icon: Option<IconKey>,
    pub visible: bool,
    pub cloaked: bool,
    pub minimized: bool,
    pub flashing: bool,
}

#[derive(Debug, Clone)]
pub enum SystemEvent {
    // Critical real-time events (zero-delay wake)
    WindowCreated {
        id: WindowId,
        pid: u32,
        tid: u32,
        monitor: MonitorId,
        title: Arc<str>,
        app_id: Arc<str>,
        rect: Rect,
        visible: bool,
        cloaked: bool,
    },
    WindowDestroyed(WindowId),
    WindowShown(WindowId),
    WindowHidden(WindowId),
    WindowCloakChanged {
        id: WindowId,
        cloaked: bool,
    },
    WindowMinimized {
        id: WindowId,
        minimized: bool,
    },
    WindowFlashed {
        id: WindowId,
        flashing: bool,
    },
    FocusChanged(Option<WindowId>),
    FullscreenChanged {
        monitor: MonitorId,
        is_fullscreen: bool,
    },
    MonitorTopologyChanged(Vec<MonitorInfo>),
    DpiChanged {
        monitor: MonitorId,
        dpi: u32,
    },
    ClockMinuteTick {
        hour: u8,
        minute: u8,
    },
    ThemeReloaded(Arc<ThemeConfig>),
    TaskbarRecreated,
    GraphicsDeviceLost,
    ColorSpaceOrHdrChanged {
        monitor: MonitorId,
    },

    // High-frequency coalesced events (16ms tail window, 500ms when fullscreen-suspended)
    WindowTitleChanged {
        id: WindowId,
        title: Arc<str>,
    },
    WindowRectChanged {
        id: WindowId,
        monitor: MonitorId,
        rect: Rect,
    },
    WindowIconReady {
        id: WindowId,
        icon: IconKey,
    },
    AudioChanged {
        volume: f32,
        muted: bool,
    },
    NetSpeedUpdated {
        down_bps: u64,
        up_bps: u64,
    },
    TraySnapshotUpdated(Arc<[TrayItem]>),
}

impl SystemEvent {
    /// Classifies which resync domain is affected if this critical event is dropped on overflow.
    pub fn overflow_resync_flag(&self) -> ResyncFlags {
        match self {
            SystemEvent::WindowCreated { .. }
            | SystemEvent::WindowDestroyed(_)
            | SystemEvent::WindowShown(_)
            | SystemEvent::WindowHidden(_)
            | SystemEvent::WindowCloakChanged { .. }
            | SystemEvent::WindowMinimized { .. }
            | SystemEvent::WindowFlashed { .. }
            | SystemEvent::FocusChanged(_)
            | SystemEvent::FullscreenChanged { .. }
            | SystemEvent::WindowTitleChanged { .. }
            | SystemEvent::WindowRectChanged { .. }
            | SystemEvent::WindowIconReady { .. } => ResyncFlags::WINDOWS,
            SystemEvent::MonitorTopologyChanged(_) => ResyncFlags::MONITORS,
            SystemEvent::DpiChanged { .. } => ResyncFlags::DPI,
            SystemEvent::GraphicsDeviceLost | SystemEvent::ColorSpaceOrHdrChanged { .. } => {
                ResyncFlags::GRAPHICS
            }
            SystemEvent::TaskbarRecreated
            | SystemEvent::ThemeReloaded(_)
            | SystemEvent::ClockMinuteTick { .. }
            | SystemEvent::AudioChanged { .. }
            | SystemEvent::NetSpeedUpdated { .. }
            | SystemEvent::TraySnapshotUpdated(_) => ResyncFlags::SHELL,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CoalesceKey {
    WindowTitle(WindowId),
    WindowRect(WindowId),
    WindowIcon(WindowId),
    Audio,
    NetSpeed,
    TraySnapshot,
}

#[derive(Debug, Clone)]
pub enum UiCommand {
    FocusWindow(WindowId),
    MinimizeWindow(WindowId),
    CloseWindow(WindowId),
    SetAudioVolume(f32),
    ToggleAudioMute,
    LaunchApp {
        executable: Arc<str>,
        args: Arc<str>,
    },
    RequestShutdown,
}

/// Persisted snapshot of original desktop state before shell takeover.
/// Used by both normal shutdown and `shell-watchdog` for lossless idempotent recovery.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonitorWorkAreaSnapshot {
    pub device_name: String,
    pub original_work_area: Rect,
}

fn default_native_desktop_visible() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OriginalShellState {
    pub schema_version: u32,
    pub mode: ShellHostMode,
    pub explorer_was_running: bool,
    pub primary_taskbar_visible: bool,
    pub secondary_taskbars_visible: Vec<bool>,
    #[serde(default)]
    pub secondary_taskbars_by_device: Vec<(String, bool)>,
    #[serde(default = "default_native_desktop_visible")]
    pub native_desktop_was_visible: bool,
    pub taskbar_auto_hide: bool,
    pub monitor_work_areas: Vec<MonitorWorkAreaSnapshot>,
    pub consecutive_pure_boot_failures: u32,
    #[serde(default)]
    pub original_taskman_hwnd: isize,
}

impl Default for OriginalShellState {
    fn default() -> Self {
        Self {
            schema_version: 1,
            mode: ShellHostMode::Hybrid,
            explorer_was_running: true,
            primary_taskbar_visible: true,
            secondary_taskbars_visible: Vec::new(),
            secondary_taskbars_by_device: Vec::new(),
            native_desktop_was_visible: true,
            taskbar_auto_hide: false,
            monitor_work_areas: Vec::new(),
            consecutive_pure_boot_failures: 0,
            original_taskman_hwnd: 0,
        }
    }
}

/// IPC framing constants for plugin named pipes (M4 readiness).
pub const IPC_MAGIC: [u8; 4] = *b"MSHL";
pub const IPC_PROTOCOL_VERSION: u16 = 1;
pub const IPC_MAX_FRAME_BYTES: u32 = 1024 * 1024; // 1 MiB

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct IpcHandshake {
    pub magic: [u8; 4],
    pub protocol_version: u16,
    pub capabilities: u32,
    pub session_token: [u8; 32],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IpcFrameHeader {
    pub payload_len: u32,
    pub protocol_version: u16,
}

impl IpcFrameHeader {
    pub const SIZE: usize = 6;

    pub fn encode(self) -> Result<[u8; Self::SIZE], &'static str> {
        if self.payload_len > IPC_MAX_FRAME_BYTES {
            return Err("IPC frame exceeds 1 MiB limit");
        }
        let mut buf = [0u8; Self::SIZE];
        buf[0..4].copy_from_slice(&self.payload_len.to_le_bytes());
        buf[4..6].copy_from_slice(&self.protocol_version.to_le_bytes());
        Ok(buf)
    }

    pub fn decode(buf: [u8; Self::SIZE]) -> Result<Self, &'static str> {
        let payload_len = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]);
        let protocol_version = u16::from_le_bytes([buf[4], buf[5]]);
        if payload_len > IPC_MAX_FRAME_BYTES {
            return Err("IPC frame exceeds 1 MiB limit");
        }
        if protocol_version != IPC_PROTOCOL_VERSION {
            return Err("IPC protocol version mismatch");
        }
        Ok(Self {
            payload_len,
            protocol_version,
        })
    }
}


/// Click / activation kind forwarded from Topbar tray icons to `tray-bridge`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TrayClickKind {
    LeftClick,
    DoubleClick,
    RightClick,
    MiddleClick,
}

/// Wire representation of a single discovered system tray item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrayItemWire {
    pub id: u64,
    pub tooltip: String,
    pub exe_path: String,
    pub pid: u32,
    pub icon_hash: Option<u64>,
    pub promoted: bool,
    pub automation_id: String,
    #[serde(default)]
    pub owner_hwnd: u64,
}

/// Messages sent from isolated `tray-bridge.exe` child process to `shell-host.exe`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum TrayBridgeToHost {
    Ready {
        pid: u32,
        source: String,
    },
    Snapshot {
        seq: u64,
        items: Vec<TrayItemWire>,
    },
    IconData {
        icon_hash: u64,
        width: u32,
        height: u32,
        bgra_b64: String,
    },
    ActionResult {
        id: u64,
        kind: TrayClickKind,
        ok: bool,
        detail: String,
    },
    Pong {
        seq: u64,
    },
}

/// Messages sent from `shell-host.exe` to isolated `tray-bridge.exe` child process.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum HostToTrayBridge {
    Refresh,
    IconBounds {
        items: Vec<(u64, [i32; 4])>,
    },
    Activate {
        id: u64,
        kind: TrayClickKind,
        screen_x: i32,
        screen_y: i32,
    },
    Ping {
        seq: u64,
    },
    Shutdown,
}

/// Writes one length-prefixed JSON IPC frame using `IpcFrameHeader`.
pub fn write_ipc_frame<W: std::io::Write, T: Serialize>(
    writer: &mut W,
    msg: &T,
) -> std::io::Result<()> {
    let payload = serde_json::to_vec(msg)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()))?;
    let hdr = IpcFrameHeader {
        payload_len: payload.len() as u32,
        protocol_version: IPC_PROTOCOL_VERSION,
    };
    let raw_hdr = hdr
        .encode()
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    writer.write_all(&raw_hdr)?;
    writer.write_all(&payload)?;
    writer.flush()
}

/// Reads one length-prefixed JSON IPC frame. Returns `Ok(None)` on clean EOF.
pub fn read_ipc_frame<R: std::io::Read, T: serde::de::DeserializeOwned>(
    reader: &mut R,
) -> std::io::Result<Option<T>> {
    let mut raw_hdr = [0u8; IpcFrameHeader::SIZE];
    let mut read_total = 0usize;
    while read_total < raw_hdr.len() {
        match reader.read(&mut raw_hdr[read_total..]) {
            Ok(0) => {
                if read_total == 0 {
                    return Ok(None);
                }
                return Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "truncated IPC header",
                ));
            }
            Ok(n) => read_total += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    let hdr = IpcFrameHeader::decode(raw_hdr)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    let mut payload = vec![0u8; hdr.payload_len as usize];
    reader.read_exact(&mut payload)?;
    let msg = serde_json::from_slice(&payload)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()))?;
    Ok(Some(msg))
}

/// Compact standard Base64 encoder (zero external crate dependency) for 32x32 BGRA icon IPC.
pub fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// Compact standard Base64 decoder. Returns `None` on malformed input.
pub fn decode_base64(input: &str) -> Option<Vec<u8>> {
    let bytes = input.as_bytes();
    if bytes.len() % 4 != 0 {
        return None;
    }
    let decode_val = |c: u8| -> Option<u32> {
        match c {
            b'A'..=b'Z' => Some((c - b'A') as u32),
            b'a'..=b'z' => Some((c - b'a' + 26) as u32),
            b'0'..=b'9' => Some((c - b'0' + 52) as u32),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    };
    let mut out = Vec::with_capacity((bytes.len() / 4) * 3);
    for chunk in bytes.chunks_exact(4) {
        let v0 = decode_val(chunk[0])?;
        let v1 = decode_val(chunk[1])?;
        let pad2 = chunk[2] == b'=';
        let pad3 = chunk[3] == b'=';
        let v2 = if pad2 { 0 } else { decode_val(chunk[2])? };
        let v3 = if pad3 { 0 } else { decode_val(chunk[3])? };
        let triple = (v0 << 18) | (v1 << 12) | (v2 << 6) | v3;
        out.push(((triple >> 16) & 0xFF) as u8);
        if !pad2 {
            out.push(((triple >> 8) & 0xFF) as u8);
        }
        if !pad3 {
            out.push((triple & 0xFF) as u8);
        }
    }
    Some(out)
}


/// Visual state of a Dock icon's square progress ring (r123).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[repr(u8)]
pub enum TransferRingState {
    #[default]
    Idle = 0,
    Running = 1,
    Done = 2,
    Failed = 3,
    Paused = 4,
}

/// Cross-process shared transfer progress snapshot (written atomically by luma-files,
/// read by shell-host for Dock icon square progress rings & by tray-bridge to block
/// safe-eject while transfers are active).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SharedTransferSnapshot {
    pub pid: u32,
    pub app_exe: String,
    pub active_count: u32,
    pub active_drives: Vec<char>,
    pub bytes_done: u64,
    pub total_bytes: u64,
    /// Byte-weighted merged progress in `0.0..=1.0` across all concurrent transfers of this app.
    pub progress: f32,
    pub state: TransferRingState,
    /// Unix timestamp in milliseconds when this snapshot was written.
    pub updated_unix_ms: u64,
}

impl Default for SharedTransferSnapshot {
    fn default() -> Self {
        Self {
            pid: 0,
            app_exe: String::new(),
            active_count: 0,
            active_drives: Vec::new(),
            bytes_done: 0,
            total_bytes: 0,
            progress: 0.0,
            state: TransferRingState::Idle,
            updated_unix_ms: 0,
        }
    }
}

pub fn shared_transfer_status_path() -> std::path::PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("LumaShell").join("transfer-status.json")
}

pub fn now_unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn write_shared_transfer_snapshot(snap: &SharedTransferSnapshot) {
    let path = shared_transfer_status_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let tmp = path.with_extension("json.tmp");
    if let Ok(json) = serde_json::to_vec(snap)
        && std::fs::write(&tmp, &json).is_ok()
    {
        let _ = std::fs::rename(&tmp, &path);
    }
}

/// Reads the cross-process transfer snapshot, ignoring stale entries older than `max_age_ms`.
pub fn read_shared_transfer_snapshot(max_age_ms: u64) -> Option<SharedTransferSnapshot> {
    let path = shared_transfer_status_path();
    let bytes = std::fs::read(&path).ok()?;
    let snap: SharedTransferSnapshot = serde_json::from_slice(&bytes).ok()?;
    let now = now_unix_ms();
    if snap.state == TransferRingState::Running
        && now.saturating_sub(snap.updated_unix_ms) > max_age_ms
    {
        return None;
    }
    Some(snap)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rect_covers_with_tolerance() {
        let monitor = Rect {
            left: 0,
            top: 0,
            right: 2560,
            bottom: 1440,
        };
        let borderless = Rect {
            left: 0,
            top: 0,
            right: 2560,
            bottom: 1440,
        };
        let slightly_inset = Rect {
            left: 1,
            top: 1,
            right: 2559,
            bottom: 1439,
        };
        let normal = Rect {
            left: 100,
            top: 100,
            right: 1200,
            bottom: 800,
        };
        assert!(borderless.covers(&monitor, 0));
        assert!(slightly_inset.covers(&monitor, 2));
        assert!(!normal.covers(&monitor, 2));
    }

    #[test]
    fn ipc_frame_header_roundtrip_and_limits() {
        let hdr = IpcFrameHeader {
            payload_len: 4096,
            protocol_version: IPC_PROTOCOL_VERSION,
        };
        let encoded = hdr.encode().expect("valid frame");
        let decoded = IpcFrameHeader::decode(encoded).expect("decode ok");
        assert_eq!(decoded, hdr);

        let oversized = IpcFrameHeader {
            payload_len: IPC_MAX_FRAME_BYTES + 1,
            protocol_version: IPC_PROTOCOL_VERSION,
        };
        assert!(oversized.encode().is_err());
    }

    #[test]
    fn original_shell_state_json_roundtrip() {
        let state = OriginalShellState {
            schema_version: 1,
            mode: ShellHostMode::Hybrid,
            explorer_was_running: true,
            primary_taskbar_visible: true,
            secondary_taskbars_visible: vec![true, false],
            secondary_taskbars_by_device: vec![],
            native_desktop_was_visible: true,
            taskbar_auto_hide: false,
            monitor_work_areas: vec![MonitorWorkAreaSnapshot {
                device_name: r"\\.\DISPLAY1".to_string(),
                original_work_area: Rect {
                    left: 0,
                    top: 0,
                    right: 2560,
                    bottom: 1392,
                },
            }],
            consecutive_pure_boot_failures: 0,
            original_taskman_hwnd: 0,
        };
        let json = serde_json::to_string(&state).unwrap();
        let back: OriginalShellState = serde_json::from_str(&json).unwrap();
        assert_eq!(back, state);
    }

    #[test]
    fn base64_roundtrip() {
        for sample in [
            b"".as_slice(),
            b"a".as_slice(),
            b"ab".as_slice(),
            b"abc".as_slice(),
            &[0u8, 1, 2, 127, 128, 254, 255],
        ] {
            let enc = encode_base64(sample);
            let dec = decode_base64(&enc).expect("valid base64");
            assert_eq!(dec.as_slice(), sample);
        }
        assert!(decode_base64("not!valid").is_none());
    }

    #[test]
    fn tray_bridge_ipc_frame_roundtrip_and_eof() {
        let mut buf = Vec::new();
        let msg = TrayBridgeToHost::Snapshot {
            seq: 7,
            items: vec![TrayItemWire {
                id: 42,
                tooltip: "Clash Verge".to_string(),
                exe_path: r"C:\Program Files\Clash Verge\clash-verge.exe".to_string(),
                pid: 1234,
                icon_hash: Some(0xDEAD_BEEF),
                promoted: true,
                automation_id: "NotifyItemIcon_42".to_string(),
                owner_hwnd: 0,
            }],
        };
        write_ipc_frame(&mut buf, &msg).expect("write ok");
        let mut cursor = std::io::Cursor::new(buf);
        let decoded: Option<TrayBridgeToHost> = read_ipc_frame(&mut cursor).expect("read ok");
        assert_eq!(decoded, Some(msg));
        let eof: Option<TrayBridgeToHost> = read_ipc_frame(&mut cursor).expect("eof ok");
        assert_eq!(eof, None);
    }

    #[test]
    fn shell_config_alt_space_hotkey_defaults_off_and_backcompat() {
        let def = ShellConfig::default();
        assert!(!def.enable_alt_space_hotkey);

        // Legacy config JSON without `enable_alt_space_hotkey` must deserialize to `false`.
        let legacy_json = r#"{"schema_version":1,"dock_style":"ExpandedCompact"}"#;
        let parsed: ShellConfig = serde_json::from_str(legacy_json).expect("legacy config");
        assert!(!parsed.enable_alt_space_hotkey);

        // Explicit opt-in round-trips as `true`.
        let mut opt_in = ShellConfig::default();
        opt_in.enable_alt_space_hotkey = true;
        let json = serde_json::to_string(&opt_in).expect("serialize");
        let back: ShellConfig = serde_json::from_str(&json).expect("deserialize");
        assert!(back.enable_alt_space_hotkey);
    }

    #[test]
    fn shared_transfer_snapshot_roundtrip_and_byte_weighting() {
        let snap = SharedTransferSnapshot {
            pid: 4242,
            app_exe: "luma-files.exe".to_string(),
            active_count: 2,
            active_drives: vec!['E', 'F'],
            bytes_done: 1_500_000_000,
            total_bytes: 3_000_000_000,
            progress: 0.5,
            state: TransferRingState::Running,
            updated_unix_ms: 123456789,
        };
        let raw = serde_json::to_string(&snap).unwrap();
        let back: SharedTransferSnapshot = serde_json::from_str(&raw).unwrap();
        assert_eq!(snap, back);
        assert_eq!(back.state as u8, 1);
    }
}


/// Official LumaShell version and GitHub Releases update repository.
pub const LUMA_APP_VERSION: &str = "0.163.0";
pub const LUMA_GITHUB_REPO: &str = "AYwlilwYA/luma-explorer";
pub const LUMA_RELEASES_API_URL: &str = "https://api.github.com/repos/AYwlilwYA/luma-explorer/releases/latest";
pub const LUMA_RELEASES_WEB_URL: &str = "https://github.com/AYwlilwYA/luma-explorer/releases";

#[cfg(test)]
mod peek_occlusion_mode_tests {
    use super::*;

    #[test]
    fn peek_occlusion_mode_defaults_to_hide() {
        assert_eq!(PeekOcclusionMode::default(), PeekOcclusionMode::Hide);
        let cfg = ShellConfig::default();
        assert_eq!(cfg.peek_occlusion_mode, PeekOcclusionMode::Hide);
        // Legacy JSON without peek_occlusion_mode must deserialize to Hide.
        let mut val = serde_json::to_value(&cfg).unwrap();
        val.as_object_mut().unwrap().remove("peek_occlusion_mode");
        let parsed: ShellConfig = serde_json::from_value(val).unwrap();
        assert_eq!(parsed.peek_occlusion_mode, PeekOcclusionMode::Hide);
        // Round-trip Dim mode.
        let mut dim_cfg = cfg.clone();
        dim_cfg.peek_occlusion_mode = PeekOcclusionMode::Dim;
        let json = serde_json::to_string(&dim_cfg).unwrap();
        let parsed_dim: ShellConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed_dim.peek_occlusion_mode, PeekOcclusionMode::Dim);
    }
}

        pub const CC_CATALOG: &[(&str, &str, &str)] = &[
            ("wifi", "📶", "WLAN"),
            ("bluetooth", "ᛒ", "蓝牙"),
            ("airplane", "✈", "飞行模式"),
            ("night_light", "☾", "夜间模式"),
            ("energy_saver", "🔋", "省电模式"),
            ("dnd", "☾", "勿扰模式"),
            ("hotspot", "📡", "移动热点"),
            ("nearby_share", "⇄", "就近共享"),
            ("mic", "🎙", "麦克风"),
            ("snip", "✂", "截屏"),
            ("theme", "◐", "深浅主题"),
            ("project", "⧉", "投影"),
            ("cast", "📺", "投放"),
            ("accessibility", "♿", "辅助功能"),
            ("live_captions", "CC", "实时字幕"),
            ("monitor", "📊", "性能监视"),
            ("taskmgr", "⚡", "任务管理"),
            ("settings", "⚙", "Luma 设置"),
            ("control_panel", "🎛", "控制面板"),
            ("show_desktop", "▭", "显示桌面"),
        ];


pub fn cc_tile_sizes(ids:&[String], sizes:&std::collections::BTreeMap<String,u8>) -> [u8;CC_CATALOG.len()] {
    let mut out=[0;CC_CATALOG.len()];
    for (slot,id) in out.iter_mut().zip(ids) {
        *slot=sizes.get(id).copied().filter(|s|(1..=3).contains(s))
            .unwrap_or(if matches!(id.as_str(),"wifi"|"bluetooth"){2}else{1});
    }
    out
}

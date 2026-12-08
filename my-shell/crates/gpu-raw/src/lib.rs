//! Controlled `unsafe` FFI boundary for D3D11, Direct2D, DirectWrite, DXGI, and DirectComposition.
//! Architecture: ONE `SharedGpuEngine` per process (single D3D11/D2D/DComp/DWrite device) shared
//! across all monitor topbars and the bottom floating Dock to minimize GPU driver memory overhead.

use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use thiserror::Error;

/// Unified 4-state visual feedback descriptor shared across all shell controls
/// (Dock, Start Menu, Top Bar, Tray Overflow, Alt+Tab, Shell Context Menu, Desktop Icons).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ControlFeedbackState {
    pub hovered: bool,
    pub pressed: bool,
    pub disabled: bool,
    pub focused: bool,
}

static SHELL_POINTER_PRESSED: AtomicBool = AtomicBool::new(false);

/// Updates global shell left-button pressed state (called by shell-host on WM_LBUTTONDOWN / WM_LBUTTONUP
/// so both physical clicks and synthetic PostMessage probes render authentic pressed visuals).
#[inline]
pub fn set_shell_pointer_pressed(pressed: bool) {
    SHELL_POINTER_PRESSED.store(pressed, AtomicOrdering::Relaxed);
}

#[inline]
pub fn shell_pointer_pressed() -> bool {
    SHELL_POINTER_PRESSED.load(AtomicOrdering::Relaxed)
}

/// NTSTATUS value returned immediately by `DCompositionWaitForCompositorClock` when
/// the display is turned off or occluded (must back off to avoid CPU spin).
pub const STATUS_GRAPHICS_PRESENT_OCCLUDED: u32 = 0xC01E_0006;

#[derive(Debug, Error)]
pub enum GpuError {
    #[error("Win32/COM graphics error: HRESULT 0x{0:08X}")]
    HResult(u32),
    #[error("GPU device lost (reason HRESULT 0x{reason:08X})")]
    DeviceLost { reason: u32 },
    #[error("Direct2D target must be recreated (D2DERR_RECREATE_TARGET)")]
    RecreateTarget,
    #[error("DXGI factory is stale and must be recreated")]
    FactoryStale,
    #[error("GPU backend is only available on Windows 11")]
    UnsupportedPlatform,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompositorClockResult {
    Signaled,
    EventSignaled(u32),
    Occluded,
    Timeout,
    Unknown(u32),
}

/// Classifies raw return code from `DCompositionWaitForCompositorClock`.
pub fn classify_compositor_wait(raw: u32, handle_count: u32) -> CompositorClockResult {
    const WAIT_OBJECT_0: u32 = 0;
    const WAIT_TIMEOUT: u32 = 0x0000_0102;

    if raw == STATUS_GRAPHICS_PRESENT_OCCLUDED {
        CompositorClockResult::Occluded
    } else if raw == WAIT_TIMEOUT {
        CompositorClockResult::Timeout
    } else if raw == WAIT_OBJECT_0 + handle_count {
        CompositorClockResult::Signaled
    } else if raw < WAIT_OBJECT_0 + handle_count {
        CompositorClockResult::EventSignaled(raw - WAIT_OBJECT_0)
    } else {
        CompositorClockResult::Unknown(raw)
    }
}



/// Unified Topbar right-side hit-test target (Stage F: tray cluster + volume/meta pill + clock pill).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TopbarControlHit {
    None,
    StartPill,
    PrivacyCapsule,
    MonitorPill,
    OverflowButton,
    TrayIcon(usize),
    PenButton,
    TouchKeyboardButton,
    ImeModeButton,
    ImeButton,
    PinnedControl(usize),
    MetaPill,
    ControlCenterPill,
    NotificationButton,
    ClockPill,
    SystemModule(usize),
}

/// Live system telemetry capsule rendered on the Topbar (controlled from Control Center).
#[derive(Debug, Clone)]
pub struct TopbarTelemetryVisual {
    pub visible: bool,
    pub label: String,
    pub cpu_history: [u8; 10],
    pub active: bool,
    pub hovered: bool,
}

impl Default for TopbarTelemetryVisual {
    fn default() -> Self {
        Self {
            visible: false,
            label: String::new(),
            cpu_history: [0; 10],
            active: false,
            hovered: false,
        }
    }
}

/// Live privacy/activity pure-icon breathing badge on Topbar right side (hidden when idle).
#[derive(Debug, Clone, Default)]
pub struct TopbarPrivacyVisual {
    pub active: bool,
    pub glyph: String,
    pub label: String,
    pub is_critical: bool,
    pub hovered: bool,
    pub pulse_alpha: f32,
}

/// Control Center telemetry state passed into `render_control_center`.
#[derive(Debug, Clone)]
pub struct ControlCenterTelemetry {
    pub cpu_pct: u8,
    pub ram_pct: u8,
    pub ram_used_gb: f32,
    pub ram_total_gb: f32,
    pub net_down_label: String,
    pub net_up_label: String,
    pub cpu_history: [u8; 10],
    pub bar_visible: bool,
    pub show_cpu: bool,
    pub show_ram: bool,
    pub show_net: bool,
}

impl Default for ControlCenterTelemetry {
    fn default() -> Self {
        Self {
            cpu_pct: 0,
            ram_pct: 0,
            ram_used_gb: 0.0,
            ram_total_gb: 0.0,
            net_down_label: "0K".to_string(),
            net_up_label: "0K".to_string(),
            cpu_history: [0; 10],
            bar_visible: true,
            show_cpu: true,
            show_ram: true,
            show_net: true,
        }
    }
}

/// Interactive targets inside the standalone System Monitor Popover.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MonitorPopupAction {
    None,
    ToggleBarMonitor,
    ToggleCpu,
    ToggleRam,
    ToggleNet,
    OpenTaskManager,
}

pub const MONITOR_POPUP_WIDTH_DIP: f32 = 318.0;
pub const MONITOR_POPUP_HEIGHT_DIP: f32 = 266.0;
pub const MONITOR_POPUP_PAD_DIP: f32 = 14.0;

pub fn hit_test_monitor_popup(x_dip: f32, y_dip: f32, width_dip: f32, height_dip: f32) -> MonitorPopupAction {
    let pad = MONITOR_POPUP_PAD_DIP;
    // Header status-bar switch (top right)
    if y_dip >= 10.0 && y_dip <= 38.0 && x_dip >= width_dip - pad - 108.0 && x_dip <= width_dip - pad {
        return MonitorPopupAction::ToggleBarMonitor;
    }
    // Metric toggle pills (y = 186..214)
    if y_dip >= 184.0 && y_dip <= 216.0 && x_dip >= pad && x_dip <= width_dip - pad {
        let seg = (width_dip - pad * 2.0 - 12.0) / 3.0;
        if x_dip <= pad + seg {
            return MonitorPopupAction::ToggleCpu;
        }
        if x_dip <= pad + seg * 2.0 + 6.0 {
            return MonitorPopupAction::ToggleRam;
        }
        return MonitorPopupAction::ToggleNet;
    }
    // Footer Task Manager button
    if y_dip >= height_dip - pad - 32.0 && y_dip <= height_dip - pad && x_dip >= pad && x_dip <= width_dip - pad {
        return MonitorPopupAction::OpenTaskManager;
    }
    MonitorPopupAction::None
}

/// Interactive targets inside the standalone Live Privacy Activity Popover.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrivacyPopupAction {
    None,
    ToggleMicMute,
    OpenMicPrivacy,
    OpenLocPrivacy,
}

pub const PRIVACY_POPUP_WIDTH_DIP: f32 = 304.0;
pub const PRIVACY_POPUP_HEIGHT_DIP: f32 = 192.0;
pub const PRIVACY_POPUP_PAD_DIP: f32 = 14.0;

pub fn hit_test_privacy_popup(x_dip: f32, y_dip: f32, width_dip: f32, height_dip: f32) -> PrivacyPopupAction {
    let pad = PRIVACY_POPUP_PAD_DIP;
    let foot_t = height_dip - pad - 32.0;
    if y_dip >= foot_t && y_dip <= height_dip - pad && x_dip >= pad && x_dip <= width_dip - pad {
        let seg = (width_dip - pad * 2.0 - 12.0) / 3.0;
        if x_dip <= pad + seg {
            return PrivacyPopupAction::ToggleMicMute;
        }
        if x_dip <= pad + seg * 2.0 + 6.0 {
            return PrivacyPopupAction::OpenMicPrivacy;
        }
        return PrivacyPopupAction::OpenLocPrivacy;
    }
    PrivacyPopupAction::None
}

/// Visual item for a Control Center button pinned to the Topbar (right of system tray).
#[derive(Debug, Clone)]
pub struct PinnedControlVisual {
    pub id: String,
    pub glyph: String,
    pub tooltip: String,
    pub active: bool,
    pub hovered: bool,
}

/// Unified system module slot rendered in the right zone of the Topbar (after tray apps).
#[derive(Debug, Clone)]
pub struct TopbarModuleVisual {
    pub id: String,
    pub label: String,
    pub width_dip: f32,
    pub active: bool,
    pub badge_count: usize,
}

/// Computed right-side layout for modular Topbar v4 (`Privacy + Tray + Overflow + Ordered System Modules`).
#[derive(Debug, Clone)]
pub struct TopbarRightLayoutV4 {
    pub privacy: Option<(f32, f32, f32, f32)>,
    pub overflow: Option<(f32, f32, f32, f32)>,
    pub tray_slots: Vec<(f32, f32, f32, f32)>,
    pub module_slots: Vec<(f32, f32, f32, f32)>,
    pub right_zone_left: f32,
}

pub fn compute_topbar_right_layout_v4(
    bar_w_dip: f32,
    bar_h_dip: f32,
    exposed_tray_count: usize,
    folded_tray_count: usize,
    privacy_w_dip: f32,
    modules: &[TopbarModuleVisual],
) -> TopbarRightLayoutV4 {
    let top = ((bar_h_dip - TOPBAR_TRAY_SLOT_H_DIP) * 0.5).max(2.0);
    let bottom = (top + TOPBAR_TRAY_SLOT_H_DIP).min(bar_h_dip - 2.0);
    let mut cursor = (bar_w_dip - 8.0).max(160.0);

    let tray_n = exposed_tray_count.min(TOPBAR_TRAY_MAX_VISIBLE);
    let has_tray_mod = modules.iter().any(|m| m.id == "tray");
    let mut module_slots = vec![(0.0, top, 0.0, bottom); modules.len()];
    let mut tray_slots = Vec::new();
    let mut overflow = None;

    for i in (0..modules.len()).rev() {
        if modules[i].id == "tray" {
            let group_r = cursor;
            if folded_tray_count > 0 {
                let l = (cursor - 24.0).max(120.0);
                overflow = Some((l, top, cursor, bottom));
                cursor = l - 4.0;
            }
            let mut slots = vec![(0.0, top, 0.0, bottom); tray_n];
            for ti in (0..tray_n).rev() {
                let l = (cursor - TOPBAR_TRAY_SLOT_W_DIP).max(120.0);
                slots[ti] = (l, top, cursor, bottom);
                cursor = l - 3.0;
            }
            tray_slots = slots;
            module_slots[i] = (cursor, top, group_r, bottom);
            if folded_tray_count > 0 || tray_n > 0 {
                cursor -= 2.0;
            }
        } else {
            let mw = modules[i].width_dip.max(22.0);
            let l = (cursor - mw).max(120.0);
            module_slots[i] = (l, top, cursor, bottom);
            cursor = l - 5.0;
        }
    }

    if !has_tray_mod {
        // Tray module is disabled -> zero tray slots & zero overflow button (Codex Bug #1 & #2)
        tray_slots.clear();
        overflow = None;
    }

    let privacy = if privacy_w_dip > 1.0 {
        let l = (cursor - privacy_w_dip).max(120.0);
        let r = cursor;
        cursor = l - 6.0;
        Some((l, top, r, bottom))
    } else {
        None
    };

    TopbarRightLayoutV4 {
        privacy,
        overflow,
        tray_slots,
        module_slots,
        right_zone_left: cursor,
    }
}

pub fn hit_test_topbar_controls_v4(
    x_dip: f32,
    y_dip: f32,
    bar_w_dip: f32,
    bar_h_dip: f32,
    exposed_tray_count: usize,
    folded_tray_count: usize,
    privacy_w_dip: f32,
    modules: &[TopbarModuleVisual],
) -> TopbarControlHit {
    let y_ok = y_dip >= 2.0 && y_dip <= (bar_h_dip - 2.0).max(4.0);
    if !y_ok {
        return TopbarControlHit::None;
    }
    if x_dip >= 8.0 && x_dip <= 88.0 {
        return TopbarControlHit::StartPill;
    }
    let lay = compute_topbar_right_layout_v4(
        bar_w_dip,
        bar_h_dip,
        exposed_tray_count,
        folded_tray_count,
        privacy_w_dip,
        modules,
    );
    for (i, &(l, t, r, b)) in lay.module_slots.iter().enumerate() {
        if modules.get(i).is_some_and(|m| m.id == "tray") {
            continue;
        }
        if x_dip >= l && x_dip <= r && y_dip >= t && y_dip <= b {
            return TopbarControlHit::SystemModule(i);
        }
    }
    if let Some((l, t, r, b)) = lay.overflow
        && x_dip >= l
        && x_dip <= r
        && y_dip >= t
        && y_dip <= b
    {
        return TopbarControlHit::OverflowButton;
    }
    for (i, &(l, t, r, b)) in lay.tray_slots.iter().enumerate() {
        if x_dip >= l && x_dip <= r && y_dip >= t && y_dip <= b {
            return TopbarControlHit::TrayIcon(i);
        }
    }
    if let Some((l, t, r, b)) = lay.privacy
        && x_dip >= l
        && x_dip <= r
        && y_dip >= t
        && y_dip <= b
    {
        return TopbarControlHit::PrivacyCapsule;
    }
    TopbarControlHit::None
}

/// Audio output device row inside the standalone Volume & Output Device Popover.
#[derive(Debug, Clone)]
pub struct VolumeDeviceVisual {
    pub id: String,
    pub name: String,
    pub is_default: bool,
    pub hovered: bool,
}

/// Per-app audio session row inside the inline Volume Mixer.
#[derive(Debug, Clone)]
pub struct VolumeSessionVisual {
    pub name: String,
    pub volume: f32,
    pub muted: bool,
}

/// Visual item for unified Start-Menu-style Quick Flyouts (Wi-Fi / Bluetooth / IME).
#[derive(Debug, Clone)]
pub struct QuickListItemVisual {
    pub title: String,
    pub subtitle: String,
    pub active: bool,
    pub selected: bool,
    pub secondary_label: Option<String>,
    pub is_section_header: bool,
}

/// Inline Wi-Fi password / hidden network form state rendered inside `QuickListPopup`.
#[derive(Debug, Clone)]
pub struct QuickListWifiFormVisual {
    pub header: String,
    pub is_hidden: bool,
    pub ssid: String,
    pub password: String,
    /// `0` = SSID field (hidden network only), `1` = password field.
    pub focus_field: u8,
    pub show_password: bool,
    pub auto_connect: bool,
    pub connecting: bool,
}

/// Interactive targets inside `QuickListPopup` (Wi-Fi / Bluetooth / IME).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickListAction {
    None,
    BackToControlCenter,
    Refresh,
    ToggleMaster,
    SelectItem(usize),
    SecondaryItem(usize),
    OpenSettings,
    WifiFocusSsid,
    WifiFocusPassword,
    WifiToggleShowPassword,
    WifiToggleAutoConnect,
    WifiSubmitConnect,
    WifiCancelForm,
}

pub const QUICK_LIST_WIDTH_DIP: f32 = 332.0;
pub const QUICK_LIST_PAD_DIP: f32 = 14.0;
pub const QUICK_LIST_ROW_H_DIP: f32 = 50.0;
pub const QUICK_LIST_SECTION_H_DIP: f32 = 26.0;
pub const QUICK_LIST_MAX_ROWS: usize = 8;

pub fn quick_list_item_h_dip(item: &QuickListItemVisual) -> f32 {
    if item.is_section_header {
        QUICK_LIST_SECTION_H_DIP
    } else {
        QUICK_LIST_ROW_H_DIP
    }
}

pub fn quick_list_content_h_dip(items: &[QuickListItemVisual]) -> f32 {
    items.iter().map(quick_list_item_h_dip).sum()
}

pub fn compute_quick_list_height_dip_items(
    items: &[QuickListItemVisual],
    has_status: bool,
    wifi_form: Option<&QuickListWifiFormVisual>,
) -> f32 {
    let max_rows = if wifi_form.is_some() { 5 } else { QUICK_LIST_MAX_ROWS } as f32;
    let max_list_h = max_rows * QUICK_LIST_ROW_H_DIP;
    let list_h = quick_list_content_h_dip(items).clamp(QUICK_LIST_ROW_H_DIP, max_list_h);
    96.0 + quick_list_status_banner_h_dip(has_status)
        + quick_list_wifi_form_h_dip(wifi_form)
        + list_h
}

pub fn quick_list_status_banner_h_dip(has_status: bool) -> f32 {
    if has_status { 32.0 } else { 0.0 }
}

pub fn quick_list_wifi_form_h_dip(form: Option<&QuickListWifiFormVisual>) -> f32 {
    match form {
        Some(f) if f.is_hidden => 166.0,
        Some(_) => 132.0,
        None => 0.0,
    }
}

pub fn compute_quick_list_height_dip(item_count: usize) -> f32 {
    compute_quick_list_height_dip_ex(item_count, false, None)
}

pub fn compute_quick_list_height_dip_ex(
    item_count: usize,
    has_status: bool,
    wifi_form: Option<&QuickListWifiFormVisual>,
) -> f32 {
    let max_rows = if wifi_form.is_some() { 5 } else { QUICK_LIST_MAX_ROWS };
    let rows = item_count.clamp(1, max_rows) as f32;
    96.0 + quick_list_status_banner_h_dip(has_status)
        + quick_list_wifi_form_h_dip(wifi_form)
        + rows * QUICK_LIST_ROW_H_DIP
}

pub fn hit_test_quick_list(
    x_dip: f32,
    y_dip: f32,
    width_dip: f32,
    height_dip: f32,
    items: &[QuickListItemVisual],
    has_master_toggle: bool,
) -> QuickListAction {
    hit_test_quick_list_ex(x_dip, y_dip, width_dip, height_dip, items, has_master_toggle, 0.0, false, None)
}

#[allow(clippy::too_many_arguments)]
pub fn hit_test_quick_list_ex(
    x_dip: f32,
    y_dip: f32,
    width_dip: f32,
    height_dip: f32,
    items: &[QuickListItemVisual],
    has_master_toggle: bool,
    scroll_y_dip: f32,
    has_status: bool,
    wifi_form: Option<&QuickListWifiFormVisual>,
) -> QuickListAction {
    let pad = QUICK_LIST_PAD_DIP;
    if y_dip >= 8.0 && y_dip <= 38.0 && x_dip >= pad && x_dip <= pad + 28.0 {
        return QuickListAction::BackToControlCenter;
    }
    if y_dip >= 10.0 && y_dip <= 36.0 {
        if has_master_toggle {
            if x_dip >= width_dip - pad - 44.0 && x_dip <= width_dip - pad {
                return QuickListAction::ToggleMaster;
            }
            if x_dip >= width_dip - pad - 102.0 && x_dip <= width_dip - pad - 50.0 {
                return QuickListAction::Refresh;
            }
        } else if x_dip >= width_dip - pad - 54.0 && x_dip <= width_dip - pad {
            return QuickListAction::Refresh;
        }
    }

    let mut cur_y = 46.0 + quick_list_status_banner_h_dip(has_status);
    if let Some(form) = wifi_form {
        let fh = quick_list_wifi_form_h_dip(Some(form));
        let box_top = cur_y;
        let box_bot = cur_y + fh - 8.0;
        if x_dip >= pad && x_dip <= width_dip - pad && y_dip >= box_top && y_dip <= box_bot {
            let mut iy = box_top + 28.0;
            if form.is_hidden {
                if y_dip >= iy && y_dip <= iy + 28.0 && x_dip >= pad + 10.0 && x_dip <= width_dip - pad - 10.0 {
                    return QuickListAction::WifiFocusSsid;
                }
                iy += 34.0;
            }
            if y_dip >= iy && y_dip <= iy + 28.0 && x_dip >= pad + 10.0 && x_dip <= width_dip - pad - 10.0 {
                if x_dip >= width_dip - pad - 52.0 {
                    return QuickListAction::WifiToggleShowPassword;
                }
                return QuickListAction::WifiFocusPassword;
            }
            iy += 34.0;
            if y_dip >= iy && y_dip <= iy + 22.0 && x_dip >= pad + 10.0 && x_dip <= width_dip - pad - 10.0 {
                return QuickListAction::WifiToggleAutoConnect;
            }
            iy += 28.0;
            if y_dip >= iy && y_dip <= iy + 28.0 {
                let mid = (pad + 10.0 + width_dip - pad - 10.0) * 0.5;
                if x_dip >= pad + 10.0 && x_dip <= mid - 4.0 {
                    return QuickListAction::WifiSubmitConnect;
                }
                if x_dip >= mid + 4.0 && x_dip <= width_dip - pad - 10.0 {
                    return QuickListAction::WifiCancelForm;
                }
            }
            return QuickListAction::None;
        }
        cur_y += fh;
    }

    let foot_top = height_dip - pad - 30.0;
    if x_dip >= pad && x_dip <= width_dip - pad && y_dip >= foot_top && y_dip <= foot_top + 30.0 {
        return QuickListAction::OpenSettings;
    }

    let list_top = cur_y;
    let list_bottom = (foot_top - 8.0).max(list_top);
    if x_dip >= pad && x_dip <= width_dip - pad && y_dip >= list_top && y_dip <= list_bottom {
        let mut row_y = list_top - scroll_y_dip;
        for (i, item) in items.iter().enumerate() {
            let rh = quick_list_item_h_dip(item);
            let rt = row_y;
            row_y += rh;
            if item.is_section_header {
                continue;
            }
            let rb = rt + rh - 6.0;
            if rb < list_top || rt > list_bottom {
                continue;
            }
            if y_dip >= rt.max(list_top) && y_dip <= rb.min(list_bottom) {
                if item.secondary_label.is_some() && x_dip >= width_dip - pad - 72.0 {
                    return QuickListAction::SecondaryItem(i);
                }
                return QuickListAction::SelectItem(i);
            }
        }
    }
    QuickListAction::None
}

/// Interactive targets inside the standalone Volume & Output Device Popover.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum VolumePopupAction {
    None,
    BackToControlCenter,
    ToggleMute,
    VolumeSlider(f32),
    SelectDevice(usize),
    ToggleMixerExpand,
    ToggleSessionMute(usize),
    SessionVolumeSlider(usize, f32),
    OpenSoundSettings,
}

pub const VOLUME_POPUP_WIDTH_DIP: f32 = 316.0;
pub const VOLUME_POPUP_PAD_DIP: f32 = 14.0;
pub const VOLUME_POPUP_DEV_ROW_H_DIP: f32 = 34.0;
pub const VOLUME_POPUP_MAX_DEVICES: usize = 6;
pub const VOLUME_MIXER_HEADER_H_DIP: f32 = 34.0;
pub const VOLUME_MIXER_ROW_H_DIP: f32 = 44.0;

pub fn compute_volume_popup_height_dip(device_count: usize) -> f32 {
    let rows = device_count.clamp(1, VOLUME_POPUP_MAX_DEVICES) as f32;
    158.0 + rows * VOLUME_POPUP_DEV_ROW_H_DIP
}

/// Computes `(popup_height_dip, visible_mixer_rows)` for Volume Popup with inline `▼` Volume Mixer.
/// Expands inline for all sessions first; scrolls ONLY when `max_height_dip` is insufficient.
pub fn compute_volume_popup_height_dip_v2(
    device_count: usize,
    mixer_expanded: bool,
    session_count: usize,
    max_height_dip: f32,
) -> (f32, usize) {
    let dev_rows = device_count.clamp(1, VOLUME_POPUP_MAX_DEVICES) as f32;
    let base_h = 158.0 + dev_rows * VOLUME_POPUP_DEV_ROW_H_DIP + VOLUME_MIXER_HEADER_H_DIP + 6.0;
    if !mixer_expanded {
        return (base_h.min(max_height_dip.max(220.0)), 0);
    }
    let eff_sessions = session_count.max(1);
    let avail = (max_height_dip - base_h - 6.0).max(VOLUME_MIXER_ROW_H_DIP);
    let max_fit = ((avail / VOLUME_MIXER_ROW_H_DIP).floor() as usize).max(1);
    let vis_rows = eff_sessions.min(max_fit);
    let total_h = (base_h + (vis_rows as f32) * VOLUME_MIXER_ROW_H_DIP + 6.0).min(max_height_dip.max(240.0));
    (total_h, vis_rows)
}

pub fn volume_mixer_slider_rect(width_dip: f32) -> (f32, f32) {
    let left = VOLUME_POPUP_PAD_DIP + 40.0;
    let right = (width_dip - VOLUME_POPUP_PAD_DIP - 44.0).max(left + 60.0);
    (left, right)
}

pub fn volume_popup_slider_rect(width_dip: f32) -> (f32, f32, f32, f32) {
    let left = VOLUME_POPUP_PAD_DIP + 44.0;
    let right = (width_dip - VOLUME_POPUP_PAD_DIP - 52.0).max(left + 60.0);
    (left, 58.0, right, 90.0)
}

pub fn compute_volume_popup_rect(
    anchor_right_x: i32,
    bar_bottom_y: i32,
    popup_w: i32,
    popup_h: i32,
    work_left: i32,
    work_top: i32,
    work_right: i32,
    work_bottom: i32,
) -> (i32, i32) {
    const MARGIN: i32 = 8;
    let min_x = work_left + MARGIN;
    let max_x = (work_right - popup_w - MARGIN).max(min_x);
    let min_y = work_top.max(bar_bottom_y + 4);
    let max_y = (work_bottom - popup_h - MARGIN).max(min_y);
    ((anchor_right_x - popup_w).clamp(min_x, max_x), (bar_bottom_y + 6).clamp(min_y, max_y))
}

pub fn hit_test_volume_popup(
    x_dip: f32,
    y_dip: f32,
    width_dip: f32,
    height_dip: f32,
    device_count: usize,
) -> VolumePopupAction {
    let pad = VOLUME_POPUP_PAD_DIP;
    if y_dip >= 44.0 && y_dip <= 104.0 {
        if x_dip >= pad + 4.0 && x_dip <= pad + 40.0 {
            return VolumePopupAction::ToggleMute;
        }
        let (sl, _, sr, _) = volume_popup_slider_rect(width_dip);
        if x_dip >= sl - 6.0 && x_dip <= sr + 6.0 {
            let ratio = ((x_dip - sl) / (sr - sl).max(1.0)).clamp(0.0, 1.0);
            return VolumePopupAction::VolumeSlider(ratio);
        }
    }
    let dev_top = 122.0;
    let visible = device_count.min(VOLUME_POPUP_MAX_DEVICES);
    for i in 0..visible {
        let rt = dev_top + (i as f32) * VOLUME_POPUP_DEV_ROW_H_DIP;
        let rb = rt + VOLUME_POPUP_DEV_ROW_H_DIP - 4.0;
        if x_dip >= pad && x_dip <= width_dip - pad && y_dip >= rt && y_dip <= rb {
            return VolumePopupAction::SelectDevice(i);
        }
    }
    let foot_top = height_dip - pad - 30.0;
    if x_dip >= pad && x_dip <= width_dip - pad && y_dip >= foot_top && y_dip <= foot_top + 30.0 {
        return VolumePopupAction::OpenSoundSettings;
    }
    VolumePopupAction::None
}

pub fn hit_test_volume_popup_v2(
    x_dip: f32,
    y_dip: f32,
    width_dip: f32,
    height_dip: f32,
    device_count: usize,
    mixer_expanded: bool,
    visible_sessions: usize,
    scroll_offset: usize,
) -> VolumePopupAction {
    let pad = VOLUME_POPUP_PAD_DIP;
    if y_dip >= 8.0 && y_dip <= 38.0 && x_dip >= pad && x_dip <= pad + 28.0 {
        return VolumePopupAction::BackToControlCenter;
    }
    if y_dip >= 44.0 && y_dip <= 104.0 {
        if x_dip >= pad + 4.0 && x_dip <= pad + 40.0 {
            return VolumePopupAction::ToggleMute;
        }
        let (sl, _, sr, _) = volume_popup_slider_rect(width_dip);
        if x_dip >= sl - 6.0 && x_dip <= sr + 6.0 {
            let ratio = ((x_dip - sl) / (sr - sl).max(1.0)).clamp(0.0, 1.0);
            return VolumePopupAction::VolumeSlider(ratio);
        }
    }
    let dev_top = 122.0;
    let visible_dev = device_count.min(VOLUME_POPUP_MAX_DEVICES);
    for i in 0..visible_dev {
        let rt = dev_top + (i as f32) * VOLUME_POPUP_DEV_ROW_H_DIP;
        let rb = rt + VOLUME_POPUP_DEV_ROW_H_DIP - 4.0;
        if x_dip >= pad && x_dip <= width_dip - pad && y_dip >= rt && y_dip <= rb {
            return VolumePopupAction::SelectDevice(i);
        }
    }
    let mixer_hdr_top = dev_top + (device_count.clamp(1, VOLUME_POPUP_MAX_DEVICES) as f32) * VOLUME_POPUP_DEV_ROW_H_DIP + 4.0;
    let mixer_hdr_bot = mixer_hdr_top + VOLUME_MIXER_HEADER_H_DIP - 4.0;
    if x_dip >= pad && x_dip <= width_dip - pad && y_dip >= mixer_hdr_top && y_dip <= mixer_hdr_bot {
        return VolumePopupAction::ToggleMixerExpand;
    }
    if mixer_expanded && visible_sessions > 0 {
        let list_top = mixer_hdr_top + VOLUME_MIXER_HEADER_H_DIP + 2.0;
        let (sl, sr) = volume_mixer_slider_rect(width_dip);
        for vi in 0..visible_sessions {
            let rt = list_top + (vi as f32) * VOLUME_MIXER_ROW_H_DIP;
            let rb = rt + VOLUME_MIXER_ROW_H_DIP - 4.0;
            if y_dip >= rt && y_dip <= rb {
                let real_idx = scroll_offset + vi;
                if x_dip >= pad + 2.0 && x_dip <= pad + 36.0 {
                    return VolumePopupAction::ToggleSessionMute(real_idx);
                }
                if x_dip >= sl - 6.0 && x_dip <= sr + 6.0 {
                    let ratio = ((x_dip - sl) / (sr - sl).max(1.0)).clamp(0.0, 1.0);
                    return VolumePopupAction::SessionVolumeSlider(real_idx, ratio);
                }
            }
        }
    }
    let foot_top = height_dip - pad - 30.0;
    if x_dip >= pad && x_dip <= width_dip - pad && y_dip >= foot_top && y_dip <= foot_top + 30.0 {
        return VolumePopupAction::OpenSoundSettings;
    }
    VolumePopupAction::None
}

/// Interactive targets inside the standalone Mobile-Inspired Status Bar Control Center.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ControlCenterAction {
    None,
    OpenNetworkSettings,
    OpenBluetoothSettings,
    BrightnessSlider(f32),
    ToggleVolumeMute,
    VolumeSlider(f32),
    MediaPrev,
    MediaPlayPause,
    MediaNext,
    ToggleMicMute,
    CycleTheme,
    CycleDockStyle,
    QuickSnip,
    OpenNightLight,
    OpenDisplaySettings,
    OpenSystemSettings,
    OpenSoundSettings,
    LockScreen,
    ToggleMonitorOnBar,
    ToggleMonitorCpu,
    ToggleMonitorRam,
    ToggleMonitorNet,
    ToggleAirplaneMode,
    OpenAccessibility,
    ToggleEnergySaver,
    ToggleLiveCaptions,
    ToggleHotspot,
    ToggleNearbySharing,
    OpenCast,
    OpenProject,
    OpenVolumeMixer,
    OpenBrightnessSettings,
    SelectTab(u8),
    OpenTaskManager,
    OpenLumaSettings,
    OpenSearch,
    ToggleEditMode,
    CcGridTile(usize),
    CcTileArrow(usize),
    MonitorBrightnessSlider(usize, f32),
    EditCcGridItem(usize),
    EditCcPoolItem(usize),
    EditPreviewItem(usize),
    EditPoolItem(usize),
    EditApply,
    EditCancel,
}

pub const CONTROL_CENTER_EDIT_WIDTH_DIP: f32 = 680.0;
pub const CONTROL_CENTER_EDIT_HEIGHT_DIP: f32 = 540.0;

/// Single 1×1 customizable tile in the Modular Control Center 4-column grid.
#[derive(Debug, Clone)]
pub struct CcTileVisual {
    pub id: String,
    pub glyph: String,
    pub label: String,
    pub active: bool,
}

/// Visual state for Dual-Column Edit Mode (Left = Control Center Grid, Right = Topbar Status Strip).
#[derive(Debug, Clone, Default)]
pub struct ControlCenterEditVisual {
    pub active: bool,
    // Left column: Control Center tiles
    pub cc_grid_items: Vec<(String, String, String)>, // (id, glyph, label)
    pub cc_pool_items: Vec<(String, String, String)>, // (id, glyph, label)
    pub cc_insert_slot: Option<usize>,
    // Right column: Topbar modules
    pub preview_items: Vec<(String, String)>,
    pub available_items: Vec<(String, String)>,
    pub insert_slot: Option<usize>,
    // Shared drag ghost & FLIP fly-in/out ghost
    pub dragging_id: Option<String>,
    pub dragging_label: String,
    pub drag_pos_dip: Option<(f32, f32)>,
    pub fly_ghost: Option<(String, f32, f32, f32, f32)>,
    pub preview_scroll_x: f32,
    pub expand_t: f32,
}

/// Computes Control Center modular normal-view vertical brightness slider rect `(l, t, r, b)`.
pub fn control_center_vertical_brightness_rect(width_dip: f32) -> (f32, f32, f32, f32) {
    let pad = CONTROL_CENTER_PAD_DIP;
    let gap = 8.0f32;
    let col_w = (width_dip - pad * 2.0 - gap * 3.0) / 4.0;
    let l = pad + 2.0 * (col_w + gap);
    (l, 120.0, l + col_w, 232.0)
}

/// Computes Control Center modular normal-view vertical volume slider rect `(l, t, r, b)`.
pub fn control_center_vertical_volume_rect(width_dip: f32) -> (f32, f32, f32, f32) {
    let pad = CONTROL_CENTER_PAD_DIP;
    let gap = 8.0f32;
    let col_w = (width_dip - pad * 2.0 - gap * 3.0) / 4.0;
    let l = pad + 3.0 * (col_w + gap);
    (l, 120.0, l + col_w, 232.0)
}

/// Computes Control Center desktop height (main card + optional detached floating media card below).
pub fn compute_cc_desktop_layout_dip(
    tile_count: usize,
    ddc_slider_count: usize,
    show_media_card: bool,
) -> (f32, f32) {
    let tile_rows = ((tile_count.clamp(1, 12) + 2) / 3) as f32;
    let grid_h = tile_rows * 72.0;
    // Two-row sliders: 44 DIP per DDC monitor + 44 DIP for Volume
    let sliders_h = (ddc_slider_count as f32) * 44.0 + 44.0;
    let main_h = 54.0 + grid_h + 10.0 + sliders_h + 50.0;
    let total_h = if show_media_card { main_h + 10.0 + 62.0 } else { main_h };
    (main_h, total_h)
}

/// Hit-tests the Desktop 3-Column Fluent Control Center + conditional DDC brightness sliders + Volume `>` + Detached Media Card.
#[allow(clippy::too_many_arguments)]
#[allow(clippy::too_many_arguments)]
pub fn hit_test_control_center_modular_ex(
    x_dip: f32,
    y_dip: f32,
    width_dip: f32,
    height_dip: f32,
    active_tab: u8,
    tile_count: usize,
    ddc_slider_count: usize,
    show_media_card: bool,
    open_from_bottom: bool,
) -> ControlCenterAction {
    let (main_h, _) = compute_cc_desktop_layout_dip(tile_count, ddc_slider_count, show_media_card);
    if open_from_bottom && show_media_card && main_h + 70.0 <= height_dip + 1.0 {
        if y_dip <= 62.0 {
            return hit_test_control_center_modular(
                x_dip,
                main_h + 10.0 + y_dip,
                width_dip,
                height_dip,
                active_tab,
                tile_count,
                ddc_slider_count,
                show_media_card,
            );
        }
        if y_dip < 70.0 {
            return ControlCenterAction::None;
        }
        return hit_test_control_center_modular(
            x_dip,
            y_dip - 70.0,
            width_dip,
            height_dip,
            active_tab,
            tile_count,
            ddc_slider_count,
            show_media_card,
        );
    }
    hit_test_control_center_modular(
        x_dip,
        y_dip,
        width_dip,
        height_dip,
        active_tab,
        tile_count,
        ddc_slider_count,
        show_media_card,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn hit_test_control_center_modular(
    x_dip: f32,
    y_dip: f32,
    width_dip: f32,
    height_dip: f32,
    active_tab: u8,
    tile_count: usize,
    ddc_slider_count: usize,
    show_media_card: bool,
) -> ControlCenterAction {
    let pad = CONTROL_CENTER_PAD_DIP;
    let (main_h, _) = compute_cc_desktop_layout_dip(tile_count, ddc_slider_count, show_media_card);

    // Detached Floating Media Card below main Control Center (y = main_h + 10 .. main_h + 72)
    if show_media_card && y_dip >= main_h + 10.0 && y_dip <= main_h + 72.0 && x_dip >= 0.0 && x_dip <= width_dip {
        let ctrl_r = width_dip - pad;
        if x_dip >= ctrl_r - 92.0 && x_dip <= ctrl_r - 62.0 {
            return ControlCenterAction::MediaPrev;
        }
        if x_dip >= ctrl_r - 60.0 && x_dip <= ctrl_r - 30.0 {
            return ControlCenterAction::MediaPlayPause;
        }
        if x_dip >= ctrl_r - 28.0 && x_dip <= ctrl_r {
            return ControlCenterAction::MediaNext;
        }
        return ControlCenterAction::None;
    }

    if y_dip > main_h {
        return ControlCenterAction::None;
    }

    // Header: [控制] [监视] on left, [🔍] [✎] on right
    if y_dip >= 12.0 && y_dip <= 44.0 {
        if x_dip >= pad && x_dip <= pad + 56.0 {
            return ControlCenterAction::SelectTab(0);
        }
        if x_dip >= pad + 60.0 && x_dip <= pad + 116.0 {
            return ControlCenterAction::SelectTab(1);
        }
        if x_dip >= width_dip - pad - 64.0 && x_dip <= width_dip - pad - 34.0 {
            return ControlCenterAction::OpenSearch;
        }
        if x_dip >= width_dip - pad - 30.0 && x_dip <= width_dip - pad {
            return ControlCenterAction::ToggleEditMode;
        }
        return ControlCenterAction::None;
    }
    if active_tab == 1 {
        return hit_test_control_center_tab(x_dip, y_dip, width_dip, height_dip, 1);
    }

    // 3-Column Desktop Fluent Quick-Settings Tiles (y = 54 .. 54 + rows*72)
    let gap = 8.0f32;
    let inner_w = (width_dip - pad * 2.0).max(160.0);
    let col_w = (inner_w - gap * 2.0) / 3.0;
    let grid_top = 54.0f32;
    let row_pitch = 72.0f32;
    let vis_tiles = tile_count.min(12);
    for i in 0..vis_tiles {
        let row = i / 3;
        let col = i % 3;
        let l = pad + (col as f32) * (col_w + gap);
        let t = grid_top + (row as f32) * row_pitch;
        if x_dip >= l && x_dip <= l + col_w && y_dip >= t && y_dip <= t + 48.0 {
            if x_dip >= l + col_w - 30.0 {
                return ControlCenterAction::CcTileArrow(i);
            }
            return ControlCenterAction::CcGridTile(i);
        }
    }

    // Two-row sliders section: top row = name / right action, bottom row = full-width slider (pad..w-pad)
    let tile_rows = ((vis_tiles.max(1) + 2) / 3) as f32;
    let mut sy = grid_top + tile_rows * row_pitch + 10.0;
    let sl_l = pad + 6.0;
    let sl_r = width_dip - pad - 6.0;
    for mi in 0..ddc_slider_count {
        if y_dip >= sy + 16.0 && y_dip <= sy + 42.0 && x_dip >= sl_l - 6.0 && x_dip <= sl_r + 6.0 {
            let ratio = ((x_dip - sl_l) / (sl_r - sl_l).max(1.0)).clamp(0.0, 1.0);
            return ControlCenterAction::MonitorBrightnessSlider(mi, ratio);
        }
        sy += 44.0;
    }

    // Volume two-row section: top row (left = mute, right = `21% ›` mixer), bottom row = full-width slider
    if y_dip >= sy && y_dip < sy + 18.0 {
        if x_dip >= pad && x_dip <= pad + 90.0 {
            return ControlCenterAction::ToggleVolumeMute;
        }
        if x_dip >= width_dip - pad - 72.0 && x_dip <= width_dip - pad {
            return ControlCenterAction::OpenVolumeMixer;
        }
    }
    if y_dip >= sy + 18.0 && y_dip <= sy + 44.0 && x_dip >= sl_l - 6.0 && x_dip <= sl_r + 6.0 {
        let ratio = ((x_dip - sl_l) / (sl_r - sl_l).max(1.0)).clamp(0.0, 1.0);
        return ControlCenterAction::VolumeSlider(ratio);
    }

    // Footer bar (y = main_h - 42 .. main_h - 8)
    if y_dip >= main_h - 42.0 && y_dip <= main_h - 8.0 {
        if x_dip >= width_dip - pad - 116.0 {
            return ControlCenterAction::LockScreen;
        }
        if x_dip <= pad + 136.0 {
            return ControlCenterAction::OpenSystemSettings;
        }
    }
    ControlCenterAction::None
}

/// Right-column topbar preview strip rects in Dual-Column Edit Mode (`x = mid+10 .. width-pad-8, y = 76..106`).
pub fn compute_cc_edit_preview_max_scroll(width_dip: f32, count: usize) -> f32 {
    let pad = CONTROL_CENTER_PAD_DIP;
    let right_l = width_dip * 0.5 + 8.0;
    let avail_w = (width_dip - pad - 6.0 - (right_l + 6.0)).max(80.0);
    if count == 0 { return 0.0; }
    let pill_w = 52.0f32;
    let gap = 5.0f32;
    let total_w = pill_w * (count as f32) + gap * (count.saturating_sub(1) as f32);
    (total_w - avail_w).max(0.0)
}

pub fn compute_cc_edit_preview_rects(width_dip: f32, count: usize, scroll_x: f32) -> Vec<(f32, f32, f32, f32)> {
    let pad = CONTROL_CENTER_PAD_DIP;
    let right_l = width_dip * 0.5 + 8.0;
    let strip_l = right_l + 6.0;
    let strip_r = width_dip - pad - 6.0;
    let avail_w = (strip_r - strip_l).max(80.0);
    if count == 0 {
        return Vec::new();
    }
    let pill_w = 52.0f32;
    let gap = 5.0f32;
    let total_w = pill_w * (count as f32) + gap * (count.saturating_sub(1) as f32);
    let max_s = (total_w - avail_w).max(0.0);
    let sx = scroll_x.clamp(0.0, max_s);
    let start_x = if total_w <= avail_w { strip_r - total_w } else { strip_l - sx };
    let mut rects = Vec::with_capacity(count);
    for i in 0..count {
        let l = start_x + (i as f32) * (pill_w + gap);
        rects.push((l, 77.0, l + pill_w, 105.0));
    }
    rects
}

/// Returns right-column drop insertion slot `0..=preview_count` when dragging over topbar preview strip.
pub fn compute_cc_edit_insert_slot(x_dip: f32, y_dip: f32, width_dip: f32, preview_count: usize, scroll_x: f32) -> Option<usize> {
    let right_l = width_dip * 0.5 + 4.0;
    if y_dip < 62.0 || y_dip > 124.0 || x_dip < right_l || x_dip > width_dip - CONTROL_CENTER_PAD_DIP {
        return None;
    }
    let rects = compute_cc_edit_preview_rects(width_dip, preview_count, scroll_x);
    if rects.is_empty() {
        return Some(0);
    }
    for (i, &(l, _, r, _)) in rects.iter().enumerate() {
        let mid = (l + r) * 0.5;
        if x_dip < mid {
            return Some(i);
        }
    }
    Some(preview_count)
}

/// Returns left-column Control Center grid drop slot `0..=cc_count` when dragging over left upper grid.
pub fn compute_cc_edit_grid_slot(x_dip: f32, y_dip: f32, width_dip: f32, cc_count: usize) -> Option<usize> {
    let pad = CONTROL_CENTER_PAD_DIP;
    let left_r = width_dip * 0.5 - 8.0;
    if x_dip < pad || x_dip > left_r || y_dip < 68.0 || y_dip > 266.0 {
        return None;
    }
    let gap = 6.0f32;
    let col_w = ((left_r - pad) - gap * 3.0) / 4.0;
    let cell_h = 56.0f32;
    let col = (((x_dip - pad) / (col_w + gap)).floor() as isize).clamp(0, 3) as usize;
    let row = (((y_dip - 72.0) / (cell_h + gap)).floor() as isize).clamp(0, 2) as usize;
    let idx = row * 4 + col;
    Some(idx.min(cc_count))
}

pub fn hit_test_control_center_edit(
    x_dip: f32,
    y_dip: f32,
    width_dip: f32,
    height_dip: f32,
    edit: &ControlCenterEditVisual,
) -> ControlCenterAction {
    let pad = CONTROL_CENTER_PAD_DIP;
    let mid = width_dip * 0.5;
    let left_r = mid - 8.0;
    let right_l = mid + 8.0;

    // Top-right close
    if y_dip >= 10.0 && y_dip <= 40.0 && x_dip >= width_dip - pad - 30.0 && x_dip <= width_dip - pad {
        return ControlCenterAction::EditCancel;
    }

    // Bottom Apply / Cancel bar
    let foot_t = height_dip - 44.0;
    let foot_b = height_dip - 12.0;
    if y_dip >= foot_t && y_dip <= foot_b && x_dip >= pad && x_dip <= width_dip - pad {
        if x_dip <= mid - 6.0 {
            return ControlCenterAction::EditApply;
        }
        if x_dip >= mid + 6.0 {
            return ControlCenterAction::EditCancel;
        }
    }

    // LEFT COLUMN: Control Center 4-col grid (y = 72..262) + 4-col pool (y = 290..height-52)
    if x_dip >= pad && x_dip <= left_r {
        let gap = 6.0f32;
        let col_w = ((left_r - pad) - gap * 3.0) / 4.0;
        let cell_h = 56.0f32;
        if y_dip >= 72.0 && y_dip <= 262.0 {
            for i in 0..edit.cc_grid_items.len().min(12) {
                let row = i / 4;
                let col = i % 4;
                let l = pad + (col as f32) * (col_w + gap);
                let t = 72.0 + (row as f32) * (cell_h + gap);
                if x_dip >= l && x_dip <= l + col_w && y_dip >= t && y_dip <= t + cell_h {
                    return ControlCenterAction::EditCcGridItem(i);
                }
            }
        }
        let pool_top = 292.0f32;
        let pool_h = 42.0f32;
        if y_dip >= pool_top && y_dip <= foot_t - 8.0 {
            for i in 0..edit.cc_pool_items.len().min(16) {
                let row = i / 4;
                let col = i % 4;
                let l = pad + (col as f32) * (col_w + gap);
                let t = pool_top + (row as f32) * (pool_h + gap);
                if t + pool_h > foot_t - 4.0 {
                    break;
                }
                if x_dip >= l && x_dip <= l + col_w && y_dip >= t && y_dip <= t + pool_h {
                    return ControlCenterAction::EditCcPoolItem(i);
                }
            }
        }
        return ControlCenterAction::None;
    }

    // RIGHT COLUMN: Topbar preview strip (y = 72..112) + 3-col available pool (y = 158..foot_t-8)
    if x_dip >= right_l && x_dip <= width_dip - pad {
        let prects = compute_cc_edit_preview_rects(width_dip, edit.preview_items.len(), edit.preview_scroll_x);
        for (i, &(l, t, r, b)) in prects.iter().enumerate() {
            if x_dip >= l && x_dip <= r && y_dip >= t && y_dip <= b {
                return ControlCenterAction::EditPreviewItem(i);
            }
        }
        let cols = 3usize;
        let gap = 7.0f32;
        let rw = (width_dip - pad - right_l).max(120.0);
        let tile_w = (rw - gap * 2.0) / 3.0;
        let tile_h = 42.0f32;
        let pool_top = 158.0f32;
        if y_dip >= pool_top && y_dip <= foot_t - 8.0 {
            for i in 0..edit.available_items.len() {
                let row = i / cols;
                let col = i % cols;
                let l = right_l + (col as f32) * (tile_w + gap);
                let t = pool_top + (row as f32) * (tile_h + gap);
                if t + tile_h > foot_t - 4.0 {
                    break;
                }
                if x_dip >= l && x_dip <= l + tile_w && y_dip >= t && y_dip <= t + tile_h {
                    return ControlCenterAction::EditPoolItem(i);
                }
            }
        }
    }
    ControlCenterAction::None
}

#[derive(Debug, Clone, Default)]
pub struct ControlCenterExtras {
    pub wifi_ssid: String,
    pub bt_device: String,
    pub airplane_mode: bool,
    pub energy_saver: bool,
    pub live_captions: bool,
    pub night_light: bool,
    pub hotspot_active: bool,
    pub nearby_sharing: bool,
    pub media_label: String,
}

impl ControlCenterAction {
    /// Returns the pinnable control ID for tiles that can be pinned to the Topbar right-of-tray zone.
    pub const fn pin_id(self) -> Option<&'static str> {
        match self {
            Self::OpenNetworkSettings => Some("wifi"),
            Self::OpenBluetoothSettings => Some("bluetooth"),
            Self::ToggleMicMute => Some("mic"),
            Self::CycleTheme => Some("theme"),
            Self::CycleDockStyle => Some("dock"),
            Self::QuickSnip => Some("snip"),
            Self::OpenNightLight => Some("night"),
            Self::OpenDisplaySettings => Some("display"),
            Self::OpenSystemSettings => Some("settings"),
            _ => None,
        }
    }
}

pub const SETTINGS_WIN_WIDTH_DIP: f32 = 690.0;
pub const SETTINGS_WIN_HEIGHT_DIP: f32 = 520.0;
pub const SETTINGS_SIDEBAR_W_DIP: f32 = 160.0;
pub const SETTINGS_HEADER_H_DIP: f32 = 44.0;
pub const SETTINGS_TAB_COUNT: usize = 7;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsWinAction {
    None,
    Close,
    DragHeader,
    SelectTab(usize),
    SetDockStyle(u8),
    ResetDockOrder,
    SetThemeMode(u8),
    SetMotionLevel(u8),
    SetTopbarPosition(bool),
    ToggleMonitorBar,
    ToggleMonitorCpu,
    ToggleMonitorRam,
    ToggleMonitorNet,
    ResetPinnedControls,
    ToggleLinkBrightness,
    MonitorBrightnessPct(usize, u8),
    RefreshMonitors,
    ToggleFilesPref(u8),
    SetFilesDefaultView(u8),
    SetFilesGroupBy(u8),
    ToggleCtxMenuPref(u8),
    ToggleTakeoverTaskbar,
    ToggleTakeoverDesktop,
    ToggleTakeoverFileManager,
    CheckForUpdates,
    OpenUpdateDownload,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnboardingAction {
    None,
    ToggleTaskbar,
    ToggleDesktop,
    ToggleFileManager,
    Confirm,
    Cancel,
}

pub const ONBOARDING_WIDTH_DIP: f32 = 460.0;
pub const ONBOARDING_HEIGHT_DIP: f32 = 416.0;

pub fn hit_test_onboarding_dialog(x_dip: f32, y_dip: f32, width_dip: f32, height_dip: f32) -> OnboardingAction {
    let pad = 22.0f32;
    for (i, act) in [
        OnboardingAction::ToggleTaskbar,
        OnboardingAction::ToggleDesktop,
        OnboardingAction::ToggleFileManager,
    ]
    .iter()
    .enumerate()
    {
        let top = 84.0 + (i as f32) * 76.0;
        if x_dip >= pad && x_dip <= width_dip - pad && y_dip >= top && y_dip <= top + 66.0 {
            return *act;
        }
    }
    let btn_top = height_dip - 56.0;
    let btn_bot = height_dip - 18.0;
    if y_dip >= btn_top && y_dip <= btn_bot {
        if x_dip >= pad && x_dip <= pad + 110.0 {
            return OnboardingAction::Cancel;
        }
        if x_dip >= width_dip - pad - 156.0 && x_dip <= width_dip - pad {
            return OnboardingAction::Confirm;
        }
    }
    OnboardingAction::None
}

#[derive(Debug, Clone)]
pub struct SettingsMonitorSlider {
    pub name: String,
    pub brightness: f32,
    pub supported: bool,
}

#[derive(Debug, Clone)]
pub struct SettingsWinState {
    pub active_tab: usize,
    pub scroll_y: f32,
    pub dock_style_idx: u8,
    pub theme_mode_idx: u8,
    pub motion_level_idx: u8,
    pub topbar_bottom: bool,
    pub show_monitor_bar: bool,
    pub show_cpu: bool,
    pub show_ram: bool,
    pub show_net: bool,
    pub monitor_count: usize,
    pub link_brightness: bool,
    pub monitors: Vec<SettingsMonitorSlider>,
    // Unified Luma Files preferences (Tab 4)
    pub files_show_hidden: bool,
    pub files_show_system: bool,
    pub files_show_extensions: bool,
    pub files_show_checkboxes: bool,
    pub files_show_nav_pane: bool,
    pub files_compact_rows: bool,
    pub files_preview_open: bool,
    pub files_default_view_idx: u8,
    pub files_group_by_idx: u8,
    // Unified Context Menu preferences (Tab 5)
    pub ctx_load_shell_exts: bool,
    pub ctx_show_open_with: bool,
    // System Takeover & Online Updater (Tab 6)
    pub takeover_taskbar: bool,
    pub takeover_desktop: bool,
    pub takeover_file_manager: bool,
    pub detected_task_manager: String,
    pub app_version: String,
    pub update_status: String,
    pub has_update_download: bool,
    pub ctx_show_new_tab: bool,
    pub ctx_show_copy_path: bool,
    pub ctx_show_zip: bool,
    pub ctx_show_sendto: bool,
    pub ctx_show_tags_row: bool,
}

/// Computes total scrollable content height (in DIP) for each unified Settings tab.
pub fn settings_tab_content_height(active_tab: usize, monitor_count: usize) -> f32 {
    match active_tab {
        0 => 3.0 * 64.0 + 14.0 + 38.0 + 16.0,
        1 => 3.0 * 64.0 + 12.0 + 24.0 + 42.0 + 28.0 + 16.0,
        2 => 64.0 + 4.0 * 50.0 + 12.0 + 38.0 + 16.0,
        3 => 54.0 + (monitor_count.clamp(1, 4) as f32) * 76.0 + 10.0 + 38.0 + 16.0,
        4 => 7.0 * 48.0 + 14.0 + 24.0 + 40.0 + 14.0 + 24.0 + 40.0 + 16.0,
        5 => 50.0 + 24.0 + 6.0 * 48.0 + 16.0,
        _ => 360.0,
    }
}

pub fn hit_test_settings_window(
    x_dip: f32,
    y_dip: f32,
    width_dip: f32,
    height_dip: f32,
    active_tab: usize,
) -> SettingsWinAction {
    hit_test_settings_window_scrolled(x_dip, y_dip, width_dip, height_dip, active_tab, 0.0)
}

pub fn hit_test_settings_window_scrolled(
    x_dip: f32,
    y_dip: f32,
    width_dip: f32,
    height_dip: f32,
    active_tab: usize,
    scroll_y: f32,
) -> SettingsWinAction {
    // Top header bar (close button on right, draggable area elsewhere)
    if y_dip >= 0.0 && y_dip <= SETTINGS_HEADER_H_DIP {
        if x_dip >= width_dip - 42.0 && x_dip <= width_dip - 10.0 && y_dip >= 8.0 && y_dip <= 36.0 {
            return SettingsWinAction::Close;
        }
        return SettingsWinAction::DragHeader;
    }

    // Left navigation sidebar (7 unified tabs)
    if x_dip >= 12.0 && x_dip <= SETTINGS_SIDEBAR_W_DIP - 10.0 && y_dip >= SETTINGS_HEADER_H_DIP + 10.0 {
        let rel_y = y_dip - (SETTINGS_HEADER_H_DIP + 10.0);
        let idx = (rel_y / 42.0).floor() as usize;
        if idx < SETTINGS_TAB_COUNT && (rel_y - (idx as f32) * 42.0) <= 36.0 {
            return SettingsWinAction::SelectTab(idx);
        }
        return SettingsWinAction::None;
    }

    // Right scrollable content viewport
    let cx0 = SETTINGS_SIDEBAR_W_DIP + 16.0;
    let cx1 = width_dip - 22.0;
    let content_top = SETTINGS_HEADER_H_DIP + 46.0;
    let content_bottom = height_dip - 14.0;
    if x_dip < cx0 || x_dip > cx1 || y_dip < content_top || y_dip > content_bottom {
        return SettingsWinAction::None;
    }
    let y = y_dip + scroll_y;
    match active_tab {
        0 => {
            for i in 0..3usize {
                let top = content_top + (i as f32) * 64.0;
                if y >= top && y <= top + 56.0 {
                    return SettingsWinAction::SetDockStyle(i as u8);
                }
            }
            let rst_top = content_top + 3.0 * 64.0 + 14.0;
            if y >= rst_top && y <= rst_top + 38.0 {
                return SettingsWinAction::ResetDockOrder;
            }
        }
        1 => {
            for i in 0..3usize {
                let top = content_top + (i as f32) * 64.0;
                if y >= top && y <= top + 56.0 {
                    return SettingsWinAction::SetThemeMode(i as u8);
                }
            }
            let m_top = content_top + 3.0 * 64.0 + 36.0;
            if y >= m_top && y <= m_top + 40.0 {
                let seg_w = (cx1 - cx0 - 8.0) / 3.0;
                for i in 0..3usize {
                    let sx0 = cx0 + 4.0 + (i as f32) * seg_w;
                    if x_dip >= sx0 && x_dip <= sx0 + seg_w {
                        return SettingsWinAction::SetMotionLevel(i as u8);
                    }
                }
            }
        }
        2 => {
            // Topbar position segmented control (y = content_top + 22 .. + 58)
            let pos_top = content_top + 22.0;
            if y >= pos_top && y <= pos_top + 38.0 {
                let mid = (cx0 + cx1) * 0.5;
                return SettingsWinAction::SetTopbarPosition(x_dip >= mid);
            }
            let base = content_top + 68.0;
            let acts = [
                SettingsWinAction::ToggleMonitorBar,
                SettingsWinAction::ToggleMonitorCpu,
                SettingsWinAction::ToggleMonitorRam,
                SettingsWinAction::ToggleMonitorNet,
            ];
            for (i, act) in acts.iter().enumerate() {
                let top = base + (i as f32) * 50.0;
                if y >= top && y <= top + 42.0 {
                    return *act;
                }
            }
            let rst_top = base + 4.0 * 50.0 + 12.0;
            if y >= rst_top && y <= rst_top + 38.0 {
                return SettingsWinAction::ResetPinnedControls;
            }
        }
        3 => {
            if y >= content_top && y <= content_top + 42.0 {
                return SettingsWinAction::ToggleLinkBrightness;
            }
            let cards_top = content_top + 54.0;
            let sl = cx0 + 14.0;
            let sr = (cx1 - 54.0).max(sl + 80.0);
            for i in 0..4usize {
                let ct = cards_top + (i as f32) * 76.0;
                if y >= ct + 26.0 && y <= ct + 66.0 && x_dip >= sl - 8.0 && x_dip <= sr + 8.0 {
                    let ratio = ((x_dip - sl) / (sr - sl).max(1.0)).clamp(0.0, 1.0);
                    let pct = (ratio * 100.0).round() as u8;
                    return SettingsWinAction::MonitorBrightnessPct(i, pct);
                }
            }
            let ref_top = cards_top + 3.0 * 76.0 + 10.0;
            if y >= ref_top && y <= ref_top + 38.0 {
                return SettingsWinAction::RefreshMonitors;
            }
        }
        4 => {
            // Tab 4: Unified Luma Files Settings (7 toggle rows + Default View segmented + Group By segmented)
            for i in 0..7usize {
                let top = content_top + (i as f32) * 48.0;
                if y >= top && y <= top + 42.0 {
                    return SettingsWinAction::ToggleFilesPref(i as u8);
                }
            }
            let view_top = content_top + 7.0 * 48.0 + 38.0;
            if y >= view_top && y <= view_top + 40.0 {
                let seg_w = (cx1 - cx0 - 8.0) / 4.0;
                for i in 0..4usize {
                    let sx0 = cx0 + 4.0 + (i as f32) * seg_w;
                    if x_dip >= sx0 && x_dip <= sx0 + seg_w {
                        return SettingsWinAction::SetFilesDefaultView(i as u8);
                    }
                }
            }
            let grp_top = view_top + 40.0 + 38.0;
            if y >= grp_top && y <= grp_top + 40.0 {
                let seg_w = (cx1 - cx0 - 8.0) / 5.0;
                for i in 0..5usize {
                    let sx0 = cx0 + 4.0 + (i as f32) * seg_w;
                    if x_dip >= sx0 && x_dip <= sx0 + seg_w {
                        return SettingsWinAction::SetFilesGroupBy(i as u8);
                    }
                }
            }
        }
        5 => {
            // Tab 5: Unified Context Menu Settings (1 master toggle + 6 built-in toggles)
            if y >= content_top && y <= content_top + 42.0 {
                return SettingsWinAction::ToggleCtxMenuPref(0);
            }
            let list_top = content_top + 74.0;
            for i in 0..6usize {
                let top = list_top + (i as f32) * 48.0;
                if y >= top && y <= top + 42.0 {
                    return SettingsWinAction::ToggleCtxMenuPref((i + 1) as u8);
                }
            }
        }
        _ => {
            // Tab 6: System Takeover (3 toggles) + Online Update buttons
            for (i, act) in [
                SettingsWinAction::ToggleTakeoverTaskbar,
                SettingsWinAction::ToggleTakeoverDesktop,
                SettingsWinAction::ToggleTakeoverFileManager,
            ]
            .iter()
            .enumerate()
            {
                let top = content_top + (i as f32) * 48.0;
                if y >= top && y <= top + 42.0 {
                    return *act;
                }
            }
            let upd_btn_top = content_top + 3.0 * 48.0 + 96.0;
            if y >= upd_btn_top && y <= upd_btn_top + 34.0 {
                if x_dip >= cx0 && x_dip <= cx0 + 132.0 {
                    return SettingsWinAction::CheckForUpdates;
                }
                if x_dip >= cx0 + 144.0 && x_dip <= cx0 + 296.0 {
                    return SettingsWinAction::OpenUpdateDownload;
                }
            }
        }
    }
    SettingsWinAction::None
}

pub const CONTROL_CENTER_WIDTH_DIP: f32 = 372.0;
pub const CONTROL_CENTER_TIER2_DY: f32 = 0.0;
pub const CONTROL_CENTER_HEIGHT_DIP: f32 = 544.0;
pub const CONTROL_CENTER_MEDIA_EXTRA_H_DIP: f32 = 0.0;
pub const CONTROL_CENTER_PAD_DIP: f32 = 14.0;

pub const fn compute_control_center_height_dip(_media_playing: bool) -> f32 {
    CONTROL_CENTER_HEIGHT_DIP
}

pub fn compute_control_center_rect(
    anchor_right_x: i32,
    bar_bottom_y: i32,
    popup_w: i32,
    popup_h: i32,
    work_left: i32,
    work_top: i32,
    work_right: i32,
    work_bottom: i32,
) -> (i32, i32) {
    const MARGIN: i32 = 8;
    let min_x = work_left + MARGIN;
    let max_x = (work_right - popup_w - MARGIN).max(min_x);
    let min_y = work_top.max(bar_bottom_y + 4);
    let max_y = (work_bottom - popup_h - MARGIN).max(min_y);
    ((anchor_right_x - popup_w).clamp(min_x, max_x), (bar_bottom_y + 6).clamp(min_y, max_y))
}

pub fn control_center_brightness_rect(width_dip: f32) -> (f32, f32, f32, f32) {
    let left = CONTROL_CENTER_PAD_DIP + 42.0;
    let right = (width_dip - CONTROL_CENTER_PAD_DIP - 48.0).max(left + 60.0);
    (left, 288.0 + CONTROL_CENTER_TIER2_DY, right, 316.0 + CONTROL_CENTER_TIER2_DY)
}

pub fn control_center_volume_rect(width_dip: f32) -> (f32, f32, f32, f32) {
    let left = CONTROL_CENTER_PAD_DIP + 42.0;
    let right = (width_dip - CONTROL_CENTER_PAD_DIP - 80.0).max(left + 60.0);
    (left, 344.0 + CONTROL_CENTER_TIER2_DY, right, 372.0 + CONTROL_CENTER_TIER2_DY)
}

pub fn hit_test_control_center(
    x_dip: f32,
    y_dip: f32,
    width_dip: f32,
    height_dip: f32,
) -> ControlCenterAction {
    hit_test_control_center_tab(x_dip, y_dip, width_dip, height_dip, 0)
}

pub fn hit_test_control_center_tab(
    x_dip: f32,
    y_dip: f32,
    width_dip: f32,
    height_dip: f32,
    active_tab: u8,
) -> ControlCenterAction {
    let pad = CONTROL_CENTER_PAD_DIP;
    let inner_w = (width_dip - pad * 2.0).max(120.0);

    // Top Header: [控制] [监视] on left, [🔍] [✎] on right (y = 12..44)
    if y_dip >= 12.0 && y_dip <= 44.0 {
        if x_dip >= pad && x_dip <= pad + 56.0 {
            return ControlCenterAction::SelectTab(0);
        }
        if x_dip >= pad + 60.0 && x_dip <= pad + 116.0 {
            return ControlCenterAction::SelectTab(1);
        }
        if x_dip >= width_dip - pad - 64.0 && x_dip <= width_dip - pad - 34.0 {
            return ControlCenterAction::OpenSearch;
        }
        if x_dip >= width_dip - pad - 30.0 && x_dip <= width_dip - pad {
            return ControlCenterAction::ToggleEditMode;
        }
        return ControlCenterAction::None;
    }

    if active_tab == 1 {
        let toggles = [
            ControlCenterAction::ToggleMonitorOnBar,
            ControlCenterAction::ToggleMonitorCpu,
            ControlCenterAction::ToggleMonitorRam,
            ControlCenterAction::ToggleMonitorNet,
        ];
        for (i, act) in toggles.iter().enumerate() {
            let ty = 306.0 + (i as f32) * 34.0;
            if y_dip >= ty && y_dip <= ty + 30.0 && x_dip >= pad && x_dip <= width_dip - pad {
                return *act;
            }
        }
        if y_dip >= height_dip - 44.0 && y_dip <= height_dip - 6.0 {
            if x_dip < width_dip * 0.62 {
                return ControlCenterAction::OpenTaskManager;
            } else {
                return ControlCenterAction::ToggleMonitorOnBar;
            }
        }
        return ControlCenterAction::None;
    }

    // Tab 0: 控制
    if y_dip >= 54.0 && y_dip <= 186.0 && x_dip >= pad && x_dip <= width_dip - pad {
        if y_dip >= 154.0 {
            return ControlCenterAction::ToggleHotspot;
        }
        return ControlCenterAction::OpenNetworkSettings;
    }
    if y_dip >= 196.0 && y_dip <= 304.0 && x_dip >= pad && x_dip <= width_dip - pad {
        return ControlCenterAction::OpenBluetoothSettings;
    }
    if y_dip >= 314.0 && y_dip <= 350.0 && x_dip >= pad && x_dip <= width_dip - pad {
        return ControlCenterAction::SelectTab(1);
    }
    let sl = pad + 44.0;
    let sr = (width_dip - pad - 48.0).max(sl + 60.0);
    if y_dip >= 360.0 && y_dip <= 390.0 {
        if x_dip < sl - 4.0 {
            return ControlCenterAction::ToggleVolumeMute;
        }
        if x_dip > sr + 6.0 {
            return ControlCenterAction::OpenVolumeMixer;
        }
        let ratio = ((x_dip - sl) / (sr - sl)).clamp(0.0, 1.0);
        return ControlCenterAction::VolumeSlider(ratio);
    }
    if y_dip >= 394.0 && y_dip <= 424.0 {
        if x_dip > sr + 6.0 {
            return ControlCenterAction::OpenBrightnessSettings;
        }
        let ratio = ((x_dip - sl) / (sr - sl)).clamp(0.0, 1.0);
        return ControlCenterAction::BrightnessSlider(ratio);
    }
    if y_dip >= 434.0 && y_dip <= 490.0 && x_dip >= pad && x_dip <= width_dip - pad {
        let gap = 6.0;
        let tile_w = (inner_w - gap * 5.0) / 6.0;
        let idx = ((x_dip - pad) / (tile_w + gap)).floor() as isize;
        let acts = [
            ControlCenterAction::ToggleAirplaneMode,
            ControlCenterAction::OpenNightLight,
            ControlCenterAction::ToggleMicMute,
            ControlCenterAction::QuickSnip,
            ControlCenterAction::CycleTheme,
            ControlCenterAction::OpenDisplaySettings,
        ];
        if (0..6).contains(&idx) {
            return acts[idx as usize];
        }
    }
    if y_dip >= height_dip - 44.0 && y_dip <= height_dip - 6.0 {
        if x_dip >= width_dip - pad - 116.0 {
            return ControlCenterAction::LockScreen;
        }
        if x_dip <= pad + 136.0 {
            return ControlCenterAction::OpenSystemSettings;
        }
    }
    ControlCenterAction::None
}

pub fn compute_topbar_right_layout(
    bar_w_dip: f32,
    bar_h_dip: f32,
    tray_total_count: usize,
    pinned_count: usize,
) -> (
    Option<(f32, f32, f32, f32)>,     // overflow button
    Vec<(f32, f32, f32, f32)>,        // visible tray slots
    Vec<(f32, f32, f32, f32)>,        // user-pinned control slots (right of tray!)
    (f32, f32, f32, f32),             // volume pill (MetaPill)
    (f32, f32, f32, f32),             // control center button
    (f32, f32, f32, f32),             // clock pill
) {
    let top = ((bar_h_dip - TOPBAR_TRAY_SLOT_H_DIP) * 0.5).max(2.0);
    let bottom = (top + TOPBAR_TRAY_SLOT_H_DIP).min(bar_h_dip - 2.0);
    let clock = ((bar_w_dip - 76.0).max(160.0), 4.0, (bar_w_dip - 6.0).max(180.0), (bar_h_dip - 4.0).max(10.0));
    let cc = ((clock.0 - 34.0).max(120.0), top, (clock.0 - 6.0).max(140.0), bottom);
    let vol = ((cc.0 - 68.0).max(100.0), 4.0, (cc.0 - 6.0).max(120.0), (bar_h_dip - 4.0).max(10.0));

    let p_count = pinned_count.min(6);
    let p_w = 26.0f32;
    let p_gap = 4.0f32;
    let mut pinned_slots = Vec::with_capacity(p_count);
    let pinned_right_anchor = vol.0 - 8.0;
    let pinned_total_w = if p_count > 0 {
        (p_count as f32) * p_w + (p_count.saturating_sub(1) as f32) * p_gap
    } else {
        0.0
    };
    let pinned_start_x = (pinned_right_anchor - pinned_total_w).max(140.0);
    for i in 0..p_count {
        let l = pinned_start_x + (i as f32) * (p_w + p_gap);
        pinned_slots.push((l, top, l + p_w, bottom));
    }

    let tray_right_anchor = if p_count > 0 { pinned_start_x - 10.0 } else { vol.0 - 10.0 };
    let n = tray_total_count.min(TOPBAR_TRAY_MAX_VISIBLE);
    let mut tray_slots = Vec::with_capacity(n);
    let mut overflow_btn = None;
    if n > 0 && bar_w_dip >= 360.0 {
        let total_w = (n as f32) * TOPBAR_TRAY_SLOT_W_DIP + (n.saturating_sub(1) as f32) * TOPBAR_TRAY_GAP_DIP;
        let start_x = (tray_right_anchor - total_w).max(140.0);
        for i in 0..n {
            let l = start_x + (i as f32) * (TOPBAR_TRAY_SLOT_W_DIP + TOPBAR_TRAY_GAP_DIP);
            let r = l + TOPBAR_TRAY_SLOT_W_DIP;
            if r <= tray_right_anchor + 1.0 {
                tray_slots.push((l, top, r, bottom));
            }
        }
        if tray_total_count > TOPBAR_TRAY_MAX_VISIBLE {
            let br = start_x - TOPBAR_TRAY_GAP_DIP;
            let bl = br - TOPBAR_OVERFLOW_BTN_W_DIP;
            if bl >= 110.0 {
                overflow_btn = Some((bl, top, br, bottom));
            }
        }
    }
    (overflow_btn, tray_slots, pinned_slots, vol, cc, clock)
}

pub fn hit_test_topbar_controls_v2(
    x_dip: f32,
    y_dip: f32,
    bar_w_dip: f32,
    bar_h_dip: f32,
    tray_total_count: usize,
    pinned_count: usize,
) -> TopbarControlHit {
    let y_ok = y_dip >= 2.0 && y_dip <= (bar_h_dip - 2.0).max(4.0);
    if !y_ok {
        return TopbarControlHit::None;
    }
    if x_dip >= 10.0 && x_dip <= 76.0 {
        return TopbarControlHit::StartPill;
    }
    let (ov, tray_slots, pinned_slots, vol, cc, clock) =
        compute_topbar_right_layout(bar_w_dip, bar_h_dip, tray_total_count, pinned_count);
    if x_dip >= clock.0 && x_dip <= clock.2 {
        return TopbarControlHit::ClockPill;
    }
    if x_dip >= cc.0 && x_dip <= cc.2 {
        return TopbarControlHit::ControlCenterPill;
    }
    if x_dip >= vol.0 && x_dip <= vol.2 {
        return TopbarControlHit::MetaPill;
    }
    for (i, &(l, _, r, _)) in pinned_slots.iter().enumerate() {
        if x_dip >= l && x_dip <= r {
            return TopbarControlHit::PinnedControl(i);
        }
    }
    if let Some((ol, _, or, _)) = ov
        && x_dip >= ol
        && x_dip <= or
    {
        return TopbarControlHit::OverflowButton;
    }
    for (i, &(l, _, r, _)) in tray_slots.iter().enumerate() {
        if x_dip >= l && x_dip <= r {
            return TopbarControlHit::TrayIcon(i);
        }
    }
    TopbarControlHit::None
}

/// Stage K (r25): Structured Topbar right layout in strict left-to-right order:
/// `[MonitorPill]` | `[^ +N Overflow]` `[Exposed Tray Icons]` | `[Pen]` `[TouchKB]` `[IME]` | `[Pinned Controls]` `[Volume]` `[ControlCenter]` | `[Clock]`
#[derive(Debug, Clone)]
pub struct TopbarRightLayoutV3 {
    pub privacy: Option<(f32, f32, f32, f32)>,
    pub monitor: Option<(f32, f32, f32, f32)>,
    pub overflow: Option<(f32, f32, f32, f32)>,
    pub tray_slots: Vec<(f32, f32, f32, f32)>,
    pub pen: Option<(f32, f32, f32, f32)>,
    pub touch_kb: Option<(f32, f32, f32, f32)>,
    pub ime_mode: Option<(f32, f32, f32, f32)>,
    pub ime: Option<(f32, f32, f32, f32)>,
    pub pinned_slots: Vec<(f32, f32, f32, f32)>,
    pub volume: (f32, f32, f32, f32),
    pub control_center: (f32, f32, f32, f32),
    pub notification: Option<(f32, f32, f32, f32)>,
    pub clock: (f32, f32, f32, f32),
}

pub fn compute_topbar_right_layout_v3(
    bar_w_dip: f32,
    bar_h_dip: f32,
    exposed_tray_count: usize,
    folded_tray_count: usize,
    pinned_count: usize,
    show_input_tools: bool,
    monitor_w_dip: f32,
    privacy_w_dip: f32,
    show_notification_center: bool,
) -> TopbarRightLayoutV3 {
    let top = ((bar_h_dip - TOPBAR_TRAY_SLOT_H_DIP) * 0.5).max(2.0);
    let bottom = (top + TOPBAR_TRAY_SLOT_H_DIP).min(bar_h_dip - 2.0);

    // Far right: Clock -> [Notification Center (next to Control Center)] -> Control Center -> Standalone Volume
    let clock = ((bar_w_dip - 76.0).max(160.0), 4.0, (bar_w_dip - 6.0).max(180.0), (bar_h_dip - 4.0).max(10.0));
    let (notification, cc_right) = if show_notification_center {
        let nr = (clock.0 - 6.0).max(140.0);
        let nl = (nr - 28.0).max(120.0);
        (Some((nl, top, nr, bottom)), (nl - 4.0).max(120.0))
    } else {
        (None, (clock.0 - 6.0).max(140.0))
    };
    let control_center = ((cc_right - 28.0).max(110.0), top, cc_right, bottom);
    let volume = ((control_center.0 - 66.0).max(96.0), 4.0, (control_center.0 - 6.0).max(116.0), (bar_h_dip - 4.0).max(10.0));

    // Pinned controls right before Volume
    let p_count = pinned_count.min(6);
    let p_w = 26.0f32;
    let p_gap = 4.0f32;
    let mut pinned_slots = Vec::with_capacity(p_count);
    let mut cursor_x = volume.0 - 8.0;
    if p_count > 0 {
        let total_w = (p_count as f32) * p_w + (p_count.saturating_sub(1) as f32) * p_gap;
        let start_x = (cursor_x - total_w).max(180.0);
        for i in 0..p_count {
            let l = start_x + (i as f32) * (p_w + p_gap);
            pinned_slots.push((l, top, l + p_w, bottom));
        }
        cursor_x = start_x - 10.0;
    }

    // Native Win11 Input & Pen tools: [Pen] [TouchKB] [中/英] [输入法] right before Control Center zone
    let mut pen = None;
    let mut touch_kb = None;
    let mut ime_mode = None;
    let mut ime = None;
    if show_input_tools && bar_w_dip >= 560.0 {
        let iw = 24.0f32;
        let igap = 3.0f32;
        let ime_l = cursor_x - iw;
        let mode_l = ime_l - igap - iw;
        let kb_l = mode_l - igap - iw;
        let pen_l = kb_l - igap - iw;
        if pen_l >= 160.0 {
            ime = Some((ime_l, top, ime_l + iw, bottom));
            ime_mode = Some((mode_l, top, mode_l + iw, bottom));
            touch_kb = Some((kb_l, top, kb_l + iw, bottom));
            pen = Some((pen_l, top, pen_l + iw, bottom));
            cursor_x = pen_l - 10.0;
        }
    }

    // Dual-tier Tray: [^ +N] [Exposed Tray Icons]
    let n = exposed_tray_count.min(TOPBAR_TRAY_MAX_VISIBLE);
    let mut tray_slots = Vec::with_capacity(n);
    if n > 0 && bar_w_dip >= 420.0 {
        let total_w = (n as f32) * TOPBAR_TRAY_SLOT_W_DIP + (n.saturating_sub(1) as f32) * TOPBAR_TRAY_GAP_DIP;
        let start_x = (cursor_x - total_w).max(160.0);
        for i in 0..n {
            let l = start_x + (i as f32) * (TOPBAR_TRAY_SLOT_W_DIP + TOPBAR_TRAY_GAP_DIP);
            let r = l + TOPBAR_TRAY_SLOT_W_DIP;
            if r <= cursor_x + 1.0 {
                tray_slots.push((l, top, r, bottom));
            }
        }
        cursor_x = start_x - TOPBAR_TRAY_GAP_DIP;
    }
    let mut overflow = None;
    if folded_tray_count > 0 && bar_w_dip >= 360.0 {
        let bl = cursor_x - TOPBAR_OVERFLOW_BTN_W_DIP;
        if bl >= 130.0 {
            overflow = Some((bl, top, cursor_x, bottom));
            cursor_x = bl - 10.0;
        }
    }

    // System Monitor Capsule to the left of Tray
    let mut monitor = None;
    if monitor_w_dip > 20.0 && bar_w_dip >= 680.0 {
        let ml = cursor_x - monitor_w_dip;
        if ml >= 120.0 {
            monitor = Some((ml, 4.0, cursor_x, (bar_h_dip - 4.0).max(10.0)));
            cursor_x = ml - 8.0;
        }
    }

    // Live Privacy / Activity Capsule on the RIGHT side (immediately left of Monitor/Tray)
    let mut privacy = None;
    if privacy_w_dip > 20.0 && bar_w_dip >= 560.0 {
        let pl = cursor_x - privacy_w_dip;
        if pl >= 90.0 {
            privacy = Some((pl, 4.5, cursor_x, (bar_h_dip - 4.5).max(10.0)));
        }
    }

    TopbarRightLayoutV3 {
        privacy,
        monitor,
        overflow,
        tray_slots,
        pen,
        touch_kb,
        ime_mode,
        ime,
        pinned_slots,
        volume,
        control_center,
        notification,
        clock,
    }
}

pub fn hit_test_topbar_controls_v3(
    x_dip: f32,
    y_dip: f32,
    bar_w_dip: f32,
    bar_h_dip: f32,
    exposed_tray_count: usize,
    folded_tray_count: usize,
    pinned_count: usize,
    show_input_tools: bool,
    monitor_w_dip: f32,
    privacy_active: bool,
    show_notification_center: bool,
) -> TopbarControlHit {
    let y_ok = y_dip >= 2.0 && y_dip <= (bar_h_dip - 2.0).max(4.0);
    if !y_ok {
        return TopbarControlHit::None;
    }
    if x_dip >= 10.0 && x_dip <= 76.0 {
        return TopbarControlHit::StartPill;
    }
    let priv_w = if privacy_active { 30.0 } else { 0.0 };
    let lay = compute_topbar_right_layout_v3(
        bar_w_dip,
        bar_h_dip,
        exposed_tray_count,
        folded_tray_count,
        pinned_count,
        show_input_tools,
        monitor_w_dip,
        priv_w,
        show_notification_center,
    );
    if x_dip >= lay.clock.0 && x_dip <= lay.clock.2 {
        return TopbarControlHit::ClockPill;
    }
    if let Some((nl, _, nr, _)) = lay.notification && x_dip >= nl && x_dip <= nr {
        return TopbarControlHit::NotificationButton;
    }
    if x_dip >= lay.control_center.0 && x_dip <= lay.control_center.2 {
        return TopbarControlHit::ControlCenterPill;
    }
    if x_dip >= lay.volume.0 && x_dip <= lay.volume.2 {
        return TopbarControlHit::MetaPill;
    }
    for (i, &(l, _, r, _)) in lay.pinned_slots.iter().enumerate() {
        if x_dip >= l && x_dip <= r {
            return TopbarControlHit::PinnedControl(i);
        }
    }
    if let Some((l, _, r, _)) = lay.ime && x_dip >= l && x_dip <= r {
        return TopbarControlHit::ImeButton;
    }
    if let Some((l, _, r, _)) = lay.ime_mode && x_dip >= l && x_dip <= r {
        return TopbarControlHit::ImeModeButton;
    }
    if let Some((l, _, r, _)) = lay.touch_kb && x_dip >= l && x_dip <= r {
        return TopbarControlHit::TouchKeyboardButton;
    }
    if let Some((l, _, r, _)) = lay.pen && x_dip >= l && x_dip <= r {
        return TopbarControlHit::PenButton;
    }
    for (i, &(l, _, r, _)) in lay.tray_slots.iter().enumerate() {
        if x_dip >= l && x_dip <= r {
            return TopbarControlHit::TrayIcon(i);
        }
    }
    if let Some((l, _, r, _)) = lay.overflow && x_dip >= l && x_dip <= r {
        return TopbarControlHit::OverflowButton;
    }
    if let Some((l, _, r, _)) = lay.monitor && x_dip >= l && x_dip <= r {
        return TopbarControlHit::MonitorPill;
    }
    if let Some((l, _, r, _)) = lay.privacy && x_dip >= l && x_dip <= r {
        return TopbarControlHit::PrivacyCapsule;
    }
    TopbarControlHit::None
}

/// Interactive button hit target inside the Stage F Quick Calendar & System Status Popover.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClockPopupAction {
    None,
    ToggleMute,
    SoundSettings,
    SystemSettings,
    LockScreen,
    ToggleDnd,
    ClearAllNotifications,
    DismissNotification(usize),
}

/// Stage K r37a: Per-icon visual state rendered onto the 100% transparent DirectComposition
/// Desktop surface (leaves Wallpaper Engine / Lively / Windows wallpaper untouched underneath).
#[derive(Debug, Clone)]
pub struct DesktopFolderChildVisual {
    pub label: String,
    pub icon_key: Option<u64>,
    pub is_dir: bool,
}

#[derive(Debug, Clone)]
pub struct DesktopIconRenderItem {
    pub x_dip: f32,
    pub y_dip: f32,
    pub w_dip: f32,
    pub h_dip: f32,
    pub label: String,
    pub icon_key: Option<u64>,
    pub is_dir: bool,
    pub is_special: bool,
    pub is_folder: bool,
    pub span_cols: u16,
    pub span_rows: u16,
    pub is_resizing: bool,
    pub resize_handle_hover: f32,
    pub is_renaming: bool,
    pub rename_text: String,
    pub is_merge_target: bool,
    pub children: Vec<DesktopFolderChildVisual>,
    pub child_hover_values: Vec<f32>,
    pub folder_page: usize,
    pub page_slide_x: f32,
    pub selected: bool,
    pub hover: f32,
    pub scale: f32,
    pub is_dragging: bool,
}

#[derive(Debug, Clone)]
pub struct DesktopFolderOverlayVisual {
    pub title: String,
    pub x_dip: f32,
    pub y_dip: f32,
    pub w_dip: f32,
    pub h_dip: f32,
    pub origin_rect: (f32, f32, f32, f32),
    pub open_t: f32,
    pub hovered_slot: Option<usize>,
    pub items: Vec<DesktopFolderChildVisual>,
}

/// Hit-tests the expanded smartphone-style Desktop Folder Overlay.
/// Returns `Some(item_idx)` if an inner item is hit, `None` if outside or on header/padding.
pub fn hit_test_desktop_folder_overlay(
    x_dip: f32,
    y_dip: f32,
    ov: &DesktopFolderOverlayVisual,
) -> Option<usize> {
    if x_dip < ov.x_dip || x_dip > ov.x_dip + ov.w_dip || y_dip < ov.y_dip || y_dip > ov.y_dip + ov.h_dip {
        return None;
    }
    let pad = 16.0f32;
    let grid_top = ov.y_dip + 46.0;
    let inner_w = (ov.w_dip - pad * 2.0).max(60.0);
    let cols = 4usize;
    let cell_w = inner_w / cols as f32;
    let cell_h = 82.0f32;
    if y_dip < grid_top || x_dip < ov.x_dip + pad || x_dip > ov.x_dip + ov.w_dip - pad {
        return None;
    }
    let c = (((x_dip - (ov.x_dip + pad)) / cell_w).floor() as usize).min(cols - 1);
    let r = ((y_dip - grid_top) / cell_h).floor() as usize;
    let idx = r * cols + c;
    if idx < ov.items.len() { Some(idx) } else { None }
}

#[derive(Debug, Clone)]
pub struct NotificationVisual {
    pub title: String,
    pub body: String,
}


// ─── Stage K r38: Obsidian Glass File Manager UI (connected to key-shell-file-engine v0.2.0) ───
pub const FM_WIN_WIDTH_DIP: f32 = 880.0;
pub const FM_WIN_HEIGHT_DIP: f32 = 560.0;
pub const FM_HEADER_H_DIP: f32 = 46.0;
pub const FM_TOOLBAR_H_DIP: f32 = 42.0;
pub const FM_SIDEBAR_W_DIP: f32 = 176.0;
pub const FM_ROW_H_DIP: f32 = 34.0;
pub const FM_STATUS_H_DIP: f32 = 28.0;

#[derive(Debug, Clone)]
pub struct FmPlaceVisual {
    pub label: String,
    pub active: bool,
}

#[derive(Debug, Clone)]
pub struct FmRowVisual {
    pub name: String,
    pub meta: String,
    pub is_dir: bool,
    pub selected: bool,
}

#[derive(Debug, Clone, Default)]
pub struct FileManagerVisualState {
    pub current_path: String,
    pub search_query: String,
    pub search_focused: bool,
    pub places: Vec<FmPlaceVisual>,
    pub rows: Vec<FmRowVisual>,
    pub scroll_offset: usize,
    pub sort_label: String,
    pub status_text: String,
    pub mft_status_text: String,
    pub has_next_page: bool,
    pub loading: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileManagerAction {
    None,
    DragTitleBar,
    Close,
    GoUp,
    Refresh,
    CycleSort,
    FocusSearch,
    ClearSearch,
    SelectPlace(usize),
    SelectRow(usize),
    LoadMore,
}

pub fn hit_test_file_manager(
    x_dip: f32,
    y_dip: f32,
    w_dip: f32,
    h_dip: f32,
    place_count: usize,
    visible_row_count: usize,
    has_next_page: bool,
    has_search: bool,
) -> FileManagerAction {
    // Header titlebar (0..46)
    if y_dip >= 0.0 && y_dip < FM_HEADER_H_DIP {
        if x_dip >= w_dip - 42.0 && x_dip <= w_dip - 8.0 && y_dip >= 8.0 && y_dip <= 38.0 {
            return FileManagerAction::Close;
        }
        return FileManagerAction::DragTitleBar;
    }
    // Toolbar (46..88): [↑] [↻] [Path ...] [Search Box] [Sort]
    let tb_top = FM_HEADER_H_DIP;
    let tb_bot = FM_HEADER_H_DIP + FM_TOOLBAR_H_DIP;
    if y_dip >= tb_top && y_dip < tb_bot {
        if x_dip >= 12.0 && x_dip <= 46.0 {
            return FileManagerAction::GoUp;
        }
        if x_dip >= 52.0 && x_dip <= 86.0 {
            return FileManagerAction::Refresh;
        }
        let sort_l = w_dip - 96.0;
        if x_dip >= sort_l && x_dip <= w_dip - 12.0 {
            return FileManagerAction::CycleSort;
        }
        let search_r = sort_l - 8.0;
        let search_l = (search_r - 220.0).max(FM_SIDEBAR_W_DIP + 120.0);
        if x_dip >= search_l && x_dip <= search_r {
            if has_search && x_dip >= search_r - 26.0 {
                return FileManagerAction::ClearSearch;
            }
            return FileManagerAction::FocusSearch;
        }
        return FileManagerAction::None;
    }
    // Status bar (bottom 28 DIP)
    if y_dip >= h_dip - FM_STATUS_H_DIP {
        if has_next_page && x_dip >= w_dip - 104.0 && x_dip <= w_dip - 12.0 {
            return FileManagerAction::LoadMore;
        }
        return FileManagerAction::None;
    }
    // Left sidebar places
    let body_top = tb_bot + 6.0;
    if x_dip >= 8.0 && x_dip < FM_SIDEBAR_W_DIP - 6.0 && y_dip >= body_top {
        let idx = ((y_dip - body_top) / 34.0).floor() as usize;
        if idx < place_count {
            return FileManagerAction::SelectPlace(idx);
        }
        return FileManagerAction::None;
    }
    // Main entry rows
    let list_top = body_top + 26.0;
    if x_dip >= FM_SIDEBAR_W_DIP + 6.0 && x_dip <= w_dip - 12.0 && y_dip >= list_top {
        let idx = ((y_dip - list_top) / FM_ROW_H_DIP).floor() as usize;
        if idx < visible_row_count {
            return FileManagerAction::SelectRow(idx);
        }
    }
    FileManagerAction::None
}

pub const CLOCK_POPUP_WIDTH_DIP: f32 = 332.0;
pub const CLOCK_NOTIF_SECTION_H_DIP: f32 = 232.0;
pub const CLOCK_POPUP_HEIGHT_DIP: f32 = 238.0 + CLOCK_NOTIF_SECTION_H_DIP;
pub const CLOCK_POPUP_PAD_DIP: f32 = 14.0;
/// Stage K r148: Windows 11 Notification Center dimensions (DIPs).
pub const NOTIF_CENTER_WIDTH_DIP: f32 = 376.0;
pub const NOTIF_CENTER_HEIGHT_DIP: f32 = 440.0;
/// Stage K r148: Top-right slide-in notification toast banner dimensions (DIPs).
pub const TOAST_BANNER_WIDTH_DIP: f32 = 360.0;
pub const TOAST_BANNER_HEIGHT_DIP: f32 = 98.0;

/// Hit-tests Topbar right controls: tray overflow, tray icons, meta/volume pill, and clock pill.
pub fn hit_test_topbar_controls(
    x_dip: f32,
    y_dip: f32,
    bar_w_dip: f32,
    bar_h_dip: f32,
    tray_total_count: usize,
) -> TopbarControlHit {
    match hit_test_topbar_tray_ex(x_dip, y_dip, bar_w_dip, bar_h_dip, tray_total_count) {
        TopbarTrayHit::OverflowButton => return TopbarControlHit::OverflowButton,
        TopbarTrayHit::TrayIcon(idx) => return TopbarControlHit::TrayIcon(idx),
        TopbarTrayHit::None => {}
    }
    let y_ok = y_dip >= 3.0 && y_dip <= (bar_h_dip - 3.0).max(4.0);
    if !y_ok {
        return TopbarControlHit::None;
    }
    if x_dip >= 10.0 && x_dip <= 76.0 {
        return TopbarControlHit::StartPill;
    }
    let clock_left = (bar_w_dip - 66.0).max(160.0);
    let clock_right = (bar_w_dip - 10.0).max(180.0);
    if x_dip >= clock_left && x_dip <= clock_right {
        return TopbarControlHit::ClockPill;
    }
    let meta_left = (bar_w_dip - 146.0).max(120.0);
    let meta_right = (bar_w_dip - 72.0).max(150.0);
    if x_dip >= meta_left && x_dip <= meta_right {
        return TopbarControlHit::MetaPill;
    }
    TopbarControlHit::None
}

/// Anchors the Clock & Quick Calendar Popover right-aligned beneath the Topbar clock pill.
pub fn compute_clock_popup_rect(
    bar_right_x: i32,
    bar_bottom_y: i32,
    popup_w: i32,
    popup_h: i32,
    work_left: i32,
    work_top: i32,
    work_right: i32,
    work_bottom: i32,
) -> (i32, i32) {
    const MARGIN: i32 = 8;
    let min_x = work_left + MARGIN;
    let max_x = (work_right - popup_w - MARGIN).max(min_x);
    let min_y = work_top.max(bar_bottom_y + 4);
    let max_y = (work_bottom - popup_h - MARGIN).max(min_y);
    let desired_x = bar_right_x - popup_w;
    let desired_y = bar_bottom_y + 6;
    (desired_x.clamp(min_x, max_x), desired_y.clamp(min_y, max_y))
}

/// Hit-tests the 2x2 quick action button grid at the bottom of the Clock Popover.
/// Pure Calendar Clock Popup has no hidden settings jump buttons at the bottom.
pub fn hit_test_clock_popup(
    x_dip: f32,
    y_dip: f32,
    width_dip: f32,
    height_dip: f32,
) -> ClockPopupAction {
    hit_test_clock_popup_scrolled(x_dip, y_dip, width_dip, height_dip, 0.0, 32)
}

pub fn hit_test_clock_popup_scrolled(
    x_dip: f32,
    y_dip: f32,
    width_dip: f32,
    height_dip: f32,
    scroll_y_dip: f32,
    notif_count: usize,
) -> ClockPopupAction {
    let pad = CLOCK_POPUP_PAD_DIP;
    // Win11 Notification Center header (y = 12..44): [通知 (N)] ... [全部清除] [勿扰 Toggle]
    if y_dip >= 12.0 && y_dip <= 44.0 {
        if x_dip >= width_dip - pad - 76.0 && x_dip <= width_dip - pad {
            return ClockPopupAction::ToggleDnd;
        }
        if x_dip >= width_dip - pad - 154.0 && x_dip <= width_dip - pad - 84.0 {
            return ClockPopupAction::ClearAllNotifications;
        }
    }
    let list_top = 58.0f32;
    let footer_top = (height_dip - 42.0).max(list_top + 90.0);
    if y_dip < list_top || y_dip > footer_top {
        return ClockPopupAction::None;
    }
    let pitch = 84.0f32;
    for i in 0..notif_count {
        let ct = list_top + (i as f32) * pitch - scroll_y_dip;
        if ct + 76.0 < list_top {
            continue;
        }
        if ct > footer_top {
            break;
        }
        if y_dip >= ct + 6.0
            && y_dip <= ct + 28.0
            && x_dip >= width_dip - pad - 30.0
            && x_dip <= width_dip - pad - 6.0
        {
            return ClockPopupAction::DismissNotification(i);
        }
    }
    ClockPopupAction::None
}


pub const DOCK_PREVIEW_CARD_W_DIP: f32 = 204.0;
pub const DOCK_PREVIEW_CARD_H_DIP: f32 = 148.0;
pub const DOCK_PREVIEW_PAD_DIP: f32 = 10.0;
pub const DOCK_PREVIEW_GAP_DIP: f32 = 10.0;
pub const DOCK_PREVIEW_TITLE_H_DIP: f32 = 26.0;
pub const DOCK_PREVIEW_MAX_CARDS: usize = 12;

/// Dynamic preview card width: 204 DIP for <=6 windows, compacting smoothly down to 154 DIP
/// for 7..=12 windows so large Task Manager / Explorer groups display cleanly on one row.
pub fn dock_preview_card_w_dip(count: usize) -> f32 {
    let n = count.clamp(1, DOCK_PREVIEW_MAX_CARDS);
    if n <= 6 {
        DOCK_PREVIEW_CARD_W_DIP
    } else {
        (1320.0 / n as f32).clamp(154.0, DOCK_PREVIEW_CARD_W_DIP)
    }
}

/// Computes `(width_dip, height_dip)` for the Windows 11-style Dock hover thumbnail preview strip.
pub fn compute_dock_preview_size_dip(count: usize) -> (f32, f32) {
    let n = count.clamp(1, DOCK_PREVIEW_MAX_CARDS) as f32;
    let cw = dock_preview_card_w_dip(count);
    let w = DOCK_PREVIEW_PAD_DIP * 2.0
        + n * cw
        + (n - 1.0).max(0.0) * DOCK_PREVIEW_GAP_DIP;
    let h = DOCK_PREVIEW_PAD_DIP * 2.0 + DOCK_PREVIEW_CARD_H_DIP;
    (w, h)
}

/// Positions the Dock hover preview strip centered above the hovered Dock icon, clamped to work area.
pub fn compute_dock_preview_rect(
    anchor_cx: i32,
    dock_top_y: i32,
    preview_w: i32,
    preview_h: i32,
    work_left: i32,
    work_top: i32,
    work_right: i32,
    work_bottom: i32,
) -> (i32, i32) {
    const MARGIN: i32 = 10;
    let min_x = work_left + MARGIN;
    let max_x = (work_right - preview_w - MARGIN).max(min_x);
    let min_y = work_top + MARGIN;
    let max_y = (work_bottom - preview_h - MARGIN).max(min_y);
    let desired_x = anchor_cx - preview_w / 2;
    let desired_y = dock_top_y - preview_h - 10;
    (desired_x.clamp(min_x, max_x), desired_y.clamp(min_y, max_y))
}

/// Returns DIP `(left, top, right, bottom)` slots for `DwmRegisterThumbnail` inside each preview card.
pub fn compute_dock_preview_thumb_slots_dip(count: usize) -> Vec<(f32, f32, f32, f32)> {
    let n = count.clamp(1, DOCK_PREVIEW_MAX_CARDS);
    let cw = dock_preview_card_w_dip(count);
    let mut slots = Vec::with_capacity(n);
    for i in 0..n {
        let card_l = DOCK_PREVIEW_PAD_DIP + (i as f32) * (cw + DOCK_PREVIEW_GAP_DIP);
        let card_t = DOCK_PREVIEW_PAD_DIP;
        slots.push((
            card_l + 6.0,
            card_t + DOCK_PREVIEW_TITLE_H_DIP + 4.0,
            card_l + cw - 6.0,
            card_t + DOCK_PREVIEW_CARD_H_DIP - 6.0,
        ));
    }
    slots
}

/// Hit-test target inside the Windows 11-style Dock hover preview strip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DockPreviewHit {
    None,
    Card(usize),
    CloseButton(usize),
}

/// Hit-tests a DIP coordinate inside the Dock hover preview strip, distinguishing the top-right `×` close button.
pub fn hit_test_dock_preview_ex(x_dip: f32, y_dip: f32, count: usize) -> DockPreviewHit {
    let n = count.clamp(1, DOCK_PREVIEW_MAX_CARDS);
    if y_dip < DOCK_PREVIEW_PAD_DIP || y_dip > DOCK_PREVIEW_PAD_DIP + DOCK_PREVIEW_CARD_H_DIP {
        return DockPreviewHit::None;
    }
    let cw = dock_preview_card_w_dip(count);
    let stride = cw + DOCK_PREVIEW_GAP_DIP;
    let rel_x = x_dip - DOCK_PREVIEW_PAD_DIP;
    if rel_x < 0.0 {
        return DockPreviewHit::None;
    }
    let idx = (rel_x / stride).floor() as usize;
    let within_x = rel_x - (idx as f32) * stride;
    if idx < n && within_x <= cw {
        let within_y = y_dip - DOCK_PREVIEW_PAD_DIP;
        if within_x >= cw - 24.0
            && within_x <= cw - 4.0
            && within_y >= 4.0
            && within_y <= 24.0
        {
            return DockPreviewHit::CloseButton(idx);
        }
        return DockPreviewHit::Card(idx);
    }
    DockPreviewHit::None
}

/// Hit-tests a DIP coordinate inside the Dock hover preview strip (card index).
pub fn hit_test_dock_preview(x_dip: f32, y_dip: f32, count: usize) -> Option<usize> {
    match hit_test_dock_preview_ex(x_dip, y_dip, count) {
        DockPreviewHit::Card(i) | DockPreviewHit::CloseButton(i) => Some(i),
        DockPreviewHit::None => None,
    }
}

/// Visual descriptor for a single system tray icon rendered on the Topbar.
#[derive(Debug, Clone)]
pub struct TrayIconVisual {
    pub id: u64,
    pub label: String,
    pub icon_key: Option<u64>,
    pub hovered: bool,
}

/// Hit-test target for the Topbar tray cluster (including the `+N` overflow toggle pill).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TopbarTrayHit {
    None,
    OverflowButton,
    TrayIcon(usize),
}

pub const TOPBAR_TRAY_SLOT_W_DIP: f32 = 24.0;
pub const TOPBAR_TRAY_SLOT_H_DIP: f32 = 24.0;
pub const TOPBAR_TRAY_GAP_DIP: f32 = 4.0;
pub const TOPBAR_TRAY_MAX_VISIBLE: usize = 8;
pub const TOPBAR_OVERFLOW_BTN_W_DIP: f32 = 26.0;

pub const TRAY_OVERFLOW_COLS: usize = 5;
pub const TRAY_OVERFLOW_CELL_DIP: f32 = 40.0;
pub const TRAY_OVERFLOW_GAP_DIP: f32 = 6.0;
pub const TRAY_OVERFLOW_PAD_DIP: f32 = 10.0;
pub const TRAY_OVERFLOW_MAX_ITEMS: usize = 40;
pub const TRAY_OVERFLOW_WIDTH_DIP: f32 =
    TRAY_OVERFLOW_PAD_DIP * 2.0 + (TRAY_OVERFLOW_COLS as f32) * TRAY_OVERFLOW_CELL_DIP + ((TRAY_OVERFLOW_COLS - 1) as f32) * TRAY_OVERFLOW_GAP_DIP;

/// Computes Topbar tray layout: `(optional_overflow_button_rect, visible_icon_slots)`.
/// When `total_count > TOPBAR_TRAY_MAX_VISIBLE`, places a compact `+N` overflow pill immediately
/// to the left of the visible tray icons.
pub fn compute_topbar_tray_layout(
    bar_w_dip: f32,
    bar_h_dip: f32,
    total_count: usize,
) -> (Option<(f32, f32, f32, f32)>, Vec<(f32, f32, f32, f32)>) {
    let n = total_count.min(TOPBAR_TRAY_MAX_VISIBLE);
    if n == 0 || bar_w_dip < 360.0 {
        return (None, Vec::new());
    }
    let right_anchor = (bar_w_dip - 156.0).max(180.0);
    let total_w = (n as f32) * TOPBAR_TRAY_SLOT_W_DIP
        + (n.saturating_sub(1) as f32) * TOPBAR_TRAY_GAP_DIP;
    let start_x = (right_anchor - total_w).max(160.0);
    let top = ((bar_h_dip - TOPBAR_TRAY_SLOT_H_DIP) * 0.5).max(2.0);
    let bottom = top + TOPBAR_TRAY_SLOT_H_DIP;
    let mut slots = Vec::with_capacity(n);
    for i in 0..n {
        let left = start_x + (i as f32) * (TOPBAR_TRAY_SLOT_W_DIP + TOPBAR_TRAY_GAP_DIP);
        let right = left + TOPBAR_TRAY_SLOT_W_DIP;
        if right <= right_anchor + 1.0 {
            slots.push((left, top, right, bottom));
        }
    }
    let overflow_btn = if total_count > TOPBAR_TRAY_MAX_VISIBLE {
        let btn_right = start_x - TOPBAR_TRAY_GAP_DIP;
        let btn_left = btn_right - TOPBAR_OVERFLOW_BTN_W_DIP;
        if btn_left >= 140.0 {
            Some((btn_left, top, btn_right, bottom))
        } else {
            None
        }
    } else {
        None
    };
    (overflow_btn, slots)
}

/// Computes DIP `(left, top, right, bottom)` slots for Topbar tray icons.
pub fn compute_topbar_tray_slots(
    bar_w_dip: f32,
    bar_h_dip: f32,
    count: usize,
) -> Vec<(f32, f32, f32, f32)> {
    compute_topbar_tray_layout(bar_w_dip, bar_h_dip, count).1
}

/// Hit-tests a DIP coordinate against the Topbar tray cluster (overflow button + visible icons).
pub fn hit_test_topbar_tray_ex(
    x_dip: f32,
    y_dip: f32,
    bar_w_dip: f32,
    bar_h_dip: f32,
    total_count: usize,
) -> TopbarTrayHit {
    let (overflow_btn, slots) = compute_topbar_tray_layout(bar_w_dip, bar_h_dip, total_count);
    if let Some((l, t, r, b)) = overflow_btn
        && x_dip >= l
        && x_dip <= r
        && y_dip >= t
        && y_dip <= b
    {
        return TopbarTrayHit::OverflowButton;
    }
    for (idx, &(l, t, r, b)) in slots.iter().enumerate() {
        if x_dip >= l && x_dip <= r && y_dip >= t && y_dip <= b {
            return TopbarTrayHit::TrayIcon(idx);
        }
    }
    TopbarTrayHit::None
}

/// Hit-tests a DIP coordinate against Topbar tray icon slots.
pub fn hit_test_topbar_tray(
    x_dip: f32,
    y_dip: f32,
    bar_w_dip: f32,
    bar_h_dip: f32,
    count: usize,
) -> Option<usize> {
    match hit_test_topbar_tray_ex(x_dip, y_dip, bar_w_dip, bar_h_dip, count) {
        TopbarTrayHit::TrayIcon(idx) => Some(idx),
        _ => None,
    }
}

pub const TRAY_OVERFLOW_FOOTER_H_DIP: f32 = 24.0;

pub fn compute_tray_overflow_height_dip(item_count: usize) -> f32 {
    let n = item_count.clamp(1, TRAY_OVERFLOW_MAX_ITEMS);
    let rows = ((n + TRAY_OVERFLOW_COLS - 1) / TRAY_OVERFLOW_COLS).max(1) as f32;
    TRAY_OVERFLOW_PAD_DIP * 2.0
        + rows * TRAY_OVERFLOW_CELL_DIP
        + (rows - 1.0).max(0.0) * TRAY_OVERFLOW_GAP_DIP
        + TRAY_OVERFLOW_FOOTER_H_DIP
}

/// Anchors the Tray Overflow Drawer directly below the Topbar overflow button, clamped inside work area.
pub fn compute_tray_overflow_rect(
    anchor_center_x: i32,
    anchor_bottom_y: i32,
    drawer_w: i32,
    drawer_h: i32,
    work_left: i32,
    work_top: i32,
    work_right: i32,
    work_bottom: i32,
) -> (i32, i32) {
    const MARGIN: i32 = 8;
    let min_x = work_left + MARGIN;
    let max_x = (work_right - drawer_w - MARGIN).max(min_x);
    let min_y = work_top.max(anchor_bottom_y + 4);
    let max_y = (work_bottom - drawer_h - MARGIN).max(min_y);
    let desired_x = anchor_center_x - drawer_w / 2;
    let desired_y = anchor_bottom_y + 6;
    (desired_x.clamp(min_x, max_x), desired_y.clamp(min_y, max_y))
}

pub fn hit_test_tray_overflow(
    x_dip: f32,
    y_dip: f32,
    width_dip: f32,
    item_count: usize,
) -> Option<usize> {
    let visible = item_count.min(TRAY_OVERFLOW_MAX_ITEMS);
    if visible == 0
        || x_dip < TRAY_OVERFLOW_PAD_DIP
        || x_dip > width_dip - TRAY_OVERFLOW_PAD_DIP
        || y_dip < TRAY_OVERFLOW_PAD_DIP
    {
        return None;
    }
    let stride = TRAY_OVERFLOW_CELL_DIP + TRAY_OVERFLOW_GAP_DIP;
    let rel_x = x_dip - TRAY_OVERFLOW_PAD_DIP;
    let rel_y = y_dip - TRAY_OVERFLOW_PAD_DIP;
    let col = (rel_x / stride).floor() as usize;
    let row = (rel_y / stride).floor() as usize;
    if col >= TRAY_OVERFLOW_COLS {
        return None;
    }
    if (rel_x - (col as f32) * stride) > TRAY_OVERFLOW_CELL_DIP
        || (rel_y - (row as f32) * stride) > TRAY_OVERFLOW_CELL_DIP
    {
        return None;
    }
    let idx = row * TRAY_OVERFLOW_COLS + col;
    if idx < visible { Some(idx) } else { None }
}

/// Pure layout descriptor for a single Dock item pill (used by both renderer and hit-testing).
#[derive(Debug, Clone)]
pub struct LauncherRowVisual {
    pub name: String,
    pub selected: bool,
}

/// Visual descriptor for a single row in the Stage A dual-mode Start Menu.
#[derive(Debug, Clone)]
pub struct StartMenuRowVisual {
    pub badge: String,
    pub title: String,
    pub subtitle: String,
    pub selected: bool,
    pub action_labels: Vec<String>,
}

/// Hit-test target inside the cursor-anchored Start Menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuHitTarget {
    None,
    Tab(usize),
    RowPrimary(usize),
    RowAction { row: usize, action_idx: usize },
}



/// Visual descriptor for a single window node on the Stage B rotatable Radial Taskbar.
#[derive(Debug, Clone)]
pub struct RadialItemVisual {
    pub label: String,
    pub full_title: String,
    pub monitor_tag: String,
    pub is_active: bool,
    pub is_minimized: bool,
    pub icon_key: Option<u64>,
}


/// Visual descriptor for a row in the Stage C dual-view `Alt+Tab` switcher.
#[derive(Debug, Clone)]
/// Centralized Stage I design system tokens (3 radii, 2 borders, 3 text luminance tiers, 3 motion durations).
pub struct DesignTokens;
impl DesignTokens {
    pub const RADIUS_SM: f32 = 6.0;
    pub const RADIUS_MD: f32 = 10.0;
    pub const RADIUS_LG: f32 = 16.0;
    pub const BORDER_HAIRLINE: f32 = 1.0;
    pub const TEXT_PRIMARY_ALPHA: f32 = 0.92;
    pub const TEXT_SECONDARY_ALPHA: f32 = 0.60;
    pub const TEXT_DISABLED_ALPHA: f32 = 0.38;
    pub const MOTION_FAST_MS: u32 = 120;
    pub const MOTION_MED_MS: u32 = 200;
    pub const MOTION_SLOW_MS: u32 = 280;
}

pub struct AltTabItemVisual {
    pub title: String,
    pub app_group: String,
    pub monitor_tag: String,
    pub icon_key: Option<u64>,
    pub tex_key: Option<u64>,
    pub stack_count: usize,
    pub selected: bool,
}

#[derive(Debug, Clone)]
pub struct AltTabGroupVisual {
    pub app_name: String,
    pub count: usize,
    pub icon_key: Option<u64>,
    pub hovered: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AltTabHitTarget {
    None,
    GroupChip(usize),
    WindowRow(usize),
}

pub const ALTTAB_WIDTH_DIP: f32 = 760.0;
pub const ALTTAB_HEIGHT_DIP: f32 = 420.0;
pub const ALTTAB_PAD_DIP: f32 = 16.0;
pub const ALTTAB_GROUPS_TOP_DIP: f32 = 14.0;
pub const ALTTAB_GROUPS_BOTTOM_DIP: f32 = 46.0;
pub const ALTTAB_LIST_TOP_DIP: f32 = 58.0;
pub const ALTTAB_LIST_WIDTH_DIP: f32 = 316.0;
pub const ALTTAB_ROW_H_DIP: f32 = 40.0;
pub const ALTTAB_ROW_GAP_DIP: f32 = 5.0;
pub const ALTTAB_MAX_ROWS: usize = 7;

/// Returns `(left, top, right, bottom)` in DIPs for the live `DwmRegisterThumbnail` preview slot.
pub const fn alttab_thumb_rect_dip() -> (f32, f32, f32, f32) {
    (
        ALTTAB_PAD_DIP + ALTTAB_LIST_WIDTH_DIP + 16.0,
        ALTTAB_LIST_TOP_DIP + 6.0,
        ALTTAB_WIDTH_DIP - ALTTAB_PAD_DIP - 8.0,
        ALTTAB_HEIGHT_DIP - 46.0,
    )
}

pub fn hit_test_alttab(
    x_dip: f32,
    y_dip: f32,
    group_count: usize,
    row_count: usize,
) -> AltTabHitTarget {
    if y_dip >= ALTTAB_GROUPS_TOP_DIP && y_dip <= ALTTAB_GROUPS_BOTTOM_DIP && group_count > 0 {
        let chip_w = 112.0;
        let chip_gap = 8.0;
        let rel_x = x_dip - ALTTAB_PAD_DIP;
        if rel_x >= 0.0 {
            let stride = chip_w + chip_gap;
            let idx = (rel_x / stride).floor() as usize;
            if idx < group_count && (rel_x - (idx as f32) * stride) <= chip_w {
                return AltTabHitTarget::GroupChip(idx);
            }
        }
    }
    if x_dip >= ALTTAB_PAD_DIP
        && x_dip <= ALTTAB_PAD_DIP + ALTTAB_LIST_WIDTH_DIP
        && y_dip >= ALTTAB_LIST_TOP_DIP
        && row_count > 0
    {
        let stride = ALTTAB_ROW_H_DIP + ALTTAB_ROW_GAP_DIP;
        let rel_y = y_dip - ALTTAB_LIST_TOP_DIP;
        let idx = (rel_y / stride).floor() as usize;
        if idx < row_count && idx < ALTTAB_MAX_ROWS && (rel_y - (idx as f32) * stride) <= ALTTAB_ROW_H_DIP {
            return AltTabHitTarget::WindowRow(idx);
        }
    }
    AltTabHitTarget::None
}

/// Exact card + live DWM thumbnail rect in DIPs for full-monitor cascading Window Shelf Alt+Tab.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AltTabCardSlot {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub thumb_rect: (f32, f32, f32, f32),
    /// Kept for layout telemetry (`0.0` = flat rectangular window, flush with DWM thumbnail).
    pub perspective_tilt: f32,
    /// Depth index along the shelf (`0` = backmost/leftmost, larger = nearer/front-right).
    pub depth_rank: usize,
}

/// Builds a row-major Direct2D `Matrix4x4` rotating a 2D plane around the vertical Y axis
/// centered at `(cx, cy)` by `angle_rad` with true perspective foreshortening (`camera_dist`).
/// Positive `angle_rad`: right side recedes (+Z, smaller), left side approaches (-Z, taller).
/// Negative `angle_rad`: left side recedes (+Z, smaller), right side approaches (-Z, taller).
/// Fits a source rectangle `(src_w, src_h)` centered inside `(dest_l, dest_t, dest_r, dest_b)`
/// while strictly preserving its original aspect ratio (never stretching!).
pub fn fit_aspect_rect(
    dest_l: f32,
    dest_t: f32,
    dest_r: f32,
    dest_b: f32,
    src_w: f32,
    src_h: f32,
) -> (f32, f32, f32, f32) {
    let dw = (dest_r - dest_l).max(1.0);
    let dh = (dest_b - dest_t).max(1.0);
    if src_w <= 1.0 || src_h <= 1.0 {
        return (dest_l, dest_t, dest_r, dest_b);
    }
    let scale = (dw / src_w).min(dh / src_h);
    let fw = (src_w * scale).min(dw).max(1.0);
    let fh = (src_h * scale).min(dh).max(1.0);
    let fl = dest_l + (dw - fw) * 0.5;
    let ft = dest_t + (dh - fh) * 0.5;
    (fl, ft, fl + fw, ft + fh)
}

pub fn build_d2d_perspective_y_matrix(
    cx: f32,
    cy: f32,
    angle_rad: f32,
    camera_dist: f32,
) -> [f32; 16] {
    if angle_rad.abs() < 1e-4 {
        return [
            1.0, 0.0, 0.0, 0.0,
            0.0, 1.0, 0.0, 0.0,
            0.0, 0.0, 1.0, 0.0,
            0.0, 0.0, 0.0, 1.0,
        ];
    }
    let c = angle_rad.cos();
    let s = angle_rad.sin();
    let k = s / camera_dist.max(200.0);
    // Row-vector composition: T(-cx, -cy, 0) * RotY(angle) * Persp(d) * T(cx, cy, 0)
    // For v = [x, y, 0, 1]:
    //   dx = x - cx, dy = y - cy
    //   x' = dx * c + cx * (1 + dx * k) = x * (c + cx * k) + cx * (1 - c - cx * k)
    //   y' = dy + cy * (1 + dx * k)     = x * (cy * k) + y + (-cx * cy * k)
    //   w' = 1 + dx * k                 = x * k + (1 - cx * k)
    [
        c + cx * k,          cy * k,      s,   k,
        0.0,                 1.0,         0.0, 0.0,
        0.0,                 0.0,         c,   0.0,
        cx * (1.0 - c - cx * k), -cx * cy * k, -cx * s, 1.0 - cx * k,
    ]
}

/// Projects a 2D point `(x, y)` through a row-major Direct2D 4x4 perspective matrix.
pub fn project_point_4x4(m: &[f32; 16], x: f32, y: f32) -> (f32, f32) {
    let xp = x * m[0] + y * m[4] + m[12];
    let yp = x * m[1] + y * m[5] + m[13];
    let wp = (x * m[3] + y * m[7] + m[15]).max(0.05);
    (xp / wp, yp / wp)
}

/// Computes left-side cascading window shelf slots (back-left smaller -> front-right larger,
/// drawn in forward order so each front-right window cleanly overlaps the one behind it)
/// and the right-side Hero Stage rect on a full-monitor `w_dip x h_dip` overlay.
pub fn compute_alttab_fullscreen_slots(
    w_dip: f32,
    h_dip: f32,
    count: usize,
) -> (Vec<AltTabCardSlot>, AltTabCardSlot) {
    let w = w_dip.max(640.0);
    let h = h_dip.max(420.0);

    // Right-side Hero Stage (mirrored: flush 1:1 live DWM window preview, zero blue border)
    let stage_left = (w * 0.515).max(360.0);
    let stage_right = (w - 48.0).max(stage_left + 260.0);
    let stage_w = (stage_right - stage_left).min(1060.0);
    let stage_h = (stage_w * 0.625).min((h - 190.0).max(240.0));
    let sl = stage_left + ((stage_right - stage_left) - stage_w) * 0.5;
    let st = (h - stage_h) * 0.5;
    let hero = AltTabCardSlot {
        left: sl,
        top: st,
        right: sl + stage_w,
        bottom: st + stage_h,
        thumb_rect: (sl + 1.0, st + 1.0, sl + stage_w - 1.0, st + stage_h - 1.0),
        perspective_tilt: 0.0,
        depth_rank: 0,
    };

    if count == 0 {
        return (Vec::new(), hero);
    }

    // Left-side horizontal bookshelf of strongly inward-tilted (-56 deg / -0.98 rad) cards
    // (mirrored: RIGHT edge is near/taller viewer-side pivot spine, LEFT edge recedes inward!).
    // 1 horizontal shelf for <= 10 windows, 2 spacious non-overlapping horizontal shelves for 11..24.
    let zone_l = 48.0f32;
    let zone_r = (w * 0.485).max(zone_l + 300.0);
    let zone_w = zone_r - zone_l;
    let zone_t = 92.0f32;
    let zone_b = (h - 92.0).max(zone_t + 260.0);
    let zone_h = zone_b - zone_t;

    let rows: usize = if count <= 7 { 1 } else { 2 };
    let cols: usize = count.div_ceil(rows).max(1);
    let row_gap = 48.0f32;
    let card_h = if rows == 1 {
        (zone_h * 0.56).clamp(260.0, 480.0)
    } else {
        ((zone_h - row_gap) * 0.46).clamp(200.0, 340.0)
    };
    let card_w = (card_h * 1.48).clamp(280.0, 540.0).min(zone_w * 0.52);
    let total_rows_h = (rows as f32) * card_h + (rows.saturating_sub(1) as f32) * row_gap;
    let start_y = zone_t + ((zone_h - total_rows_h) * 0.5).max(0.0);

    let mut slots = Vec::with_capacity(count);
    for i in 0..count {
        let r = i / cols;
        let c = i % cols;
        let items_in_row = if r + 1 == rows { count - r * cols } else { cols };
        let avail_span = (zone_w - card_w).max(60.0);
        let step_x = if items_in_row <= 1 {
            0.0
        } else {
            (avail_span / (items_in_row - 1) as f32).min(card_w * 0.34)
        };
        let row_span = card_w + step_x * (items_in_row.saturating_sub(1) as f32);
        let start_x = zone_l + ((zone_w - row_span) * 0.5).max(0.0);
        let cx = start_x + (c as f32) * step_x;
        let cy = start_y + (r as f32) * (card_h + row_gap);

        let tl = cx + 1.0;
        let tt = cy + 1.0;
        let tr = (cx + card_w - 1.0).max(tl + 32.0);
        let tb = (cy + card_h - 1.0).max(tt + 32.0);

        slots.push(AltTabCardSlot {
            left: cx,
            top: cy,
            right: cx + card_w,
            bottom: cy + card_h,
            thumb_rect: (tl, tt, tr, tb),
            perspective_tilt: 1.0,
            depth_rank: c,
        });
    }

    (slots, hero)
}

/// Two-stage bookshelf pull-out flight curve (`t = 0.0` seated in shelf -> `t = 1.0` on right Hero Stage):
/// - Phase 1 (`0.0..0.34`): pulls outward/upward out of its shelf slot.
/// - Phase 2 (`0.34..1.0`): glides smoothly in a gentle arc to the right Hero Stage.
pub fn interpolate_alttab_flight(
    slot: &AltTabCardSlot,
    stage: &AltTabCardSlot,
    t: f32,
) -> AltTabCardSlot {
    let tc = t.clamp(0.0, 1.0);
    let mix = |a: f32, b: f32, u: f32| a + (b - a) * u;
    // Single-eased (driven purely by critically-damped SpringValue::flight, NO double cubic easing!):
    // Phase 1 (0.0..0.28): keep +56 deg tilt unchanged, pull straight leftward (-42px) out of the right shelf
    // Phase 2 (0.28..1.0): glide straight to the left Hero Stage while rotating flat around the near-left edge!
    const PULL_SPLIT: f32 = 0.28;
    let pull_dx = 42.0f32;
    let pull_l = slot.left + pull_dx;
    let pull_r = slot.right + pull_dx;
    if tc <= PULL_SPLIT {
        let u = tc / PULL_SPLIT;
        let l = mix(slot.left, pull_l, u);
        let r = mix(slot.right, pull_r, u);
        AltTabCardSlot {
            left: l,
            top: slot.top,
            right: r,
            bottom: slot.bottom,
            thumb_rect: (l + 1.0, slot.top + 1.0, (r - 1.0).max(l + 32.0), (slot.bottom - 1.0).max(slot.top + 32.0)),
            perspective_tilt: slot.perspective_tilt,
            depth_rank: 0,
        }
    } else {
        let u = (tc - PULL_SPLIT) / (1.0 - PULL_SPLIT);
        let l = mix(pull_l, stage.left, u);
        let t_y = mix(slot.top, stage.top, u);
        let r = mix(pull_r, stage.right, u);
        let b_y = mix(slot.bottom, stage.bottom, u);
        AltTabCardSlot {
            left: l,
            top: t_y,
            right: r,
            bottom: b_y,
            thumb_rect: (l + 1.0, t_y + 1.0, (r - 1.0).max(l + 32.0), (b_y - 1.0).max(t_y + 32.0)),
            perspective_tilt: slot.perspective_tilt * (1.0 - u),
            depth_rank: 0,
        }
    }
}

/// Exact point-in-convex-quadrilateral test for 3D perspective-projected Alt+Tab cards.
fn point_in_quad(px: f32, py: f32, q: [(f32, f32); 4]) -> bool {
    let mut pos = 0u8;
    let mut neg = 0u8;
    for i in 0..4 {
        let (x1, y1) = q[i];
        let (x2, y2) = q[(i + 1) % 4];
        let cross = (x2 - x1) * (py - y1) - (y2 - y1) * (px - x1);
        if cross > 0.0 {
            pos += 1;
        } else if cross < 0.0 {
            neg += 1;
        }
    }
    pos == 0 || neg == 0
}

/// Hit-tests top centered group chips, right hero stage, and left cascading windows
/// in reverse order (`.rev()`, so front-right overlapping windows always win!).
pub fn hit_test_alttab_fullscreen(
    x_dip: f32,
    y_dip: f32,
    w_dip: f32,
    h_dip: f32,
    group_count: usize,
    item_count: usize,
    selected_idx: usize,
) -> AltTabHitTarget {
    let visible_groups = group_count.min(8);
    if visible_groups > 0 && y_dip >= 52.0 && y_dip <= 88.0 {
        let chip_w = 124.0f32;
        let chip_gap = 8.0f32;
        let total_w = (visible_groups as f32) * chip_w + (visible_groups.saturating_sub(1) as f32) * chip_gap;
        let start_x = (w_dip - total_w) * 0.5;
        let rel_x = x_dip - start_x;
        if rel_x >= 0.0 && rel_x <= total_w {
            let stride = chip_w + chip_gap;
            let idx = (rel_x / stride).floor() as usize;
            if idx < visible_groups && (rel_x - (idx as f32) * stride) <= chip_w {
                return AltTabHitTarget::GroupChip(idx);
            }
        }
    }

    let (slots, hero) = compute_alttab_fullscreen_slots(w_dip, h_dip, item_count);

    if item_count > 0
        && x_dip >= hero.left
        && x_dip <= hero.right
        && y_dip >= hero.top
        && y_dip <= hero.bottom
    {
        return AltTabHitTarget::WindowRow(selected_idx.min(item_count - 1));
    }

    // Pixel-accurate 3D projected quadrilateral hit-testing in exact reverse paint order:
    // mirrored cards are painted right-to-left (N-1..0), so leftmost overlapping card (0..N) wins!
    // Primary: exact 3D projected quadrilateral hit-test in front-to-back order (0..N)
    for (i, s) in slots.iter().enumerate() {
        let pivot_x = s.right;
        let cy = (s.top + s.bottom) * 0.5;
        let mat = build_d2d_perspective_y_matrix(pivot_x, cy, -0.98 * s.perspective_tilt, 960.0);
        let quad = [
            project_point_4x4(&mat, s.left, s.top),
            project_point_4x4(&mat, s.right, s.top),
            project_point_4x4(&mat, s.right, s.bottom),
            project_point_4x4(&mat, s.left, s.bottom),
        ];
        if point_in_quad(x_dip, y_dip, quad) {
            return AltTabHitTarget::WindowRow(i);
        }
    }
    // Secondary: strictly monotonic right-spine snapping inside the shelf row band so
    // sliding across thin/crowded cards never drops into dead gaps or jumps backward.
    let mut best_spine: Option<(usize, f32)> = None;
    for (i, s) in slots.iter().enumerate() {
        if y_dip >= s.top - 8.0 && y_dip <= s.bottom + 8.0 && x_dip >= s.left - 12.0 && x_dip <= s.right + 12.0 {
            let dist = (x_dip - s.right).abs();
            if best_spine.map(|(_, d)| dist < d).unwrap_or(true) {
                best_spine = Some((i, dist));
            }
        }
    }
    if let Some((idx, _)) = best_spine {
        return AltTabHitTarget::WindowRow(idx);
    }

    AltTabHitTarget::None
}

pub const RADIAL_SIZE_DIP: f32 = 340.0;
pub const RADIAL_RING_RADIUS_DIP: f32 = 112.0;
pub const RADIAL_NODE_HALF_DIP: f32 = 28.0;

/// Centers the circular Radial Taskbar on `(cursor_x, cursor_y)` while strictly clamping
/// inside the containing monitor's work area (`12px` margin) so it never clips off-screen
/// on either primary (`2560x1440`) or secondary (`1920x1080@+190`) monitors.
pub fn compute_radial_rect(
    cursor_x: i32,
    cursor_y: i32,
    size_px: i32,
    work_left: i32,
    work_top: i32,
    work_right: i32,
    work_bottom: i32,
) -> (i32, i32) {
    const MARGIN: i32 = 12;
    let min_x = work_left + MARGIN;
    let max_x = (work_right - size_px - MARGIN).max(min_x);
    let min_y = work_top + MARGIN;
    let max_y = (work_bottom - size_px - MARGIN).max(min_y);
    let desired_x = cursor_x - size_px / 2;
    let desired_y = cursor_y - size_px / 2;
    (desired_x.clamp(min_x, max_x), desired_y.clamp(min_y, max_y))
}

/// Computes the discrete selected item index whose angle is closest to the 12-o'clock notch
/// given `rotation_steps` (continuous float, where each integer step = 1 slot).
pub fn radial_selected_index(rotation_steps: f32, item_count: usize) -> usize {
    if item_count == 0 {
        return 0;
    }
    let rounded = rotation_steps.round() as i64;
    let n = item_count as i64;
    ((-rounded).rem_euclid(n)) as usize
}

/// Computes the nearest fixed-orbit slot index (clockwise from 12 o'clock) for a cursor offset
/// `(dx, dy)` relative to the radial ring center, returning `None` inside `deadzone_dip`.
pub fn radial_hover_slot_index(
    dx_dip: f32,
    dy_dip: f32,
    deadzone_dip: f32,
    item_count: usize,
) -> Option<usize> {
    if item_count == 0 {
        return None;
    }
    let dist = (dx_dip * dx_dip + dy_dip * dy_dip).sqrt();
    if dist < deadzone_dip {
        return None;
    }
    let mut ang = dy_dip.atan2(dx_dip) + std::f32::consts::FRAC_PI_2;
    if ang < 0.0 {
        ang += std::f32::consts::TAU;
    }
    let step = std::f32::consts::TAU / (item_count as f32);
    let idx = ((ang / step).round() as usize) % item_count;
    Some(idx)
}

/// Hit-tests a DIP coordinate inside the `size_dip x size_dip` Radial Taskbar window.
pub fn radial_hit_test(
    x_dip: f32,
    y_dip: f32,
    size_dip: f32,
    item_count: usize,
    rotation_steps: f32,
) -> Option<usize> {
    if item_count == 0 {
        return None;
    }
    let cx = size_dip * 0.5;
    let cy = size_dip * 0.5;
    let step_rad = std::f32::consts::TAU / (item_count as f32);
    let rot_rad = rotation_steps * step_rad;
    let mut best: Option<(usize, f32)> = None;
    for i in 0..item_count {
        let theta = -std::f32::consts::FRAC_PI_2 + (i as f32) * step_rad + rot_rad;
        let nx = cx + RADIAL_RING_RADIUS_DIP * theta.cos();
        let ny = cy + RADIAL_RING_RADIUS_DIP * theta.sin();
        let dx = x_dip - nx;
        let dy = y_dip - ny;
        let d2 = dx * dx + dy * dy;
        let r2 = (RADIAL_NODE_HALF_DIP + 4.0) * (RADIAL_NODE_HALF_DIP + 4.0);
        if d2 <= r2 && best.map_or(true, |(_, bd)| d2 < bd) {
            best = Some((i, d2));
        }
    }
    best.map(|(idx, _)| idx)
}

pub const CTX_MENU_WIDTH_DIP: f32 = 264.0;
pub const CTX_MENU_ROW_H_DIP: f32 = 34.0;
pub const CTX_MENU_ROW_GAP_DIP: f32 = 4.0;
pub const CTX_MENU_PAD_DIP: f32 = 8.0;

pub fn compute_context_menu_height_dip(item_count: usize) -> f32 {
    let n = item_count.max(1) as f32;
    CTX_MENU_PAD_DIP * 2.0 + n * CTX_MENU_ROW_H_DIP + (n - 1.0).max(0.0) * CTX_MENU_ROW_GAP_DIP
}

/// Positions the custom acrylic context menu above/near the cursor, clamped inside monitor bounds.
pub fn compute_context_menu_rect(
    cursor_x: i32,
    cursor_y: i32,
    menu_w: i32,
    menu_h: i32,
    mon_left: i32,
    mon_top: i32,
    mon_right: i32,
    mon_bottom: i32,
) -> (i32, i32) {
    const MARGIN: i32 = 10;
    let min_x = mon_left + MARGIN;
    let max_x = (mon_right - menu_w - MARGIN).max(min_x);
    let min_y = mon_top + MARGIN;
    let max_y = (mon_bottom - menu_h - MARGIN).max(min_y);
    // Open upward from bottom Dock by default so it never covers the Dock itself
    let desired_y = if cursor_y - menu_h - 10 >= min_y {
        cursor_y - menu_h - 10
    } else {
        cursor_y + 10
    };
    (cursor_x.clamp(min_x, max_x), desired_y.clamp(min_y, max_y))
}

/// Computes Desktop context menu placement `(x, y, fold_from_top, fold_from_left)`:
/// - Checks space BELOW cursor first (standard Windows desktop behavior); flips ABOVE only if space below is insufficient.
/// - Checks space to the RIGHT of cursor first; flips LEFT only if near the right screen edge.
/// - Returns `(fold_from_top, fold_from_left)` so the menu blooms directly out of the exact mouse cursor point!
pub fn compute_desktop_context_menu_rect(
    cursor_x: i32,
    cursor_y: i32,
    menu_w: i32,
    menu_h: i32,
    mon_left: i32,
    mon_top: i32,
    mon_right: i32,
    mon_bottom: i32,
) -> (i32, i32, bool, bool) {
    const MARGIN: i32 = 8;
    let min_x = mon_left + MARGIN;
    let max_x = (mon_right - menu_w - MARGIN).max(min_x);
    let min_y = mon_top + MARGIN;
    let max_y = (mon_bottom - menu_h - MARGIN).max(min_y);

    let (mx, fold_from_left) = if cursor_x + menu_w + MARGIN <= mon_right {
        (cursor_x.clamp(min_x, max_x), true)
    } else {
        ((cursor_x - menu_w).clamp(min_x, max_x), false)
    };

    let (my, fold_from_top) = if cursor_y + menu_h + MARGIN <= mon_bottom {
        (cursor_y.clamp(min_y, max_y), true)
    } else {
        ((cursor_y - menu_h).clamp(min_y, max_y), false)
    };

    (mx, my, fold_from_top, fold_from_left)
}

pub fn hit_test_context_menu(x_dip: f32, y_dip: f32, width_dip: f32, item_count: usize) -> Option<usize> {
    if item_count == 0
        || x_dip < CTX_MENU_PAD_DIP
        || x_dip > width_dip - CTX_MENU_PAD_DIP
        || y_dip < CTX_MENU_PAD_DIP
    {
        return None;
    }
    let stride = CTX_MENU_ROW_H_DIP + CTX_MENU_ROW_GAP_DIP;
    let rel_y = y_dip - CTX_MENU_PAD_DIP;
    let total_h = (item_count as f32) * stride - CTX_MENU_ROW_GAP_DIP;
    if rel_y > total_h {
        return None;
    }
    // Zero dead-gap between adjacent rows so hover highlight glides continuously at 180Hz!
    let idx = (rel_y / stride).floor() as usize;
    Some(idx.min(item_count - 1))
}

pub const MENU_WIDTH_DIP: f32 = 560.0;
pub const MENU_HEIGHT_DIP: f32 = 472.0;
pub const MENU_MAX_VISIBLE_ROWS: usize = 7;
pub const MENU_PAD_X_DIP: f32 = 16.0;
pub const MENU_SEARCH_TOP_DIP: f32 = 14.0;
pub const MENU_SEARCH_BOTTOM_DIP: f32 = 52.0;
pub const MENU_TABS_TOP_DIP: f32 = 60.0;
pub const MENU_TABS_BOTTOM_DIP: f32 = 88.0;
pub const MENU_ROWS_TOP_DIP: f32 = 96.0;
pub const MENU_ROW_H_DIP: f32 = 46.0;
pub const MENU_ROW_GAP_DIP: f32 = 5.0;
pub const MENU_ACTION_BTN_W_DIP: f32 = 48.0;
pub const MENU_ACTION_BTN_H_DIP: f32 = 26.0;
pub const MENU_ACTION_BTN_GAP_DIP: f32 = 6.0;

/// Anchors the Start Menu near `(cursor_x, cursor_y)` while strictly clamping inside
/// the containing monitor's work area with a 12px safety margin.
pub fn compute_cursor_menu_rect(
    cursor_x: i32,
    cursor_y: i32,
    menu_w: i32,
    menu_h: i32,
    work_left: i32,
    work_top: i32,
    work_right: i32,
    work_bottom: i32,
) -> (i32, i32) {
    const MARGIN: i32 = 12;
    let min_x = work_left + MARGIN;
    let max_x = (work_right - menu_w - MARGIN).max(min_x);
    let min_y = work_top + MARGIN;
    let max_y = (work_bottom - menu_h - MARGIN).max(min_y);

    let desired_x = cursor_x - menu_w / 3;
    let mut desired_y = cursor_y + 12;
    if desired_y + menu_h > work_bottom - MARGIN {
        desired_y = cursor_y - menu_h - 12;
    }

    (desired_x.clamp(min_x, max_x), desired_y.clamp(min_y, max_y))
}

/// Pure DIP-space hit-testing for Start Menu tabs, rows, and right-aligned action buttons.
pub fn hit_test_start_menu(
    x_dip: f32,
    y_dip: f32,
    width_dip: f32,
    is_typing: bool,
    row_action_counts: &[usize],
) -> MenuHitTarget {
    if x_dip < MENU_PAD_X_DIP || x_dip > width_dip - MENU_PAD_X_DIP {
        return MenuHitTarget::None;
    }

    // Tab strip hit-test (silent mode only)
    if !is_typing && y_dip >= MENU_TABS_TOP_DIP && y_dip <= MENU_TABS_BOTTOM_DIP {
        let inner_w = (width_dip - MENU_PAD_X_DIP * 2.0).max(1.0);
        let tab_gap = 8.0;
        let tab_w = (inner_w - tab_gap * 3.0) / 4.0;
        let rel_x = x_dip - MENU_PAD_X_DIP;
        let stride = tab_w + tab_gap;
        let idx = (rel_x / stride).floor() as usize;
        if idx < 4 && (rel_x - (idx as f32) * stride) <= tab_w {
            return MenuHitTarget::Tab(idx);
        }
        return MenuHitTarget::None;
    }

    // Rows hit-test
    if y_dip >= MENU_ROWS_TOP_DIP {
        let stride = MENU_ROW_H_DIP + MENU_ROW_GAP_DIP;
        let rel_y = y_dip - MENU_ROWS_TOP_DIP;
        let row_idx = (rel_y / stride).floor() as usize;
        if row_idx < row_action_counts.len() && row_idx < MENU_MAX_VISIBLE_ROWS {
            let within_y = rel_y - (row_idx as f32) * stride;
            if within_y <= MENU_ROW_H_DIP {
                let action_count = row_action_counts[row_idx];
                if action_count > 0 {
                    let btn_top = (MENU_ROW_H_DIP - MENU_ACTION_BTN_H_DIP) * 0.5;
                    let btn_bottom = btn_top + MENU_ACTION_BTN_H_DIP;
                    if within_y >= btn_top && within_y <= btn_bottom {
                        let right_edge = width_dip - MENU_PAD_X_DIP - 8.0;
                        let total_w = (action_count as f32) * MENU_ACTION_BTN_W_DIP
                            + (action_count.saturating_sub(1) as f32) * MENU_ACTION_BTN_GAP_DIP;
                        let start_x = right_edge - total_w;
                        if x_dip >= start_x && x_dip <= right_edge {
                            let b_stride = MENU_ACTION_BTN_W_DIP + MENU_ACTION_BTN_GAP_DIP;
                            let rel_bx = x_dip - start_x;
                            let a_idx = (rel_bx / b_stride).floor() as usize;
                            if a_idx < action_count
                                && (rel_bx - (a_idx as f32) * b_stride) <= MENU_ACTION_BTN_W_DIP
                            {
                                return MenuHitTarget::RowAction {
                                    row: row_idx,
                                    action_idx: a_idx,
                                };
                            }
                        }
                    }
                }
                return MenuHitTarget::RowPrimary(row_idx);
            }
        }
    }

    MenuHitTarget::None
}


#[derive(Debug, Clone)]
pub struct DockItemVisual {
    pub label: String,
    pub is_active: bool,
    pub is_minimized: bool,
    pub is_hovered: bool,
    pub hover_lift: f32,
    pub window_count: usize,
    pub icon_key: Option<u64>,
    /// 0.0..=1.0 enter/exit presence factor (1.0 = fully visible, <1.0 = smoothly entering/exiting).
    pub presence: f32,
    /// Horizontal spring offset in DIPs for 180Hz in-Dock reorder & neighbor slide-aside.
    pub offset_x_dip: f32,
    /// r123: Outer square progress ring (`None` when idle -> zero pixels drawn).
    pub progress_ring: Option<f32>,
    /// r123: 0=Idle, 1=Running (blue), 2=Done (green), 3=Failed (red), 4=Paused (amber).
    pub progress_ring_state: u8,
    /// r123: Opacity multiplier in `0.0..=1.0` (used for 1.2s Done hold + fade-out).
    pub progress_ring_alpha: f32,
}

/// Samples a continuous clockwise polyline along a rounded rectangle's perimeter
/// starting at the top-left corner `(left + r, top)` (`0%`) and closing back at `100%`.
pub fn sample_rounded_rect_progress_points(
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
    corner_radius: f32,
    progress: f32,
) -> Vec<(f32, f32)> {
    let prog = progress.clamp(0.0, 1.0);
    if prog <= 0.0005 || right <= left || bottom <= top {
        return Vec::new();
    }
    let w = right - left;
    let h = bottom - top;
    let r = corner_radius.clamp(0.0, (w * 0.5).min(h * 0.5));
    let top_len = (w - 2.0 * r).max(0.0);
    let side_len = (h - 2.0 * r).max(0.0);
    let arc_len = std::f32::consts::FRAC_PI_2 * r;
    let total_perim = 2.0 * top_len + 2.0 * side_len + 4.0 * arc_len;
    if total_perim <= 0.01 {
        return Vec::new();
    }
    let mut rem = total_perim * prog;
    let mut pts: Vec<(f32, f32)> = Vec::with_capacity(64);
    pts.push((left + r, top));

    let push_line = |pts: &mut Vec<(f32, f32)>, rem: &mut f32, x0: f32, y0: f32, x1: f32, y1: f32, seg_len: f32| {
        if *rem <= 0.0 || seg_len <= 0.0001 {
            return;
        }
        let take = (*rem).min(seg_len);
        let t = take / seg_len;
        pts.push((x0 + (x1 - x0) * t, y0 + (y1 - y0) * t));
        *rem -= take;
    };
    let push_arc = |pts: &mut Vec<(f32, f32)>, rem: &mut f32, cx: f32, cy: f32, r: f32, a0: f32, a1: f32, seg_len: f32| {
        if *rem <= 0.0 || seg_len <= 0.0001 || r <= 0.0001 {
            return;
        }
        let take = (*rem).min(seg_len);
        let frac = take / seg_len;
        let steps = ((frac * 12.0).ceil() as usize).max(1);
        for s in 1..=steps {
            let f = (s as f32 / steps as f32) * frac;
            let ang = a0 + (a1 - a0) * f;
            pts.push((cx + r * ang.cos(), cy + r * ang.sin()));
        }
        *rem -= take;
    };

    use std::f32::consts::{FRAC_PI_2, PI};
    push_line(&mut pts, &mut rem, left + r, top, right - r, top, top_len);
    push_arc(&mut pts, &mut rem, right - r, top + r, r, -FRAC_PI_2, 0.0, arc_len);
    push_line(&mut pts, &mut rem, right, top + r, right, bottom - r, side_len);
    push_arc(&mut pts, &mut rem, right - r, bottom - r, r, 0.0, FRAC_PI_2, arc_len);
    push_line(&mut pts, &mut rem, right - r, bottom, left + r, bottom, top_len);
    push_arc(&mut pts, &mut rem, left + r, bottom - r, r, FRAC_PI_2, PI, arc_len);
    push_line(&mut pts, &mut rem, left, bottom - r, left, top + r, side_len);
    push_arc(&mut pts, &mut rem, left + r, top + r, r, PI, 3.0 * FRAC_PI_2, arc_len);
    pts
}

/// Stage F r6: Monitor picker (Scheme A: secondary floating popover with mini topology + list).
pub const MONITOR_PICKER_WIDTH_DIP: f32 = 256.0;
pub const MONITOR_PICKER_PAD_DIP: f32 = 12.0;
pub const MONITOR_PICKER_HEADER_H_DIP: f32 = 22.0;
pub const MONITOR_PICKER_TOPO_H_DIP: f32 = 90.0;
pub const MONITOR_PICKER_ROW_H_DIP: f32 = 34.0;

#[derive(Debug, Clone)]
pub struct MonitorPickerItem {
    pub index: usize,
    pub label: String,
    pub resolution: String,
    pub bounds: (i32, i32, i32, i32),
    pub is_current: bool,
    pub is_primary: bool,
}

pub fn compute_monitor_picker_size_dip(count: usize) -> (f32, f32) {
    let n = count.max(1) as f32;
    let h = MONITOR_PICKER_PAD_DIP * 2.0
        + MONITOR_PICKER_HEADER_H_DIP
        + MONITOR_PICKER_TOPO_H_DIP
        + 10.0
        + n * MONITOR_PICKER_ROW_H_DIP;
    (MONITOR_PICKER_WIDTH_DIP, h)
}

#[allow(clippy::too_many_arguments)]
pub fn compute_monitor_picker_rect(
    anchor_left: i32,
    anchor_right: i32,
    anchor_top: i32,
    w_px: i32,
    h_px: i32,
    work_left: i32,
    work_top: i32,
    work_right: i32,
    work_bottom: i32,
) -> (i32, i32) {
    let gap = 6;
    let right_x = anchor_right + gap;
    let raw_x = if right_x + w_px <= work_right - 8 {
        right_x
    } else {
        anchor_left - gap - w_px
    };
    let x = raw_x.clamp(work_left + 8, (work_right - 8 - w_px).max(work_left + 8));
    let y = anchor_top.clamp(work_top + 8, (work_bottom - 8 - h_px).max(work_top + 8));
    (x, y)
}

/// Computes proportional DIP `(left, top, right, bottom)` boxes for each monitor inside
/// the MonitorPicker mini-topology tray, preserving physical multi-monitor relative placement.
pub fn compute_monitor_topology_boxes_dip(items: &[MonitorPickerItem]) -> Vec<(f32, f32, f32, f32)> {
    if items.is_empty() {
        return Vec::new();
    }
    let min_x = items.iter().map(|m| m.bounds.0).min().unwrap_or(0) as f32;
    let min_y = items.iter().map(|m| m.bounds.1).min().unwrap_or(0) as f32;
    let max_x = items.iter().map(|m| m.bounds.2).max().unwrap_or(1920) as f32;
    let max_y = items.iter().map(|m| m.bounds.3).max().unwrap_or(1080) as f32;
    let span_w = (max_x - min_x).max(1.0);
    let span_h = (max_y - min_y).max(1.0);

    let tray_l = MONITOR_PICKER_PAD_DIP + 8.0;
    let tray_t = MONITOR_PICKER_PAD_DIP + MONITOR_PICKER_HEADER_H_DIP + 8.0;
    let tray_w = (MONITOR_PICKER_WIDTH_DIP - MONITOR_PICKER_PAD_DIP * 2.0 - 16.0).max(40.0);
    let tray_h = (MONITOR_PICKER_TOPO_H_DIP - 16.0).max(24.0);

    let scale = (tray_w / span_w).min(tray_h / span_h);
    let used_w = span_w * scale;
    let used_h = span_h * scale;
    let ox = tray_l + (tray_w - used_w) * 0.5;
    let oy = tray_t + (tray_h - used_h) * 0.5;

    items
        .iter()
        .map(|m| {
            let l = ox + (m.bounds.0 as f32 - min_x) * scale + 1.5;
            let t = oy + (m.bounds.1 as f32 - min_y) * scale + 1.5;
            let r = (ox + (m.bounds.2 as f32 - min_x) * scale - 1.5).max(l + 18.0);
            let b = (oy + (m.bounds.3 as f32 - min_y) * scale - 1.5).max(t + 14.0);
            (l, t, r, b)
        })
        .collect()
}

/// Hit-tests both the top mini-topology monitor boxes and the bottom list rows.
/// Returns the 0-based index into `items`.
pub fn hit_test_monitor_picker(
    x_dip: f32,
    y_dip: f32,
    items: &[MonitorPickerItem],
) -> Option<usize> {
    if items.is_empty() {
        return None;
    }
    let boxes = compute_monitor_topology_boxes_dip(items);
    for (i, &(l, t, r, b)) in boxes.iter().enumerate() {
        if x_dip >= l && x_dip <= r && y_dip >= t && y_dip <= b {
            return Some(i);
        }
    }
    let list_top = MONITOR_PICKER_PAD_DIP + MONITOR_PICKER_HEADER_H_DIP + MONITOR_PICKER_TOPO_H_DIP + 10.0;
    if x_dip >= MONITOR_PICKER_PAD_DIP
        && x_dip <= MONITOR_PICKER_WIDTH_DIP - MONITOR_PICKER_PAD_DIP
        && y_dip >= list_top
    {
        let idx = ((y_dip - list_top) / MONITOR_PICKER_ROW_H_DIP).floor() as usize;
        if idx < items.len() {
            return Some(idx);
        }
    }
    None
}

/// Stage H1/K-r148: Modern Windows-rail + dual-column Start Menu v2 geometry constants (DIPs).
pub const SM2_RAIL_W_DIP: f32 = 52.0;
pub const SM2_LEFT_X_DIP: f32 = 64.0;
pub const SM2_WIDTH_DIP: f32 = 808.0;
pub const SM2_HEIGHT_DIP: f32 = 528.0;
pub const SM2_PAD_DIP: f32 = 16.0;
pub const SM2_SEARCH_H_DIP: f32 = 40.0;
pub const SM2_CLIP_H_DIP: f32 = 34.0;
pub const SM2_LEFT_W_DIP: f32 = 252.0;
pub const SM2_COL_GAP_DIP: f32 = 14.0;
pub const SM2_FOOTER_H_DIP: f32 = 38.0;
pub const SM2_ROW_H_DIP: f32 = 34.0;
pub const SM2_HEADER_H_DIP: f32 = 28.0;
pub const SM2_RIGHT_HDR_H_DIP: f32 = 32.0;

#[derive(Debug, Clone)]
pub struct StartMenu2ClipVisual {
    pub badge: String,
    pub preview: String,
    pub actions: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct StartMenu2AlphaRowVisual {
    pub is_header: bool,
    pub is_folder: bool,
    pub folder_expanded: bool,
    pub indented: bool,
    pub expand_t: f32,
    pub label: String,
    pub icon_key: Option<u64>,
}

#[derive(Debug, Clone)]
pub struct StartMenu2TileVisual {
    pub title: String,
    pub subtitle: String,
    pub is_wide: bool,
    pub icon_key: Option<u64>,
    pub is_hovered: bool,
}

#[derive(Debug, Clone)]
pub struct StartMenu2SearchRowVisual {
    pub badge: String,
    pub title: String,
    pub subtitle: String,
    pub is_selected: bool,
}

/// Stage K r148: Built-in Luma Files shortcut card rendered inside Start Menu Right Tab 1.
#[derive(Debug, Clone)]
pub struct StartMenu2FileShortcutVisual {
    pub glyph: String,
    pub title: String,
    pub subtitle: String,
    pub path: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartMenu2Hit {
    None,
    /// Far-left Windows rail: 0=User, 1=LumaFiles, 2=Settings, 3=Power, 4=SafeExit
    RailAction(usize),
    /// Inline Power flyout above Rail Power button: 0=Sleep, 1=Lock, 2=Restart, 3=Shutdown
    PowerAction(usize),
    /// Built-in Luma Files shortcut card in Right Tab 1
    FileShortcut(usize),
    ClipboardAction(usize),
    AlphaHeader(usize),
    AlphaFolder(usize),
    AlphaApp(usize),
    AlphaJumpCell(usize),
    SearchResult(usize),
    RightTab(usize),
    PinnedTile(usize),
    FooterAction(usize),
}

/// Computes the 5 far-left Windows rail icon button rects in Start Menu DIP coordinates:
/// 0=User (top), 1=Luma Files, 2=Settings, 3=Power, 4=Safe Exit (bottom).
pub fn compute_sm2_rail_rects_dip() -> [(f32, f32, f32, f32); 5] {
    let l = 6.0f32;
    let r = SM2_RAIL_W_DIP - 6.0;
    let bh = 36.0f32;
    let gap = 6.0f32;
    let b4 = SM2_HEIGHT_DIP - 10.0;
    let b3 = b4 - bh - gap;
    let b2 = b3 - bh - gap;
    let b1 = b2 - bh - gap;
    [
        (l, 16.0, r, 16.0 + bh),
        (l, b1 - bh, r, b1),
        (l, b2 - bh, r, b2),
        (l, b3 - bh, r, b3),
        (l, b4 - bh, r, b4),
    ]
}

/// Computes the centered Power & Session dialog rect and its 6 item rects inside Start Menu
/// (0=Sleep, 1=Lock, 2=Restart, 3=Shutdown, 4=RestartExplorer, 5=SafeExit).
pub fn compute_sm2_power_menu_dip() -> ((f32, f32, f32, f32), [(f32, f32, f32, f32); 6]) {
    let mw = 232.0f32;
    let hdr_h = 30.0f32;
    let row_h = 34.0f32;
    let pad = 8.0f32;
    let mh = pad * 2.0 + hdr_h + row_h * 6.0;
    let area_cx = (SM2_LEFT_X_DIP + SM2_WIDTH_DIP - SM2_PAD_DIP) * 0.5;
    let area_cy = SM2_HEIGHT_DIP * 0.5;
    let ml = (area_cx - mw * 0.5).round();
    let mt = (area_cy - mh * 0.5).round();
    let mb = mt + mh;
    let mut rows = [(0.0, 0.0, 0.0, 0.0); 6];
    for (i, slot) in rows.iter_mut().enumerate() {
        let rt = mt + pad + hdr_h + (i as f32) * row_h;
        *slot = (ml + pad, rt + 1.0, ml + mw - pad, rt + row_h - 1.0);
    }
    ((ml, mt, ml + mw, mb), rows)
}

/// Computes the 2-column grid of Luma Files shortcut cards in Start Menu Right Tab 1.
pub fn compute_sm2_file_shortcut_rects_dip(
    count: usize,
    area_x: f32,
    area_y: f32,
    area_w: f32,
) -> Vec<(f32, f32, f32, f32)> {
    let mut out = Vec::with_capacity(count);
    let cols = 2usize;
    let gap = 8.0f32;
    let cw = ((area_w - gap * (cols as f32 - 1.0)) / cols as f32).max(90.0);
    let ch = 52.0f32;
    for i in 0..count {
        let col = i % cols;
        let row = i / cols;
        let l = area_x + (col as f32) * (cw + gap);
        let t = area_y + (row as f32) * (ch + gap);
        out.push((l, t, l + cw, t + ch));
    }
    out
}

/// Centers Start Menu v2 horizontally above the bottom Dock on the active monitor.
#[allow(clippy::too_many_arguments)]
/// Screen-edge slide origin for Start Menu v2.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartMenuSlideOrigin {
    /// Triggered by keyboard (Win / Alt+Space / side button): centered above Dock, slides up from bottom edge.
    BottomDock,
    /// Triggered by mouse click on Topbar Start pill: anchored under Start pill, slides down from top edge.
    TopStartButton,
}

pub fn compute_sm2_rect(
    work_left: i32,
    work_top: i32,
    work_right: i32,
    work_bottom: i32,
    dock_top: i32,
    w_px: i32,
    h_px: i32,
) -> (i32, i32) {
    let cx = (work_left + work_right) / 2;
    let x = (cx - w_px / 2).clamp(work_left + 12, (work_right - w_px - 12).max(work_left + 12));
    let y = (dock_top - h_px - 12).clamp(work_top + 12, (work_bottom - h_px - 12).max(work_top + 12));
    (x, y)
}

pub fn compute_sm2_rect_for_origin(
    work_left: i32,
    work_top: i32,
    work_right: i32,
    work_bottom: i32,
    dock_top: i32,
    topbar_bottom: i32,
    start_anchor_x: i32,
    w_px: i32,
    h_px: i32,
    origin: StartMenuSlideOrigin,
) -> (i32, i32) {
    match origin {
        StartMenuSlideOrigin::BottomDock => {
            compute_sm2_rect(work_left, work_top, work_right, work_bottom, dock_top, w_px, h_px)
        }
        StartMenuSlideOrigin::TopStartButton => {
            let x = start_anchor_x.clamp(work_left + 10, (work_right - w_px - 10).max(work_left + 10));
            let y = (topbar_bottom + 8).clamp(work_top + 4, (work_bottom - h_px - 12).max(work_top + 4));
            (x, y)
        }
    }
}

/// Packs `1×1` (1-col) and `2×1` (2-col) tiles into a 4-column grid on the right Start Menu pane.
pub fn compute_sm2_tile_rects_dip(
    tiles: &[StartMenu2TileVisual],
    pane_left: f32,
    pane_top: f32,
    pane_w: f32,
) -> Vec<(f32, f32, f32, f32)> {
    const COLS: usize = 4;
    let gap = 10.0f32;
    let cell_w = ((pane_w - gap * (COLS as f32 - 1.0)) / (COLS as f32)).max(64.0);
    let cell_h = 84.0f32;
    let mut col = 0usize;
    let mut row = 0usize;
    let mut out = Vec::with_capacity(tiles.len());
    for t in tiles {
        let span = if t.is_wide { 2 } else { 1 };
        if col + span > COLS {
            col = 0;
            row += 1;
        }
        let l = pane_left + (col as f32) * (cell_w + gap);
        let top = pane_top + (row as f32) * (cell_h + gap);
        let r = l + (span as f32) * cell_w + ((span - 1) as f32) * gap;
        let b = top + cell_h;
        out.push((l, top, r, b));
        col += span;
        if col >= COLS {
            col = 0;
            row += 1;
        }
    }
    out
}

/// Computes the 30 DIP cell rects for the Win10/11 4-column A–Z jump matrix inside the left pane.
pub fn compute_sm2_jump_grid_rects_dip(
    left_x: f32,
    body_top: f32,
    left_w: f32,
    body_h: f32,
) -> [(f32, f32, f32, f32); 30] {
    let cols = 4usize;
    let rows = 8usize;
    let pad = 6.0f32;
    let cw = ((left_w - pad * 2.0) / cols as f32).max(24.0);
    let ch = ((body_h - pad * 2.0) / rows as f32).max(24.0);
    let mut out = [(0.0f32, 0.0f32, 0.0f32, 0.0f32); 30];
    for (i, slot) in out.iter_mut().enumerate() {
        let r = i / cols;
        let c = i % cols;
        let l = left_x + pad + (c as f32) * cw;
        let t = body_top + pad + (r as f32) * ch;
        *slot = (l, t, l + cw, t + ch);
    }
    out
}

#[allow(clippy::too_many_arguments)]
/// Returns the exact A–Z list viewport height in DIP used identically by layout,
/// mouse-wheel scrolling, and A–Z semantic-jump clamping so wheel & jump never diverge.
pub fn start_menu_v2_list_viewport_h_dip(has_clipboard_bar: bool) -> f32 {
    let clip_top = SM2_PAD_DIP + SM2_SEARCH_H_DIP + 8.0;
    let body_top = if has_clipboard_bar {
        clip_top + SM2_CLIP_H_DIP + 10.0
    } else {
        SM2_PAD_DIP + SM2_SEARCH_H_DIP + 10.0
    };
    let footer_top = SM2_HEIGHT_DIP - 14.0;
    (footer_top - body_top).max(60.0)
}

/// Single source of truth for a single Start Menu v2 A–Z row height in DIP,
/// respecting live `expand_t` for indented folder children.
#[inline]
pub fn sm2_alpha_row_height_dip(row: &StartMenu2AlphaRowVisual) -> f32 {
    if row.is_header {
        SM2_HEADER_H_DIP
    } else if row.indented {
        SM2_ROW_H_DIP * row.expand_t.clamp(0.0, 1.0)
    } else {
        SM2_ROW_H_DIP
    }
}

/// Computes `rows.len() + 1` cumulative Y offsets (prefix sums) in DIP for O(1) scroll-bound
/// and jump-target queries and O(log N) viewport virtualization / hit-testing.
pub fn compute_sm2_alpha_prefix_heights(rows: &[StartMenu2AlphaRowVisual]) -> Vec<f32> {
    let mut prefix = Vec::with_capacity(rows.len() + 1);
    let mut acc = 0.0f32;
    prefix.push(0.0);
    for r in rows {
        acc += sm2_alpha_row_height_dip(r);
        prefix.push(acc);
    }
    prefix
}

/// Computes the exact 30-slot A–Z jump matrix cell rects scaled identically to the visual
/// semantic-zoom animation (`letter_grid_t` in `0.0..=1.0`), ensuring 1:1 hit/render parity.
pub fn compute_sm2_jump_grid_scaled_rects_dip(
    left_x: f32,
    body_top: f32,
    left_w: f32,
    body_h: f32,
    letter_grid_t: f32,
) -> [(f32, f32, f32, f32); 30] {
    let base = compute_sm2_jump_grid_rects_dip(left_x, body_top, left_w, body_h);
    let gt = letter_grid_t.clamp(0.0, 1.0);
    let overlay_ease = 1.0 - (1.0 - gt).powi(3);
    let zoom = 1.0 + (1.0 - overlay_ease) * 0.28;
    let cx0 = left_x + left_w * 0.5;
    let cy0 = body_top + body_h * 0.5;
    let mut out = [(0.0f32, 0.0f32, 0.0f32, 0.0f32); 30];
    for (i, &(l, t, r, b)) in base.iter().enumerate() {
        out[i] = (
            cx0 + (l - cx0) * zoom,
            cy0 + (t - cy0) * zoom,
            cx0 + (r - cx0) * zoom,
            cy0 + (b - cy0) * zoom,
        );
    }
    out
}

#[allow(clippy::too_many_arguments)]
pub fn hit_test_start_menu_v2(
    x_dip: f32,
    y_dip: f32,
    has_query: bool,
    clip_action_count: usize,
    letter_grid_open: bool,
    alpha_rows: &[StartMenu2AlphaRowVisual],
    scroll_y_dip: f32,
    search_count: usize,
    right_tab: usize,
    tiles: &[StartMenu2TileVisual],
) -> StartMenu2Hit {
    hit_test_start_menu_v2_with_grid_t(
        x_dip,
        y_dip,
        has_query,
        clip_action_count,
        letter_grid_open,
        if letter_grid_open { 1.0 } else { 0.0 },
        alpha_rows,
        scroll_y_dip,
        search_count,
        right_tab,
        tiles,
    )
}

/// Visibility threshold shared by Start Menu v2 rendering and hit-testing for the A–Z jump matrix.
pub const SM2_GRID_VISIBLE_THRESHOLD: f32 = 0.02;

#[allow(clippy::too_many_arguments)]
pub fn hit_test_start_menu_v2_with_grid_t(
    x_dip: f32,
    y_dip: f32,
    has_query: bool,
    clip_action_count: usize,
    letter_grid_open: bool,
    letter_grid_t: f32,
    alpha_rows: &[StartMenu2AlphaRowVisual],
    scroll_y_dip: f32,
    search_count: usize,
    right_tab: usize,
    tiles: &[StartMenu2TileVisual],
) -> StartMenu2Hit {
    let prefix = compute_sm2_alpha_prefix_heights(alpha_rows);
    hit_test_start_menu_v2_with_snapshot(
        x_dip,
        y_dip,
        has_query,
        clip_action_count,
        letter_grid_open,
        letter_grid_t,
        alpha_rows,
        &prefix,
        scroll_y_dip,
        search_count,
        right_tab,
        tiles,
    )
}

/// Zero-allocation hit-tester using the host's precomputed `alpha_prefix_y` snapshot and unified
/// visibility/interaction rules for the A–Z jump matrix transition.
#[allow(clippy::too_many_arguments)]
#[allow(clippy::too_many_arguments)]
pub fn hit_test_start_menu_v2_with_snapshot(
    x_dip: f32,
    y_dip: f32,
    has_query: bool,
    clip_action_count: usize,
    letter_grid_open: bool,
    letter_grid_t: f32,
    alpha_rows: &[StartMenu2AlphaRowVisual],
    alpha_prefix_y: &[f32],
    scroll_y_dip: f32,
    search_count: usize,
    right_tab: usize,
    tiles: &[StartMenu2TileVisual],
) -> StartMenu2Hit {
    hit_test_start_menu_v2_full(
        x_dip,
        y_dip,
        has_query,
        clip_action_count,
        letter_grid_open,
        letter_grid_t,
        alpha_rows,
        alpha_prefix_y,
        scroll_y_dip,
        search_count,
        right_tab,
        tiles,
        0,
        false,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn hit_test_start_menu_v2_full(
    x_dip: f32,
    y_dip: f32,
    has_query: bool,
    clip_action_count: usize,
    letter_grid_open: bool,
    letter_grid_t: f32,
    alpha_rows: &[StartMenu2AlphaRowVisual],
    alpha_prefix_y: &[f32],
    scroll_y_dip: f32,
    search_count: usize,
    right_tab: usize,
    tiles: &[StartMenu2TileVisual],
    file_shortcut_count: usize,
    power_menu_open: bool,
) -> StartMenu2Hit {
    if x_dip < 0.0 || x_dip > SM2_WIDTH_DIP || y_dip < 0.0 || y_dip > SM2_HEIGHT_DIP {
        return StartMenu2Hit::None;
    }
    // 0a. Inline Power flyout (topmost modal overlay inside Start Menu when open)
    if power_menu_open {
        let ((ml, mt, mr, mb), rows) = compute_sm2_power_menu_dip();
        if x_dip >= ml && x_dip <= mr && y_dip >= mt && y_dip <= mb {
            for (i, &(rl, rt, rr, rb)) in rows.iter().enumerate() {
                if x_dip >= rl && x_dip <= rr && y_dip >= rt && y_dip <= rb {
                    return StartMenu2Hit::PowerAction(i);
                }
            }
            return StartMenu2Hit::None;
        }
    }
    // 0b. Far-left Windows classic rail (0..SM2_RAIL_W_DIP)
    if x_dip <= SM2_RAIL_W_DIP {
        let rail = compute_sm2_rail_rects_dip();
        for (i, &(rl, rt, rr, rb)) in rail.iter().enumerate() {
            if x_dip >= rl && x_dip <= rr && y_dip >= rt && y_dip <= rb {
                return StartMenu2Hit::RailAction(i);
            }
        }
        return StartMenu2Hit::None;
    }
    let clip_top = SM2_PAD_DIP + SM2_SEARCH_H_DIP + 8.0;
    if clip_action_count > 0 && y_dip >= clip_top && y_dip <= clip_top + SM2_CLIP_H_DIP {
        let btn_w = 72.0f32;
        let gap = 6.0f32;
        let mut rx = SM2_WIDTH_DIP - SM2_PAD_DIP;
        for i in (0..clip_action_count).rev() {
            let bl = rx - btn_w;
            if x_dip >= bl && x_dip <= rx {
                return StartMenu2Hit::ClipboardAction(i);
            }
            rx = bl - gap;
        }
        return StartMenu2Hit::None;
    }

    let body_top = if clip_action_count > 0 {
        clip_top + SM2_CLIP_H_DIP + 10.0
    } else {
        SM2_PAD_DIP + SM2_SEARCH_H_DIP + 10.0
    };
    let footer_top = SM2_HEIGHT_DIP - 14.0;
    let body_h = (footer_top - body_top).max(60.0);

    if y_dip < body_top || y_dip > body_top + body_h {
        return StartMenu2Hit::None;
    }

    if has_query {
        let row_h = 44.0f32;
        let idx = ((y_dip - body_top) / row_h).floor() as usize;
        if idx < search_count {
            return StartMenu2Hit::SearchResult(idx);
        }
        return StartMenu2Hit::None;
    }

    let left_x = SM2_LEFT_X_DIP;
    let left_r = left_x + SM2_LEFT_W_DIP;
    if x_dip >= left_x && x_dip <= left_r {
        let gt = letter_grid_t.clamp(0.0, 1.0);
        if gt > SM2_GRID_VISIBLE_THRESHOLD {
            // Matrix overlay is visibly drawn: NEVER fall through to AlphaApp underneath!
            // Only allow interactive hits when opening/open (letter_grid_open == true).
            if !letter_grid_open {
                return StartMenu2Hit::None;
            }
            let cells = compute_sm2_jump_grid_scaled_rects_dip(
                left_x,
                body_top,
                SM2_LEFT_W_DIP,
                body_h,
                gt,
            );
            for (i, &(l, t, r, b)) in cells.iter().enumerate() {
                // Match exact visual inner pill bounds (inset 3.0 DIP horiz, 2.5 DIP vert)
                if x_dip >= l + 3.0 && x_dip <= r - 3.0 && y_dip >= t + 2.5 && y_dip <= b - 2.5 {
                    return StartMenu2Hit::AlphaJumpCell(i);
                }
            }
            return StartMenu2Hit::None;
        } else if letter_grid_open {
            // Opening requested but matrix not yet visible (gt <= 0.02): block premature hits
            return StartMenu2Hit::None;
        } else {
            let target_rel_y = (y_dip - body_top) + scroll_y_dip;
            if target_rel_y < 0.0 || alpha_prefix_y.len() != alpha_rows.len() + 1 {
                return StartMenu2Hit::None;
            }
            let total_h = *alpha_prefix_y.last().unwrap_or(&0.0);
            if target_rel_y >= total_h {
                return StartMenu2Hit::None;
            }
            let idx = alpha_prefix_y.partition_point(|&off| off <= target_rel_y).saturating_sub(1);
            if let Some(row) = alpha_rows.get(idx) {
                if sm2_alpha_row_height_dip(row) > 0.5 {
                    return if row.is_header {
                        StartMenu2Hit::AlphaHeader(idx)
                    } else if row.is_folder {
                        StartMenu2Hit::AlphaFolder(idx)
                    } else {
                        StartMenu2Hit::AlphaApp(idx)
                    };
                }
            }
            return StartMenu2Hit::None;
        }
    }

    let right_x = left_r + SM2_COL_GAP_DIP;
    let right_w = SM2_WIDTH_DIP - SM2_PAD_DIP - right_x;
    if x_dip >= right_x && x_dip <= right_x + right_w {
        // Right pane header tabs: [常用磁贴] [文件 · 预留]
        if y_dip <= body_top + SM2_RIGHT_HDR_H_DIP {
            if x_dip <= right_x + 96.0 {
                return StartMenu2Hit::RightTab(0);
            } else if x_dip <= right_x + 216.0 {
                return StartMenu2Hit::RightTab(1);
            }
            return StartMenu2Hit::None;
        }
        let tile_top = body_top + SM2_RIGHT_HDR_H_DIP + 8.0;
        if right_tab == 0 {
            let rects = compute_sm2_tile_rects_dip(tiles, right_x, tile_top, right_w);
            for (i, &(l, t, r, b)) in rects.iter().enumerate() {
                if x_dip >= l && x_dip <= r && y_dip >= t && y_dip <= b {
                    return StartMenu2Hit::PinnedTile(i);
                }
            }
        } else if file_shortcut_count > 0 {
            let rects = compute_sm2_file_shortcut_rects_dip(file_shortcut_count, right_x, tile_top, right_w);
            for (i, &(l, t, r, b)) in rects.iter().enumerate() {
                if b > body_top + body_h {
                    break;
                }
                if x_dip >= l && x_dip <= r && y_dip >= t && y_dip <= b {
                    return StartMenu2Hit::FileShortcut(i);
                }
            }
        }
    }
    StartMenu2Hit::None
}

/// Pure-logic Dock geometry calculator (unit-tested cross-platform).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelativeSide {
    Left,
    Right,
}

/// Determines whether a secondary monitor sits to the left or right of the primary monitor.
pub fn relative_monitor_side(primary_left: i32, primary_right: i32, sec_left: i32, sec_right: i32) -> RelativeSide {
    let p_cx = (primary_left as i64 + primary_right as i64) / 2;
    let s_cx = (sec_left as i64 + sec_right as i64) / 2;
    if s_cx < p_cx {
        RelativeSide::Left
    } else {
        RelativeSide::Right
    }
}

/// Computes the target `(x, y, w, h)` when teleporting a window of `(src_w, src_h)` onto `dst_work`
/// (`left, top, right, bottom`), clamping safely so oversized windows fit on smaller monitors.
pub fn compute_teleported_bounds(
    src_w: i32,
    src_h: i32,
    dst_left: i32,
    dst_top: i32,
    dst_right: i32,
    dst_bottom: i32,
) -> (i32, i32, i32, i32) {
    let dw = (dst_right - dst_left).max(320);
    let dh = (dst_bottom - dst_top).max(240);
    let max_w = (dw - 48).max(320);
    let max_h = (dh - 48).max(240);
    let w = src_w.clamp(320, max_w);
    let h = src_h.clamp(240, max_h);
    let x = dst_left + (dw - w) / 2;
    let y = dst_top + (dh - h) / 2;
    (x, y, w, h)
}

pub const DOCK_ITEM_WIDTH_DIP: f32 = 136.0;
pub const DOCK_ITEM_GAP_DIP: f32 = 8.0;
pub const DOCK_PAD_X_DIP: f32 = 12.0;
pub const DOCK_HEIGHT_DIP: f32 = 48.0;


pub const COMPACT_DOCK_ITEM_WIDTH_DIP: f32 = 58.0;
pub const COMPACT_DOCK_ITEM_GAP_DIP: f32 = 6.0;
pub const COMPACT_DOCK_HEIGHT_DIP: f32 = 56.0;

pub fn compute_dock_width_dip_styled(item_count: usize, max_width_dip: f32, compact: bool) -> f32 {
    let count = item_count.max(1) as f32;
    let item_w = if compact { COMPACT_DOCK_ITEM_WIDTH_DIP } else { DOCK_ITEM_WIDTH_DIP };
    let gap = if compact { COMPACT_DOCK_ITEM_GAP_DIP } else { DOCK_ITEM_GAP_DIP };
    let ideal = DOCK_PAD_X_DIP * 2.0 + count * item_w + (count - 1.0).max(0.0) * gap;
    let min_w = if compact { 92.0 } else { 160.0 };
    ideal.min(max_width_dip).max(min_w)
}

/// Computes the exact live Dock pill width from per-slot `presence` values (`0.0..=1.0`),
/// using the continuous `seen_p.min(1.0) * p` gap law so expanding or collapsing a merged
/// group at ANY index (including index 0) grows/shrinks in 100% lockstep with the icons
/// and keeps the expanded group's screen center locked to the original merged icon's X.
pub fn compute_dock_live_width_dip(presences: &[f32], max_width_dip: f32, compact: bool) -> f32 {
    let item_w = if compact { COMPACT_DOCK_ITEM_WIDTH_DIP } else { DOCK_ITEM_WIDTH_DIP };
    let gap = if compact { COMPACT_DOCK_ITEM_GAP_DIP } else { DOCK_ITEM_GAP_DIP };
    let min_w = if compact { 92.0 } else { 160.0 };
    let sum_p: f32 = presences.iter().map(|&p| p.clamp(0.0, 1.0)).sum::<f32>().max(0.05);
    let total_gaps = (sum_p - 1.0).max(0.0) * gap;
    let ideal = DOCK_PAD_X_DIP * 2.0 + sum_p * item_w + total_gaps;
    ideal.min(max_width_dip).max(min_w)
}

/// Computes `(slot_left_dip, slot_width_dip)` inside a canvas of width `canvas_width_dip`
/// whose centered pill has width `pill_width_dip`. Uses symmetric half-gaps (`0.5 * gap * p`)
/// on both sides of each slot so expanding/collapsing ANY group (including index 0) is
/// 100% linear in `t` and keeps the group's screen center locked to the original icon's X.
pub fn compute_dock_slot_rects_dip(
    presences: &[f32],
    canvas_width_dip: f32,
    pill_width_dip: f32,
    compact: bool,
) -> Vec<(f32, f32)> {
    let item_w = if compact { COMPACT_DOCK_ITEM_WIDTH_DIP } else { DOCK_ITEM_WIDTH_DIP };
    let gap = if compact { COMPACT_DOCK_ITEM_GAP_DIP } else { DOCK_ITEM_GAP_DIP };
    let w = pill_width_dip.clamp(80.0, canvas_width_dip);
    let ox = (canvas_width_dip - w) * 0.5;
    let sum_p: f32 = presences.iter().map(|&p| p.clamp(0.0, 1.0)).sum::<f32>().max(0.05);
    let inner_w = (w - DOCK_PAD_X_DIP * 2.0).max(1.0);
    let total_gaps = (sum_p - 1.0).max(0.0) * gap;
    let max_unit = ((inner_w - total_gaps) / sum_p).max(24.0);
    let unit_slot_w = item_w.min(max_unit);
    let used_w = sum_p * unit_slot_w + total_gaps;
    let edge_trim = 0.5 * gap * sum_p.min(1.0);
    let mut cursor_x = ox + DOCK_PAD_X_DIP + ((inner_w - used_w) * 0.5).max(0.0) - edge_trim;
    let mut out = Vec::with_capacity(presences.len());
    for &raw_p in presences {
        let p = raw_p.clamp(0.0, 1.0);
        let half_g = 0.5 * gap * p;
        cursor_x += half_g;
        let sw = unit_slot_w * p;
        out.push((cursor_x, sw));
        cursor_x += sw + half_g;
    }
    out
}

/// Hit-tests `x_dip` against the exact live rendered slot positions (accounting for pill
/// centering `ox` and animated `presence` widths).
pub fn hit_test_dock_live_slots(
    x_dip: f32,
    presences: &[f32],
    canvas_width_dip: f32,
    pill_width_dip: f32,
    compact: bool,
) -> Option<usize> {
    let rects = compute_dock_slot_rects_dip(presences, canvas_width_dip, pill_width_dip, compact);
    for (i, &(left, sw)) in rects.iter().enumerate() {
        if sw >= 6.0 && x_dip >= left && x_dip <= left + sw {
            return Some(i);
        }
    }
    None
}


pub const DETAILED_MIN_CARD_WIDTH_DIP: f32 = 76.0;
pub const DETAILED_MAX_CARD_WIDTH_DIP: f32 = 148.0;

/// Computes how many `DetailedPill` cards fit within `max_width_dip` before overflowing.
pub fn max_detailed_items_for_width(max_width_dip: f32) -> usize {
    let usable = (max_width_dip - DOCK_PAD_X_DIP * 2.0).max(DETAILED_MIN_CARD_WIDTH_DIP);
    ((usable + DOCK_ITEM_GAP_DIP) / (DETAILED_MIN_CARD_WIDTH_DIP + DOCK_ITEM_GAP_DIP))
        .floor()
        .max(1.0) as usize
}

pub fn dock_height_dip_styled(compact: bool) -> f32 {
    if compact { COMPACT_DOCK_HEIGHT_DIP } else { DOCK_HEIGHT_DIP }
}

pub fn hit_test_dock_item_styled(
    x_dip: f32,
    item_count: usize,
    dock_width_dip: f32,
    compact: bool,
) -> Option<usize> {
    if item_count == 0 || x_dip < DOCK_PAD_X_DIP || x_dip > dock_width_dip - DOCK_PAD_X_DIP {
        return None;
    }
    let gap = if compact { COMPACT_DOCK_ITEM_GAP_DIP } else { DOCK_ITEM_GAP_DIP };
    let inner_w = (dock_width_dip - DOCK_PAD_X_DIP * 2.0).max(1.0);
    let total_gaps = (item_count.saturating_sub(1) as f32) * gap;
    let slot_w = ((inner_w - total_gaps) / (item_count as f32)).max(24.0);
    let rel_x = x_dip - DOCK_PAD_X_DIP;
    let stride = slot_w + gap;
    let idx = (rel_x / stride).floor() as usize;
    if idx < item_count && (rel_x - (idx as f32) * stride) <= slot_w {
        Some(idx)
    } else {
        None
    }
}

/// Computes the target `(x, y, w, h)` for free-drop repositioning anywhere on screen,
/// keeping `(win_w, win_h)` strictly unchanged while clamping so the title bar remains reachable.
pub fn compute_free_drop_rect(
    cursor_x: i32,
    cursor_y: i32,
    win_w: i32,
    win_h: i32,
    mon_left: i32,
    mon_top: i32,
    mon_right: i32,
    mon_bottom: i32,
) -> (i32, i32, i32, i32) {
    let w = win_w.max(200);
    let h = win_h.max(140);
    let desired_x = cursor_x - w / 2;
    let desired_y = cursor_y - h / 2;
    let min_x = mon_left - w + 120;
    let max_x = mon_right - 120;
    let min_y = mon_top;
    let max_y = (mon_bottom - 64).max(min_y);
    (desired_x.clamp(min_x, max_x), desired_y.clamp(min_y, max_y), w, h)
}

/// Computes `(x, y)` on `sec_bounds` where the Primary Dock emerges when long-pressing
/// on a secondary monitor's Dock, matching the physical side of the primary monitor.

/// Computes `(x, final_y, hidden_y)` for the secondary-monitor emerged Primary Dock:
/// Positioned beside the secondary monitor's centered Local Dock (16px gap on the physical
/// side of the primary monitor), sliding UP from below the bottom edge of the secondary monitor
/// and sliding BACK DOWN on dismiss ("从哪儿来回哪儿去").
pub fn compute_secondary_bottom_emerged_pos(
    primary_left: i32,
    primary_right: i32,
    sec_left: i32,
    sec_right: i32,
    sec_bottom: i32,
    local_sec_dock_left: i32,
    local_sec_dock_right: i32,
    local_sec_dock_top: i32,
    dock_w_px: i32,
    gap_px: i32,
) -> (i32, i32, i32) {
    let sec_side = relative_monitor_side(primary_left, primary_right, sec_left, sec_right);
    let margin = 12;
    let x = match sec_side {
        // Secondary is right of primary -> primary dock sits to the LEFT of secondary local dock
        RelativeSide::Right => (local_sec_dock_left - gap_px - dock_w_px).max(sec_left + margin),
        // Secondary is left of primary -> primary dock sits to the RIGHT of secondary local dock
        RelativeSide::Left => (local_sec_dock_right + gap_px).min((sec_right - dock_w_px - margin).max(sec_left + margin)),
    };
    let final_y = local_sec_dock_top;
    let hidden_y = sec_bottom + 14;
    (x, final_y, hidden_y)
}

pub fn compute_edge_emerged_dock_pos(
    primary_left: i32,
    primary_right: i32,
    sec_left: i32,
    sec_top: i32,
    sec_right: i32,
    sec_bottom: i32,
    dock_w_px: i32,
    dock_h_px: i32,
) -> (i32, i32) {
    let sec_side = relative_monitor_side(primary_left, primary_right, sec_left, sec_right);
    let margin = 12;
    let x = match sec_side {
        // Secondary monitor is on the right -> primary monitor is to its left -> emerge from left edge
        RelativeSide::Right => sec_left + margin,
        // Secondary monitor is on the left -> primary monitor is to its right -> emerge from right edge
        RelativeSide::Left => (sec_right - dock_w_px - margin).max(sec_left + margin),
    };
    let y = (sec_bottom - dock_h_px - 88).max(sec_top + 16);
    (x, y)
}

pub fn compute_dock_width_dip(item_count: usize, max_width_dip: f32) -> f32 {
    let count = item_count.max(1) as f32;
    let ideal = DOCK_PAD_X_DIP * 2.0
        + count * DOCK_ITEM_WIDTH_DIP
        + (count - 1.0).max(0.0) * DOCK_ITEM_GAP_DIP;
    ideal.min(max_width_dip).max(160.0)
}

/// Returns the hovered/clicked item index for a cursor X position (in DIPs) inside the Dock.
pub fn hit_test_dock_item(x_dip: f32, item_count: usize, dock_width_dip: f32) -> Option<usize> {
    if item_count == 0 || x_dip < DOCK_PAD_X_DIP || x_dip > dock_width_dip - DOCK_PAD_X_DIP {
        return None;
    }
    let inner_w = (dock_width_dip - DOCK_PAD_X_DIP * 2.0).max(1.0);
    let total_gaps = (item_count.saturating_sub(1) as f32) * DOCK_ITEM_GAP_DIP;
    let slot_w = ((inner_w - total_gaps) / (item_count as f32)).max(24.0);
    let rel_x = x_dip - DOCK_PAD_X_DIP;
    let stride = slot_w + DOCK_ITEM_GAP_DIP;
    let idx = (rel_x / stride).floor() as usize;
    if idx < item_count && (rel_x - (idx as f32) * stride) <= slot_w {
        Some(idx)
    } else {
        None
    }
}

#[cfg(windows)]
mod win_impl {
    use super::*;
    use windows::core::{w, Interface};
    use windows::Win32::Foundation::{D2DERR_RECREATE_TARGET, HANDLE, HWND};
    use windows::Win32::Graphics::Direct2D::Common::{
        D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED,
        D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN,
        D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT, D2D_RECT_F, D2D_SIZE_U,
    };
    use windows::Win32::Graphics::Direct2D::{
        D2D1CreateFactory, ID2D1Bitmap1, ID2D1Device, ID2D1DeviceContext, ID2D1Factory1, ID2D1Geometry, ID2D1RenderTarget,
        ID2D1RadialGradientBrush, ID2D1SolidColorBrush, D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_TARGET,
        D2D1_BITMAP_PROPERTIES1, D2D1_DEVICE_CONTEXT_OPTIONS_NONE, D2D1_DRAW_TEXT_OPTIONS_CLIP,
        ID2D1StrokeStyle, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_ARC_SEGMENT,
        D2D1_ARC_SIZE_LARGE, D2D1_ARC_SIZE_SMALL, D2D1_CAP_STYLE_ROUND, D2D1_ELLIPSE,
        D2D1_EXTEND_MODE_CLAMP, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_GAMMA_2_2,
        D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_LAYER_OPTIONS1_NONE,
        D2D1_LAYER_PARAMETERS1, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
        D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES, D2D1_ROUNDED_RECT,
        D2D1_STROKE_STYLE_PROPERTIES1, D2D1_SWEEP_DIRECTION_CLOCKWISE,
        D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
    };
    use windows::Win32::Graphics::Direct3D::{
        D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1,
    };
    use windows::Win32::Graphics::Direct3D11::{
        D3D11CreateDevice, ID3D11Device, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION,
    };
    use windows::Win32::Graphics::DirectComposition::{
        DCompositionBoostCompositorClock, DCompositionCreateDevice,
        DCompositionWaitForCompositorClock, IDCompositionDevice, IDCompositionTarget,
        IDCompositionVisual,
    };
    use windows::Win32::Graphics::DirectWrite::{
        DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
        DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_MEDIUM,
        DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL,
        DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER,
        DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
        DWRITE_WORD_WRAPPING_NO_WRAP, DWRITE_WORD_WRAPPING_WRAP,
    };
    use windows::Win32::Graphics::Dxgi::Common::{
        DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
    };
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory2, IDXGIDevice, IDXGIFactory2, IDXGISurface, IDXGISwapChain1,
        DXGI_CREATE_FACTORY_FLAGS, DXGI_ERROR_DEVICE_HUNG, DXGI_ERROR_DEVICE_REMOVED,
        DXGI_ERROR_DEVICE_RESET, DXGI_ERROR_DRIVER_INTERNAL_ERROR, DXGI_PRESENT, DXGI_PRESENT_PARAMETERS,
        DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
        DXGI_USAGE_RENDER_TARGET_OUTPUT,
    };


    /// Device-independent typography resources (created once per process).
    struct TypographyResources {
        _dwrite_factory: IDWriteFactory,
        title_format: IDWriteTextFormat,
        clock_format: IDWriteTextFormat,
        #[allow(dead_code)]
        meta_format: IDWriteTextFormat,
        dock_format: IDWriteTextFormat,
        desktop_label_format: IDWriteTextFormat,
        jump_letter_format: IDWriteTextFormat,
        radial_title_format: IDWriteTextFormat,
    }

    impl TypographyResources {
        fn new() -> Result<Self, GpuError> {
            unsafe {
                let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)
                    .map_err(|e| GpuError::HResult(e.code().0 as u32))?;

                let title_format = factory
                    .CreateTextFormat(
                        w!("Microsoft YaHei UI"),
                        None,
                        DWRITE_FONT_WEIGHT_MEDIUM,
                        DWRITE_FONT_STYLE_NORMAL,
                        DWRITE_FONT_STRETCH_NORMAL,
                        13.5,
                        w!("zh-CN"),
                    )
                    .map_err(|e| GpuError::HResult(e.code().0 as u32))?;
                let _ = title_format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
                let _ = title_format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
                let _ = title_format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);

                let clock_format = factory
                    .CreateTextFormat(
                        w!("Segoe UI Variable"),
                        None,
                        DWRITE_FONT_WEIGHT_SEMI_BOLD,
                        DWRITE_FONT_STYLE_NORMAL,
                        DWRITE_FONT_STRETCH_NORMAL,
                        14.0,
                        w!("en-US"),
                    )
                    .map_err(|e| GpuError::HResult(e.code().0 as u32))?;
                let _ = clock_format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING);
                let _ = clock_format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
                let _ = clock_format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);

                let meta_format = factory
                    .CreateTextFormat(
                        w!("Segoe UI"),
                        None,
                        DWRITE_FONT_WEIGHT_MEDIUM,
                        DWRITE_FONT_STYLE_NORMAL,
                        DWRITE_FONT_STRETCH_NORMAL,
                        12.0,
                        w!("en-US"),
                    )
                    .map_err(|e| GpuError::HResult(e.code().0 as u32))?;
                let _ = meta_format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING);
                let _ = meta_format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
                let _ = meta_format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);

                let dock_format = factory
                    .CreateTextFormat(
                        w!("Microsoft YaHei UI"),
                        None,
                        DWRITE_FONT_WEIGHT_MEDIUM,
                        DWRITE_FONT_STYLE_NORMAL,
                        DWRITE_FONT_STRETCH_NORMAL,
                        12.5,
                        w!("zh-CN"),
                    )
                    .map_err(|e| GpuError::HResult(e.code().0 as u32))?;
                let _ = dock_format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
                let _ = dock_format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
                let _ = dock_format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);

                let desktop_label_format = factory
                    .CreateTextFormat(
                        w!("Microsoft YaHei UI"),
                        None,
                        DWRITE_FONT_WEIGHT_MEDIUM,
                        DWRITE_FONT_STYLE_NORMAL,
                        DWRITE_FONT_STRETCH_NORMAL,
                        12.0,
                        w!("zh-CN"),
                    )
                    .map_err(|e| GpuError::HResult(e.code().0 as u32))?;
                let _ = desktop_label_format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
                let _ = desktop_label_format.SetParagraphAlignment(windows::Win32::Graphics::DirectWrite::DWRITE_PARAGRAPH_ALIGNMENT_NEAR);
                let _ = desktop_label_format.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
                if let Ok(ellipsis) = factory.CreateEllipsisTrimmingSign(&desktop_label_format) {
                    let trim = windows::Win32::Graphics::DirectWrite::DWRITE_TRIMMING {
                        granularity: windows::Win32::Graphics::DirectWrite::DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                        delimiter: 0,
                        delimiterCount: 0,
                    };
                    let _ = desktop_label_format.SetTrimming(&trim, Some(&ellipsis));
                }

                let jump_letter_format = factory
                    .CreateTextFormat(
                        w!("Segoe UI Variable"),
                        None,
                        DWRITE_FONT_WEIGHT_SEMI_BOLD,
                        DWRITE_FONT_STYLE_NORMAL,
                        DWRITE_FONT_STRETCH_NORMAL,
                        20.0,
                        w!("zh-CN"),
                    )
                    .map_err(|e| GpuError::HResult(e.code().0 as u32))?;
                let _ = jump_letter_format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
                let _ = jump_letter_format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
                let _ = jump_letter_format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);

                let radial_title_format = factory
                    .CreateTextFormat(
                        w!("Microsoft YaHei UI"),
                        None,
                        DWRITE_FONT_WEIGHT_SEMI_BOLD,
                        DWRITE_FONT_STYLE_NORMAL,
                        DWRITE_FONT_STRETCH_NORMAL,
                        13.0,
                        w!("zh-CN"),
                    )
                    .map_err(|e| GpuError::HResult(e.code().0 as u32))?;
                let _ = radial_title_format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
                let _ = radial_title_format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
                let _ = radial_title_format.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);

                Ok(Self {
                    _dwrite_factory: factory,
                    title_format,
                    clock_format,
                    meta_format,
                    dock_format,
                    desktop_label_format,
                    jump_letter_format,
                    radial_title_format,
                })
            }
        }
    }

    struct SharedDeviceResources {
        d3d_device: ID3D11Device,
        dxgi_factory: IDXGIFactory2,
        d2d_factory: ID2D1Factory1,
        _d2d_device: ID2D1Device,
        d2d_context: ID2D1DeviceContext,
        dcomp_device: IDCompositionDevice,
        round_stroke: ID2D1StrokeStyle,
        panel_bg_brush: ID2D1SolidColorBrush,
        text_brush: ID2D1SolidColorBrush,
        muted_brush: ID2D1SolidColorBrush,
        accent_brush: ID2D1SolidColorBrush,
        border_brush: ID2D1SolidColorBrush,
        pill_bg_brush: ID2D1SolidColorBrush,
        pill_active_brush: ID2D1SolidColorBrush,
        pill_hover_brush: ID2D1SolidColorBrush,
        reveal_fill_brush: Option<ID2D1RadialGradientBrush>,
        reveal_border_brush: Option<ID2D1RadialGradientBrush>,
    }

    impl SharedDeviceResources {
        fn new() -> Result<Self, GpuError> {
            unsafe {
                let feature_levels = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0];
                let mut d3d_device = None;
                D3D11CreateDevice(
                    None,
                    D3D_DRIVER_TYPE_HARDWARE,
                    windows::Win32::Foundation::HMODULE::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    Some(&feature_levels),
                    D3D11_SDK_VERSION,
                    Some(&mut d3d_device),
                    None,
                    None,
                )
                .map_err(|e| GpuError::HResult(e.code().0 as u32))?;
                let d3d_device = d3d_device.ok_or(GpuError::HResult(0x8000_4005))?;

                let dxgi_device: IDXGIDevice = d3d_device
                    .cast()
                    .map_err(|e| GpuError::HResult(e.code().0 as u32))?;
                let dxgi_factory: IDXGIFactory2 =
                    CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))
                        .map_err(|e| GpuError::HResult(e.code().0 as u32))?;

                let d2d_factory: ID2D1Factory1 =
                    D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)
                        .map_err(|e| GpuError::HResult(e.code().0 as u32))?;
                let d2d_device = d2d_factory
                    .CreateDevice(&dxgi_device)
                    .map_err(|e| GpuError::HResult(e.code().0 as u32))?;
                let d2d_context = d2d_device
                    .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)
                    .map_err(|e| GpuError::HResult(e.code().0 as u32))?;
                d2d_context.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);

                let dcomp_device: IDCompositionDevice = DCompositionCreateDevice(&dxgi_device)
                    .map_err(|e| GpuError::HResult(e.code().0 as u32))?;

                let brush = |r, g, b, a| -> Result<ID2D1SolidColorBrush, GpuError> {
                    d2d_context
                        .CreateSolidColorBrush(&D2D1_COLOR_F { r, g, b, a }, None)
                        .map_err(|e| GpuError::HResult(e.code().0 as u32))
                };

                let stroke_props = D2D1_STROKE_STYLE_PROPERTIES1 {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    ..Default::default()
                };
                let round_stroke: ID2D1StrokeStyle = d2d_factory
                    .CreateStrokeStyle(&stroke_props, None)
                    .map_err(|e| GpuError::HResult(e.code().0 as u32))?
                    .into();

                // Pure neutral obsidian graphite palette (zero blue cast anywhere in shell!)
                let panel_bg_brush = brush(0.095, 0.095, 0.102, 0.88)?;
                let text_brush = brush(0.95, 0.95, 0.96, super::DesignTokens::TEXT_PRIMARY_ALPHA)?;
                let muted_brush = brush(0.95, 0.95, 0.96, super::DesignTokens::TEXT_SECONDARY_ALPHA)?;
                let accent_brush = brush(0.95, 0.95, 0.97, 0.90)?;
                let border_brush = brush(1.0, 1.0, 1.0, 0.11)?;
                let pill_bg_brush = brush(1.0, 1.0, 1.0, 0.065)?;
                let pill_active_brush = brush(1.0, 1.0, 1.0, 0.20)?;
                let pill_hover_brush = brush(1.0, 1.0, 1.0, 0.17)?;

                let reveal_fill_brush = {
                        let zero = D2D1_ELLIPSE::default().point;
                        let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                            center: zero,
                            gradientOriginOffset: zero,
                            radiusX: 120.0,
                            radiusY: 120.0,
                        };
                        let stops = [
                            D2D1_GRADIENT_STOP {
                                position: 0.0,
                                color: D2D1_COLOR_F { r: 0.86, g: 0.94, b: 1.0, a: 1.0 },
                            },
                            D2D1_GRADIENT_STOP {
                                position: 0.65,
                                color: D2D1_COLOR_F { r: 0.80, g: 0.90, b: 1.0, a: 0.25 },
                            },
                            D2D1_GRADIENT_STOP {
                                position: 1.0,
                                color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.0 },
                            },
                        ];
                        ID2D1RenderTarget::CreateGradientStopCollection(&d2d_context, &stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
                            .ok()
                            .and_then(|sc| d2d_context.CreateRadialGradientBrush(&props, None, &sc).ok())
                    };
                let reveal_border_brush = {
                        let zero = D2D1_ELLIPSE::default().point;
                        let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                            center: zero,
                            gradientOriginOffset: zero,
                            radiusX: 120.0,
                            radiusY: 120.0,
                        };
                        let stops = [
                            D2D1_GRADIENT_STOP {
                                position: 0.0,
                                color: D2D1_COLOR_F { r: 0.88, g: 0.96, b: 1.0, a: 1.0 },
                            },
                            D2D1_GRADIENT_STOP {
                                position: 0.72,
                                color: D2D1_COLOR_F { r: 0.72, g: 0.86, b: 1.0, a: 0.28 },
                            },
                            D2D1_GRADIENT_STOP {
                                position: 1.0,
                                color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.0 },
                            },
                        ];
                        ID2D1RenderTarget::CreateGradientStopCollection(&d2d_context, &stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
                            .ok()
                            .and_then(|sc| d2d_context.CreateRadialGradientBrush(&props, None, &sc).ok())
                    };

                Ok(Self {
                    d3d_device,
                    dxgi_factory,
                    d2d_factory,
                    _d2d_device: d2d_device,
                    d2d_context,
                    dcomp_device,
                    round_stroke,
                    panel_bg_brush,
                    text_brush,
                    muted_brush,
                    accent_brush,
                    border_brush,
                    pill_bg_brush,
                    pill_active_brush,
                    pill_hover_brush,
                    reveal_fill_brush,
                    reveal_border_brush,
                })
            }
        }

        fn device_removed_reason(&self) -> u32 {
            unsafe {
                match self.d3d_device.GetDeviceRemovedReason() {
                    Ok(()) => 0,
                    Err(e) => e.code().0 as u32,
                }
            }
        }

        fn map_present_error(&self, hr: i32) -> GpuError {
            if hr == D2DERR_RECREATE_TARGET.0 {
                return GpuError::RecreateTarget;
            }
            if hr == DXGI_ERROR_DEVICE_REMOVED.0
                || hr == DXGI_ERROR_DEVICE_RESET.0
                || hr == DXGI_ERROR_DEVICE_HUNG.0
                || hr == DXGI_ERROR_DRIVER_INTERNAL_ERROR.0
            {
                return GpuError::DeviceLost {
                    reason: self.device_removed_reason(),
                };
            }
            GpuError::HResult(hr as u32)
        }
    }

    /// Lightweight per-window SwapChain + DirectComposition visual bound to `SharedGpuEngine`.
    pub struct WindowSurface {
        pub hwnd: HWND,
        pub width_px: u32,
        pub height_px: u32,
        pub dpi: f32,
        swap_chain: IDXGISwapChain1,
        _target: Option<IDCompositionTarget>,
        _visual: IDCompositionVisual,
        target_bitmap: ID2D1Bitmap1,
        dirty_ring: std::cell::RefCell<[Option<(i32, i32, i32, i32)>; 3]>,
        full_frames_needed: std::cell::Cell<u8>,
    }

    /// Process-wide single GPU engine shared across all monitor topbars and the bottom Dock.
    pub struct SharedGpuEngine {
        typo: TypographyResources,
        dev: SharedDeviceResources,
        icon_cache: std::cell::RefCell<std::collections::HashMap<u64, ID2D1Bitmap1>>,
        icon_order: std::cell::RefCell<std::collections::VecDeque<u64>>,
        icon_pixels: std::cell::RefCell<std::collections::HashMap<u64, (u32, u32, Vec<u8>)>>,
        backdrop_bitmap: std::cell::RefCell<Option<ID2D1Bitmap1>>,
        light_theme: std::cell::Cell<bool>,
        motion_level: std::cell::Cell<u8>,
        active_ripple: std::cell::Cell<Option<((f32, f32), f32)>>,
        open_from_bottom: std::cell::Cell<bool>,
        show_back_arrow: std::cell::Cell<bool>,
    }

    impl SharedGpuEngine {
        pub fn new() -> Result<Self, GpuError> {
            let typo = TypographyResources::new()?;
            let dev = SharedDeviceResources::new()?;
            Ok(Self {
                typo,
                dev,
                icon_cache: std::cell::RefCell::new(std::collections::HashMap::new()),
                icon_order: std::cell::RefCell::new(std::collections::VecDeque::new()),
                icon_pixels: std::cell::RefCell::new(std::collections::HashMap::new()),
                backdrop_bitmap: std::cell::RefCell::new(None),
                light_theme: std::cell::Cell::new(false),
                motion_level: std::cell::Cell::new(2),
                active_ripple: std::cell::Cell::new(None),
                open_from_bottom: std::cell::Cell::new(false),
                show_back_arrow: std::cell::Cell::new(false),
            })
        }

        pub fn check_device_state(&self) -> Result<bool, GpuError> {
            unsafe {
                self.dev
                    .dcomp_device
                    .CheckDeviceState()
                    .map(|b| b.as_bool())
                    .map_err(|e| GpuError::HResult(e.code().0 as u32))
            }
        }

        pub fn is_factory_current(&self) -> bool {
            unsafe { self.dev.dxgi_factory.IsCurrent().as_bool() }
        }

        /// Rebuilds the shared GPU device in place on `DeviceLost` / `RecreateTarget`.
        /// Callers must recreate their `WindowSurface`s afterward.
        pub fn recreate_device(&mut self) -> Result<(), GpuError> {
            self.dev = SharedDeviceResources::new()?;
            // Drop stale ID2D1Bitmap1 handles bound to the old D2D1DeviceContext
            // and re-upload every cached icon from CPU backing memory immediately.
            self.icon_cache.borrow_mut().clear();
            *self.backdrop_bitmap.borrow_mut() = None;
            let snapshot: Vec<(u64, u32, u32, Vec<u8>)> = self
                .icon_pixels
                .borrow()
                .iter()
                .map(|(&k, (w, h, px))| (k, *w, *h, px.clone()))
                .collect();
            for (k, w, h, px) in snapshot {
                let _ = self.upload_icon_bitmap_only(k, w, h, &px);
            }
            if self.light_theme.get() {
                self.set_light_theme(true);
            }
            Ok(())
        }

        /// Creates a lightweight SwapChain + DComp target on the shared GPU device.
        pub fn create_surface(
            &self,
            hwnd: HWND,
            width_px: u32,
            height_px: u32,
            dpi: f32,
        ) -> Result<WindowSurface, GpuError> {
            unsafe {
                let desc = DXGI_SWAP_CHAIN_DESC1 {
                    Width: width_px.max(1),
                    Height: height_px.max(1),
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    Stereo: false.into(),
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                    BufferCount: 3,
                    Scaling: DXGI_SCALING_STRETCH,
                    SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                    AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                    Flags: 0,
                };

                let swap_chain = self
                    .dev
                    .dxgi_factory
                    .CreateSwapChainForComposition(&self.dev.d3d_device, &desc, None)
                    .map_err(|e| GpuError::HResult(e.code().0 as u32))?;

                let target = self
                    .dev
                    .dcomp_device
                    .CreateTargetForHwnd(hwnd, true)
                    .map_err(|e| GpuError::HResult(e.code().0 as u32))?;
                let visual = self
                    .dev
                    .dcomp_device
                    .CreateVisual()
                    .map_err(|e| GpuError::HResult(e.code().0 as u32))?;
                visual
                    .SetContent(&swap_chain)
                    .map_err(|e| GpuError::HResult(e.code().0 as u32))?;
                target
                    .SetRoot(&visual)
                    .map_err(|e| GpuError::HResult(e.code().0 as u32))?;

                let surface: IDXGISurface = swap_chain
                    .GetBuffer(0)
                    .map_err(|e| GpuError::HResult(e.code().0 as u32))?;
                let bmp_props = D2D1_BITMAP_PROPERTIES1 {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: dpi,
                    dpiY: dpi,
                    bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                    colorContext: std::mem::ManuallyDrop::new(None),
                };
                let target_bitmap = self
                    .dev
                    .d2d_context
                    .CreateBitmapFromDxgiSurface(&surface, Some(&bmp_props))
                    .map_err(|e| GpuError::HResult(e.code().0 as u32))?;

                self.dev
                    .dcomp_device
                    .Commit()
                    .map_err(|e| self.dev.map_present_error(e.code().0))?;

                Ok(WindowSurface {
                    hwnd,
                    width_px: width_px.max(1),
                    height_px: height_px.max(1),
                    dpi: dpi.max(96.0),
                    swap_chain,
                    _target: Some(target),
                    _visual: visual,
                    target_bitmap,
                    dirty_ring: std::cell::RefCell::new([None, None, None]),
                    full_frames_needed: std::cell::Cell::new(3),
                })
            }
        }


        /// Rebuilds an existing `WindowSurface` on the newly recreated GPU device.
        /// Explicitly drops the old `IDCompositionTarget` BEFORE calling `CreateTargetForHwnd`
        /// so DirectComposition never fails with `E_ACCESSDENIED`.
        pub fn recreate_surface_in_place(
            &self,
            surface: &mut WindowSurface,
            dpi: f32,
        ) -> Result<(), GpuError> {
            let hwnd = surface.hwnd;
            let w = surface.width_px.max(1);
            let h = surface.height_px.max(1);
            // Release previous DComp target bound to `hwnd` before creating a new target.
            surface._target = None;
            let rebuilt = self.create_surface(hwnd, w, h, dpi.max(96.0))?;
            *surface = rebuilt;
            Ok(())
        }

        /// Atomically resizes an existing `WindowSurface` by replacing its composition SwapChain
        /// on the existing `IDCompositionVisual` without calling `CreateTargetForHwnd` again
        /// (which fails with `E_ACCESSDENIED` while the previous `IDCompositionTarget` is alive).
        pub fn resize_surface(
            &self,
            surface: &mut WindowSurface,
            width_px: u32,
            height_px: u32,
            dpi: f32,
        ) -> Result<(), GpuError> {
            let w = width_px.max(1);
            let h = height_px.max(1);
            let dpi = dpi.max(96.0);
            unsafe {
                let desc = DXGI_SWAP_CHAIN_DESC1 {
                    Width: w,
                    Height: h,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    Stereo: false.into(),
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                    BufferCount: 3,
                    Scaling: DXGI_SCALING_STRETCH,
                    SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                    AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                    Flags: 0,
                };

                let new_swap_chain = self
                    .dev
                    .dxgi_factory
                    .CreateSwapChainForComposition(&self.dev.d3d_device, &desc, None)
                    .map_err(|e| GpuError::HResult(e.code().0 as u32))?;

                let dxgi_surface: IDXGISurface = new_swap_chain
                    .GetBuffer(0)
                    .map_err(|e| GpuError::HResult(e.code().0 as u32))?;
                let bmp_props = D2D1_BITMAP_PROPERTIES1 {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: dpi,
                    dpiY: dpi,
                    bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                    colorContext: std::mem::ManuallyDrop::new(None),
                };
                let new_bitmap = self
                    .dev
                    .d2d_context
                    .CreateBitmapFromDxgiSurface(&dxgi_surface, Some(&bmp_props))
                    .map_err(|e| GpuError::HResult(e.code().0 as u32))?;

                surface
                    ._visual
                    .SetContent(&new_swap_chain)
                    .map_err(|e| GpuError::HResult(e.code().0 as u32))?;
                self.dev
                    .dcomp_device
                    .Commit()
                    .map_err(|e| self.dev.map_present_error(e.code().0))?;

                surface.swap_chain = new_swap_chain;
                surface.target_bitmap = new_bitmap;
                surface.width_px = w;
                surface.height_px = h;
                surface.dpi = dpi;
                *surface.dirty_ring.borrow_mut() = [None, None, None];
                surface.full_frames_needed.set(3);
                Ok(())
            }
        }


        /// Uploads a 32×32 premultiplied BGRA icon onto the shared Direct2D device (capped at 128 icons).
        pub fn upload_icon_bgra(&self, key: u64, width: u32, height: u32, bgra_premul: &[u8]) -> bool {
            if width == 0 || height == 0 || bgra_premul.len() < (width * height * 4) as usize {
                return false;
            }
            if self.icon_cache.borrow().contains_key(&key) {
                return true;
            }
            {
                let mut cache = self.icon_cache.borrow_mut();
                let mut order = self.icon_order.borrow_mut();
                let mut pixels = self.icon_pixels.borrow_mut();
                for evict_key in super::plan_icon_cache_evictions(cache.len(), &mut order, super::MAX_GPU_ICON_CACHE) {
                    cache.remove(&evict_key);
                    pixels.remove(&evict_key);
                }
            }
            if self.upload_icon_bitmap_only(key, width, height, bgra_premul) {
                self.icon_order.borrow_mut().push_back(key);
                self.icon_pixels
                    .borrow_mut()
                    .insert(key, (width, height, bgra_premul.to_vec()));
                return true;
            }
            false
        }

        fn upload_icon_bitmap_only(
            &self,
            key: u64,
            width: u32,
            height: u32,
            bgra_premul: &[u8],
        ) -> bool {
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                bitmapOptions: Default::default(),
                colorContext: std::mem::ManuallyDrop::new(None),
            };
            unsafe {
                if let Ok(bmp) = self.dev.d2d_context.CreateBitmap(
                    D2D_SIZE_U { width, height },
                    Some(bgra_premul.as_ptr() as *const std::ffi::c_void),
                    width * 4,
                    &props,
                ) {
                    self.icon_cache.borrow_mut().insert(key, bmp);
                    return true;
                }
            }
            false
        }

        /// Uploads or refreshes a captured window texture into the GPU bitmap cache
        /// (also stored in CPU backing pixels so GPU device resets restore it automatically).
        pub fn upload_window_tex_bgra(
            &self,
            key: u64,
            width: u32,
            height: u32,
            bgra_premul: &[u8],
        ) -> bool {
            if width == 0 || height == 0 || bgra_premul.len() != (width as usize * height as usize * 4) {
                return false;
            }
            let already = self.icon_cache.borrow().contains_key(&key);
            if !already {
                let mut cache = self.icon_cache.borrow_mut();
                let mut order = self.icon_order.borrow_mut();
                let mut pixels = self.icon_pixels.borrow_mut();
                for evict_key in super::plan_icon_cache_evictions(cache.len(), &mut order, super::MAX_GPU_ICON_CACHE) {
                    cache.remove(&evict_key);
                    pixels.remove(&evict_key);
                }
            }
            if self.upload_icon_bitmap_only(key, width, height, bgra_premul) {
                if !already {
                    self.icon_order.borrow_mut().push_back(key);
                }
                self.icon_pixels
                    .borrow_mut()
                    .insert(key, (width, height, bgra_premul.to_vec()));
                return true;
            }
            false
        }

        /// Hot-swaps dark obsidian vs high-contrast light frosted theme palette live on GPU
        /// by updating all D2D solid color brushes in-place (zero restart, 0ms latency).
        pub fn is_light_theme(&self) -> bool {
            self.light_theme.get()
        }

        pub fn set_motion_level(&self, level: u8) {
            self.motion_level.set(level.min(2));
        }

        /// Sets the active panel's click ripple `((x_dip, y_dip), progress 0..1)` so every
        /// universal button/row primitive automatically renders its ripple clipped strictly inside itself.
        pub fn set_active_ripple(&self, ripple: Option<((f32, f32), f32)>) {
            self.active_ripple.set(ripple);
        }

        /// Controls whether popup reveal clips grow UPWARD from the bottom bar (`true`) or DOWNWARD from the top bar (`false`).
        pub fn set_open_from_bottom(&self, from_bottom: bool) {
            self.open_from_bottom.set(from_bottom);
        }

        /// Controls whether secondary popups (Wi-Fi / Bluetooth / Volume) render a top-left `←` Back-to-Control-Center button.
        pub fn set_show_back_arrow(&self, show: bool) {
            self.show_back_arrow.set(show);
        }

        pub fn set_light_theme(&self, light: bool) {
            self.light_theme.set(light);
            unsafe {
                if light {
                    // High-contrast obsidian ink on pearl-white frosted glass (>14:1 contrast)
                    self.dev.panel_bg_brush.SetColor(&D2D1_COLOR_F { r: 0.93, g: 0.94, b: 0.96, a: 0.92 });
                    self.dev.text_brush.SetColor(&D2D1_COLOR_F { r: 0.08, g: 0.09, b: 0.11, a: 0.96 });
                    self.dev.muted_brush.SetColor(&D2D1_COLOR_F { r: 0.30, g: 0.33, b: 0.38, a: 0.90 });
                    self.dev.accent_brush.SetColor(&D2D1_COLOR_F { r: 0.12, g: 0.14, b: 0.18, a: 0.92 });
                    self.dev.border_brush.SetColor(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.16 });
                    self.dev.pill_bg_brush.SetColor(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.065 });
                    self.dev.pill_active_brush.SetColor(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.17 });
                    self.dev.pill_hover_brush.SetColor(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.12 });
                } else {
                    // Pure neutral obsidian graphite palette
                    self.dev.panel_bg_brush.SetColor(&D2D1_COLOR_F { r: 0.095, g: 0.095, b: 0.102, a: 0.88 });
                    self.dev.text_brush.SetColor(&D2D1_COLOR_F { r: 0.95, g: 0.95, b: 0.96, a: super::DesignTokens::TEXT_PRIMARY_ALPHA });
                    self.dev.muted_brush.SetColor(&D2D1_COLOR_F { r: 0.95, g: 0.95, b: 0.96, a: super::DesignTokens::TEXT_SECONDARY_ALPHA });
                    self.dev.accent_brush.SetColor(&D2D1_COLOR_F { r: 0.95, g: 0.95, b: 0.97, a: 0.90 });
                    self.dev.border_brush.SetColor(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.11 });
                    self.dev.pill_bg_brush.SetColor(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.065 });
                    self.dev.pill_active_brush.SetColor(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.20 });
                    self.dev.pill_hover_brush.SetColor(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.17 });
                }
            }
        }

        /// Uploads the captured desktop monitor bitmap for true Direct2D Gaussian-blurred backdrop rendering.
        pub fn upload_backdrop_bgra(&self, width: u32, height: u32, bgra_premul: &[u8]) -> bool {
            if width == 0 || height == 0 || bgra_premul.len() != (width as usize * height as usize * 4) {
                return false;
            }
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                bitmapOptions: Default::default(),
                colorContext: std::mem::ManuallyDrop::new(None),
            };
            unsafe {
                if let Ok(bmp) = self.dev.d2d_context.CreateBitmap(
                    D2D_SIZE_U { width, height },
                    Some(bgra_premul.as_ptr() as *const std::ffi::c_void),
                    width * 4,
                    &props,
                ) {
                    *self.backdrop_bitmap.borrow_mut() = Some(bmp);
                    return true;
                }
            }
            false
        }

        /// Queries the aspect-fitted `D2D_RECT_F` for a cached window texture inside `dest`
        /// (preserving exact aspect ratio, never stretching!).
        fn cached_bitmap_fit_rect(&self, key: Option<u64>, dest: &D2D_RECT_F) -> Option<D2D_RECT_F> {
            let k = key?;
            let cache = self.icon_cache.borrow();
            let bmp = cache.get(&k)?;
            let sz = unsafe { bmp.GetSize() };
            let (fl, ft, fr, fb) =
                super::fit_aspect_rect(dest.left, dest.top, dest.right, dest.bottom, sz.width, sz.height);
            Some(D2D_RECT_F { left: fl, top: ft, right: fr, bottom: fb })
        }

        /// Draws a cached bitmap with true hardware-accelerated 4x4 Direct2D 3D perspective transform,
        /// strictly preserving original aspect ratio (never stretching!).
        unsafe fn draw_cached_bitmap_3d(
            &self,
            key: Option<u64>,
            dest: &D2D_RECT_F,
            opacity: f32,
            angle_rad: f32,
        ) -> bool {
            let Some(k) = key else {
                return false;
            };
            let cache = self.icon_cache.borrow();
            let Some(bmp) = cache.get(&k) else {
                return false;
            };
            let op = opacity.clamp(0.0, 1.0);
            unsafe {
                let sz = bmp.GetSize();
                let (fl, ft, fr, fb) =
                    super::fit_aspect_rect(dest.left, dest.top, dest.right, dest.bottom, sz.width, sz.height);
                let fit_rc = D2D_RECT_F { left: fl, top: ft, right: fr, bottom: fb };
                if angle_rad.abs() < 0.004 {
                    self.dev.d2d_context.DrawBitmap(
                        bmp,
                        Some(&fit_rc),
                        op,
                        D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                        None,
                        None,
                    );
                } else {
                    // Mirrored pivot around the near (right) edge so rotating -56 deg -> 0 deg hinges smoothly around the viewer-side spine!
                    let pivot_x = fit_rc.right;
                    let cy = (fit_rc.top + fit_rc.bottom) * 0.5;
                    let mat = super::build_d2d_perspective_y_matrix(pivot_x, cy, angle_rad, 960.0);
                    // CRITICAL Direct2D rule: HIGH_QUALITY_CUBIC is forbidden when perspectiveTransform != NULL
                    // (causes EndDraw() E_INVALIDARG!). LINEAR is supported on all D3D11/D2D1 hardware.
                    self.dev.d2d_context.DrawBitmap(
                        bmp,
                        Some(&fit_rc),
                        op,
                        D2D1_INTERPOLATION_MODE_LINEAR,
                        None,
                        Some(mat.as_ptr() as *const _),
                    );
                }
            }
            true
        }

        unsafe fn draw_cached_icon(&self, key: Option<u64>, dest: &D2D_RECT_F, opacity: f32) -> bool {
            let Some(k) = key else {
                return false;
            };
            let cache = self.icon_cache.borrow();
            let Some(bmp) = cache.get(&k) else {
                return false;
            };
            unsafe {
                self.dev.d2d_context.DrawBitmap(
                    bmp,
                    Some(dest),
                    opacity.clamp(0.0, 1.0),
                    D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                    None,
                    None,
                );
            }
            true
        }

        /// Draws a multi-layer frosted obsidian glass panel with vertical luminance depth,
        /// subtle top specular sheen, dark outer shadow rim, and top-weighted bevel refraction border.
        unsafe fn draw_obsidian_panel(&self, panel: &D2D1_ROUNDED_RECT, alpha_mul: f32, min_opacity: f32) {
            let a = alpha_mul.clamp(0.0, 1.0);
            if a <= 0.01 {
                return;
            }
            let dc = &self.dev.d2d_context;
            let r = panel.rect;
            let light = self.light_theme.get();
            let base_stops = if light {
                [
                    D2D1_GRADIENT_STOP { position: 0.0, color: D2D1_COLOR_F { r: 0.96, g: 0.965, b: 0.975, a: min_opacity.max(0.88) * a } },
                    D2D1_GRADIENT_STOP { position: 0.50, color: D2D1_COLOR_F { r: 0.925, g: 0.93, b: 0.945, a: (min_opacity + 0.03).clamp(0.90, 0.96) * a } },
                    D2D1_GRADIENT_STOP { position: 1.0, color: D2D1_COLOR_F { r: 0.89, g: 0.895, b: 0.915, a: (min_opacity + 0.05).clamp(0.92, 0.97) * a } },
                ]
            } else {
                [
                    D2D1_GRADIENT_STOP { position: 0.0, color: D2D1_COLOR_F { r: 0.125, g: 0.125, b: 0.132, a: min_opacity.max(0.76) * a } },
                    D2D1_GRADIENT_STOP { position: 0.50, color: D2D1_COLOR_F { r: 0.095, g: 0.095, b: 0.102, a: (min_opacity + 0.04).clamp(0.80, 0.94) * a } },
                    D2D1_GRADIENT_STOP { position: 1.0, color: D2D1_COLOR_F { r: 0.072, g: 0.072, b: 0.078, a: (min_opacity + 0.07).clamp(0.84, 0.96) * a } },
                ]
            };
            let mut p0 = D2D1_ELLIPSE::default().point;
            p0.X = r.left;
            p0.Y = r.top;
            let mut p1 = D2D1_ELLIPSE::default().point;
            p1.X = r.left;
            p1.Y = r.bottom;
            unsafe {
                if let Ok(sc) = ID2D1RenderTarget::CreateGradientStopCollection(&dc, &base_stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
                    && let Ok(gb) = dc.CreateLinearGradientBrush(
                        &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: p0, endPoint: p1 },
                        None,
                        &sc,
                    )
                {
                    dc.FillRoundedRectangle(panel, &gb);
                } else {
                    dc.FillRoundedRectangle(panel, &self.dev.panel_bg_brush);
                }
                let rim_col = if light { D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.14 * a } } else { D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.09 * a } };
                if let Ok(rim) = dc.CreateSolidColorBrush(&rim_col, None) {
                    dc.DrawRoundedRectangle(panel, &rim, super::DesignTokens::BORDER_HAIRLINE, None);
                }
                if let Ok(top_hi) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.14 * a }, None) {
                    let mut h0 = D2D1_ELLIPSE::default().point;
                    h0.X = r.left + panel.radiusX;
                    h0.Y = r.top + 1.0;
                    let mut h1 = D2D1_ELLIPSE::default().point;
                    h1.X = (r.right - panel.radiusX).max(h0.X);
                    h1.Y = r.top + 1.0;
                    dc.DrawLine(h0, h1, &top_hi, 1.0, None);
                }
            }
        }

        unsafe fn draw_glass_panel(&self, panel: &D2D1_ROUNDED_RECT, alpha_mul: f32) {
            let base_alpha = if self.motion_level.get() == 0 { 0.88 } else { 0.52 };
            unsafe { self.draw_obsidian_panel(panel, alpha_mul, base_alpha); }
        }

        #[allow(dead_code)]
        unsafe fn _unused_legacy_glass(&self, panel: &D2D1_ROUNDED_RECT, alpha_mul: f32) {
            let a = alpha_mul.clamp(0.0, 1.0);
            if a <= 0.01 {
                return;
            }
            let dc = &self.dev.d2d_context;
            let r = panel.rect;
            let base_stops = [
                D2D1_GRADIENT_STOP { position: 0.0, color: D2D1_COLOR_F { r: 0.125, g: 0.125, b: 0.132, a: 0.76 * a } },
                D2D1_GRADIENT_STOP { position: 0.50, color: D2D1_COLOR_F { r: 0.095, g: 0.095, b: 0.102, a: 0.80 * a } },
                D2D1_GRADIENT_STOP { position: 1.0, color: D2D1_COLOR_F { r: 0.072, g: 0.072, b: 0.078, a: 0.84 * a } },
            ];
            let mut p0 = D2D1_ELLIPSE::default().point;
            p0.X = r.left;
            p0.Y = r.top;
            let mut p1 = D2D1_ELLIPSE::default().point;
            p1.X = r.left;
            p1.Y = r.bottom;
            unsafe {
                if let Ok(sc) = ID2D1RenderTarget::CreateGradientStopCollection(&dc, &base_stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
                    && let Ok(gb) = dc.CreateLinearGradientBrush(
                        &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: p0, endPoint: p1 },
                        None,
                        &sc,
                    )
                {
                    dc.FillRoundedRectangle(panel, &gb);
                } else {
                    dc.FillRoundedRectangle(panel, &self.dev.panel_bg_brush);
                }

                let sheen_stops = [
                    D2D1_GRADIENT_STOP {
                        position: 0.0,
                        color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.075 * a },
                    },
                    D2D1_GRADIENT_STOP {
                        position: 0.34,
                        color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.0 },
                    },
                    D2D1_GRADIENT_STOP {
                        position: 1.0,
                        color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.0 },
                    },
                ];
                if let Ok(sc) = ID2D1RenderTarget::CreateGradientStopCollection(&dc, &sheen_stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
                    && let Ok(gb) = dc.CreateLinearGradientBrush(
                        &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: p0, endPoint: p1 },
                        None,
                        &sc,
                    )
                {
                    dc.FillRoundedRectangle(panel, &gb);
                }

                if let Ok(shadow_b) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.08 * a }, None) {
                    let outer_rim = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: r.left - 0.5,
                            top: r.top - 0.5,
                            right: r.right + 0.5,
                            bottom: r.bottom + 0.5,
                        },
                        radiusX: panel.radiusX + 0.5,
                        radiusY: panel.radiusY + 0.5,
                    };
                    dc.DrawRoundedRectangle(&outer_rim, &shadow_b, 1.0, None);
                }
                let rim_stops = [
                    D2D1_GRADIENT_STOP {
                        position: 0.0,
                        color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.28 * a },
                    },
                    D2D1_GRADIENT_STOP {
                        position: 0.45,
                        color: D2D1_COLOR_F { r: 0.85, g: 0.92, b: 1.0, a: 0.13 * a },
                    },
                    D2D1_GRADIENT_STOP {
                        position: 1.0,
                        color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.07 * a },
                    },
                ];
                if let Ok(sc) = ID2D1RenderTarget::CreateGradientStopCollection(&dc, &rim_stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
                    && let Ok(gb) = dc.CreateLinearGradientBrush(
                        &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: p0, endPoint: p1 },
                        None,
                        &sc,
                    )
                {
                    dc.DrawRoundedRectangle(panel, &gb, 1.0, None);
                } else {
                    dc.DrawRoundedRectangle(panel, &self.dev.border_brush, 1.0, None);
                }
            }
        }

        /// Windows 10/11 Fluent Reveal ambient mouse spotlight: softly illuminates nearby item
        /// fill and rounded border with a cursor-centered radial light gradient.
        unsafe fn draw_reveal_highlight(
            &self,
            item: &D2D1_ROUNDED_RECT,
            cursor: Option<(f32, f32)>,
            radius: f32,
            fill_alpha: f32,
            border_alpha: f32,
        ) {
            let ml = self.motion_level.get();
            if ml == 0 {
                return;
            }
            let scale = if ml == 1 { 0.35 } else { 1.0 };
            let fill_alpha = fill_alpha * scale;
            let border_alpha = border_alpha * scale;
            let Some((mx, my)) = cursor else {
                return;
            };
            let r = item.rect;
            if mx < r.left - radius || mx > r.right + radius || my < r.top - radius || my > r.bottom + radius {
                return;
            }
            let dc = &self.dev.d2d_context;
            let mut center = D2D1_ELLIPSE::default().point;
            center.X = mx;
            center.Y = my;
            unsafe {
                if fill_alpha > 0.001
                    && let Some(rb) = &self.dev.reveal_fill_brush
                {
                    rb.SetCenter(center);
                    rb.SetRadiusX(radius);
                    rb.SetRadiusY(radius);
                    rb.SetOpacity(fill_alpha);
                    dc.FillRoundedRectangle(item, rb);
                }
                if border_alpha > 0.001
                    && let Some(rb) = &self.dev.reveal_border_brush
                {
                    rb.SetCenter(center);
                    rb.SetRadiusX(radius);
                    rb.SetRadiusY(radius);
                    rb.SetOpacity(border_alpha);
                    dc.DrawRoundedRectangle(item, rb, 1.15, None);
                }
            }
        }

        /// Renders one transparent topbar frame onto `surface`.
        /// Draws a crisp vector Wi-Fi signal icon centered at `(cx, cy)` with size `sz` DIP.
        unsafe fn draw_usb_icon(&self, cx: f32, cy: f32, sz: f32, brush: &ID2D1SolidColorBrush) {
            let pt = |x: f32, y: f32| {
                let mut p = D2D1_ELLIPSE::default().point;
                p.X = x;
                p.Y = y;
                p
            };
            let dc = &self.dev.d2d_context;
            let s = sz / 16.0;
            unsafe {
                // Classic Windows Safely Remove Hardware USB + checkmark glyph
                let plug = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F { left: cx - 3.0 * s, top: cy - 6.0 * s, right: cx + 2.2 * s, bottom: cy - 2.6 * s },
                    radiusX: 0.7 * s,
                    radiusY: 0.7 * s,
                };
                dc.DrawRoundedRectangle(&plug, brush, 1.2 * s, None);
                let body = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F { left: cx - 4.0 * s, top: cy - 2.6 * s, right: cx + 3.2 * s, bottom: cy + 5.0 * s },
                    radiusX: 1.3 * s,
                    radiusY: 1.3 * s,
                };
                dc.DrawRoundedRectangle(&body, brush, 1.25 * s, None);
                // Checkmark on bottom-right in accent color
                dc.DrawLine(pt(cx + 2.0 * s, cy + 3.6 * s), pt(cx + 3.8 * s, cy + 5.4 * s), &self.dev.accent_brush, 1.5 * s, None);
                dc.DrawLine(pt(cx + 3.8 * s, cy + 5.4 * s), pt(cx + 6.8 * s, cy + 1.8 * s), &self.dev.accent_brush, 1.5 * s, None);
            }
        }

        fn draw_ethernet_icon(&self, cx: f32, cy: f32, sz: f32, brush: &ID2D1SolidColorBrush) {
            let pt = |x: f32, y: f32| {
                let mut p = D2D1_ELLIPSE::default().point;
                p.X = x;
                p.Y = y;
                p
            };
            let dc = &self.dev.d2d_context;
            let s = sz / 16.0;
            unsafe {
                let mon = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx - 5.8 * s,
                        top: cy - 5.4 * s,
                        right: cx + 2.8 * s,
                        bottom: cy + 1.2 * s,
                    },
                    radiusX: 1.4 * s,
                    radiusY: 1.4 * s,
                };
                dc.DrawRoundedRectangle(&mon, brush, 1.35 * s, None);
                dc.DrawLine(pt(cx - 1.5 * s, cy + 1.4 * s), pt(cx - 1.5 * s, cy + 4.4 * s), brush, 1.35 * s, None);
                dc.DrawLine(pt(cx - 4.2 * s, cy + 4.4 * s), pt(cx + 1.4 * s, cy + 4.4 * s), brush, 1.35 * s, None);
                let plug = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx + 3.6 * s,
                        top: cy - 2.6 * s,
                        right: cx + 6.4 * s,
                        bottom: cy + 2.2 * s,
                    },
                    radiusX: 0.9 * s,
                    radiusY: 0.9 * s,
                };
                dc.DrawRoundedRectangle(&plug, brush, 1.2 * s, None);
                dc.DrawLine(pt(cx + 5.0 * s, cy + 2.2 * s), pt(cx + 5.0 * s, cy + 5.0 * s), brush, 1.25 * s, None);
            }
        }

        fn draw_wifi_icon(&self, cx: f32, cy: f32, sz: f32, brush: &ID2D1SolidColorBrush) {
            let pt = |x: f32, y: f32| {
                let mut p = D2D1_ELLIPSE::default().point;
                p.X = x;
                p.Y = y;
                p
            };
            let dc = &self.dev.d2d_context;
            let s = sz / 16.0;
            let dot_y = cy + 4.8 * s;
            let dot = D2D1_ELLIPSE {
                point: pt(cx, dot_y),
                radiusX: 1.45 * s,
                radiusY: 1.45 * s,
            };
            unsafe { dc.FillEllipse(&dot, brush); }
            let radii = [4.0 * s, 7.2 * s, 10.4 * s];
            let stroke = (1.55 * s).max(1.1);
            for &r in &radii {
                let start_deg = -135.0_f32;
                let end_deg = -45.0_f32;
                let steps = 8;
                for i in 0..steps {
                    let a0 = (start_deg + (end_deg - start_deg) * (i as f32 / steps as f32)).to_radians();
                    let a1 = (start_deg + (end_deg - start_deg) * ((i + 1) as f32 / steps as f32)).to_radians();
                    unsafe {
                        dc.DrawLine(
                            pt(cx + r * a0.cos(), dot_y + r * a0.sin()),
                            pt(cx + r * a1.cos(), dot_y + r * a1.sin()),
                            brush,
                            stroke,
                            None,
                        );
                    }
                }
            }
        }

        /// Draws a crisp vector Bluetooth rune centered at `(cx, cy)` with size `sz` DIP.
        unsafe fn draw_bluetooth_icon(&self, cx: f32, cy: f32, sz: f32, brush: &ID2D1SolidColorBrush) {
            let pt = |x: f32, y: f32| {
                let mut p = D2D1_ELLIPSE::default().point;
                p.X = x;
                p.Y = y;
                p
            };
            let dc = &self.dev.d2d_context;
            let s = sz / 16.0;
            let stroke = (1.5 * s).max(1.1);
            let top = pt(cx, cy - 6.0 * s);
            let bot = pt(cx, cy + 6.0 * s);
            let r_up = pt(cx + 4.2 * s, cy - 2.8 * s);
            let r_dn = pt(cx + 4.2 * s, cy + 2.8 * s);
            let l_up = pt(cx - 3.6 * s, cy - 2.8 * s);
            let l_dn = pt(cx - 3.6 * s, cy + 2.8 * s);
            unsafe {
                dc.DrawLine(top, bot, brush, stroke, None);
                dc.DrawLine(top, r_up, brush, stroke, None);
                dc.DrawLine(r_up, l_dn, brush, stroke, None);
                dc.DrawLine(l_up, r_dn, brush, stroke, None);
                dc.DrawLine(r_dn, bot, brush, stroke, None);
            }
        }

        /// Draws a crisp vector chevron (`up=true` -> `^`, `up=false` -> `v`).
        unsafe fn draw_chevron_icon(&self, cx: f32, cy: f32, sz: f32, up: bool, brush: &ID2D1SolidColorBrush) {
            let pt = |x: f32, y: f32| {
                let mut p = D2D1_ELLIPSE::default().point;
                p.X = x;
                p.Y = y;
                p
            };
            let dc = &self.dev.d2d_context;
            let dx = sz * 0.34;
            let dy = sz * 0.20;
            let stroke = (sz * 0.13).clamp(1.2, 1.8);
            let (p_left, p_mid, p_right) = if up {
                (pt(cx - dx, cy + dy), pt(cx, cy - dy), pt(cx + dx, cy + dy))
            } else {
                (pt(cx - dx, cy - dy), pt(cx, cy + dy), pt(cx + dx, cy - dy))
            };
            unsafe {
                dc.DrawLine(p_left, p_mid, brush, stroke, None);
                dc.DrawLine(p_mid, p_right, brush, stroke, None);
            }
        }

        /// Draws unified 4-state control feedback (Hover fill+border, Press darker+1px indent,
        /// Disabled low-contrast, Focus #60A5FA ring) for shell surfaces.
        unsafe fn draw_control_feedback(&self, rc: &D2D1_ROUNDED_RECT, st: super::ControlFeedbackState) {
            let dc = &self.dev.d2d_context;
            let dy = if !st.disabled && st.pressed && st.hovered { 1.0 } else { 0.0 };
            let draw_rc = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: rc.rect.left,
                    top: rc.rect.top + dy,
                    right: rc.rect.right,
                    bottom: rc.rect.bottom + dy,
                },
                radiusX: rc.radiusX,
                radiusY: rc.radiusY,
            };
            unsafe {
                if st.disabled {
                    if let Ok(db) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.015 }, None) {
                        dc.FillRoundedRectangle(&draw_rc, &db);
                    }
                    return;
                }
                if st.pressed && st.hovered {
                    if let Ok(pb) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.22 }, None) {
                        dc.FillRoundedRectangle(&draw_rc, &pb);
                    }
                    if let Ok(hb) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.28 }, None) {
                        dc.DrawRoundedRectangle(&draw_rc, &hb, 1.0, None);
                    }
                } else if st.hovered {
                    dc.FillRoundedRectangle(&draw_rc, &self.dev.pill_hover_brush);
                    if let Ok(hb) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.22 }, None) {
                        dc.DrawRoundedRectangle(&draw_rc, &hb, 1.0, None);
                    }
                }
                if st.focused {
                    if let Ok(fb) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.376, g: 0.647, b: 0.980, a: 0.95 }, None) {
                        dc.DrawRoundedRectangle(&draw_rc, &fb, 1.5, None);
                    }
                }
            }
        }

        /// Draws a Windows 11 Fluent-style button with outer hover glow halo and inset click-down press flash.
        unsafe fn draw_fluent_button(
            &self,
            rc: &D2D1_ROUNDED_RECT,
            hovered: bool,
            active: bool,
            pressed: bool,
        ) {
            let dc = &self.dev.d2d_context;
            let draw_rc = if pressed && hovered {
                if self.motion_level.get() > 0 {
                    // Tactile centered press-scale (0.975) for physical button feel
                    let w = (rc.rect.right - rc.rect.left).max(4.0);
                    let h = (rc.rect.bottom - rc.rect.top).max(4.0);
                    let dx = (w * 0.014).clamp(0.4, 1.8);
                    let dy = (h * 0.018).clamp(0.4, 1.4);
                    D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: rc.rect.left + dx,
                            top: rc.rect.top + dy,
                            right: rc.rect.right - dx,
                            bottom: rc.rect.bottom - dy,
                        },
                        radiusX: (rc.radiusX - 0.5).max(1.0),
                        radiusY: (rc.radiusY - 0.5).max(1.0),
                    }
                } else {
                    D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: rc.rect.left,
                            top: rc.rect.top + 1.0,
                            right: rc.rect.right,
                            bottom: rc.rect.bottom + 1.0,
                        },
                        radiusX: rc.radiusX,
                        radiusY: rc.radiusY,
                    }
                }
            } else {
                *rc
            };
            unsafe {
                let motion_off = self.motion_level.get() == 0;
                if motion_off {
                    // Motion = Off: crisp white highlight & clear white border feedback (no glow, no ripple)
                    if pressed && hovered {
                        if let Ok(pb) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.28 }, None) {
                            dc.FillRoundedRectangle(&draw_rc, &pb);
                        }
                        dc.DrawRoundedRectangle(&draw_rc, &self.dev.text_brush, 1.25, None);
                    } else if hovered {
                        if let Ok(hb) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.16 }, None) {
                            dc.FillRoundedRectangle(&draw_rc, &hb);
                        }
                        if let Ok(wb) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.58 }, None) {
                            dc.DrawRoundedRectangle(&draw_rc, &wb, 1.1, None);
                        }
                    } else if active {
                        dc.FillRoundedRectangle(&draw_rc, &self.dev.pill_active_brush);
                        if let Ok(wb) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.44 }, None) {
                            dc.DrawRoundedRectangle(&draw_rc, &wb, 1.0, None);
                        }
                    } else {
                        dc.FillRoundedRectangle(&draw_rc, &self.dev.pill_bg_brush);
                        dc.DrawRoundedRectangle(&draw_rc, &self.dev.border_brush, 0.8, None);
                    }
                } else {
                    // Motion = Reduced / Full: refined Obsidian rim light + button-clipped click ripple!
                    if pressed && hovered {
                        if let Ok(pb) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.15 }, None) {
                            dc.FillRoundedRectangle(&draw_rc, &pb);
                        }
                        if let Ok(rim) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.28 }, None) {
                            dc.DrawRoundedRectangle(&draw_rc, &rim, 0.95, None);
                        }
                    } else if hovered {
                        dc.FillRoundedRectangle(&draw_rc, &self.dev.pill_hover_brush);
                        if let Ok(rim) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.20 }, None) {
                            dc.DrawRoundedRectangle(&draw_rc, &rim, 0.9, None);
                        }
                    } else if active {
                        dc.FillRoundedRectangle(&draw_rc, &self.dev.pill_active_brush);
                        if let Ok(rim) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.26 }, None) {
                            dc.DrawRoundedRectangle(&draw_rc, &rim, 0.95, None);
                        }
                    } else {
                        dc.FillRoundedRectangle(&draw_rc, &self.dev.pill_bg_brush);
                        if let Ok(rim) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.13 }, None) {
                            dc.DrawRoundedRectangle(&draw_rc, &rim, 0.85, None);
                        }
                    }
                    self.draw_clipped_ripple_in_rect(&draw_rc, self.active_ripple.get());
                }
            }
        }

        /// Draws the exact Start-Menu Fluent Reveal luminous cursor glow (fill + border) on any floating panel.
        unsafe fn draw_panel_cursor_glow(&self, panel: &D2D1_ROUNDED_RECT, cursor_dip: Option<(f32, f32)>) {
            unsafe {
                self.draw_reveal_highlight(panel, cursor_dip, 130.0, 0.11, 0.36);
            }
        }

        /// Draws a high-craft Direct2D Fluent 2 capsule Toggle Switch (`40x20 DIP`) with
        /// metallic gradient track, recessed OFF glass well, floating thumb shadow, and
        /// authentic Win11 hover expansion + press pill-stretch (adapts live to Dark/Light).
        /// Renders an expanding click ripple strictly clipped to the clicked button's rounded rectangle!
        unsafe fn draw_clipped_ripple_in_rect(&self, rc: &D2D1_ROUNDED_RECT, ripple: Option<((f32, f32), f32)>) {
            if self.motion_level.get() == 0 {
                return;
            }
            let Some(((rx, ry), t)) = ripple else { return; };
            if rx < rc.rect.left || rx > rc.rect.right || ry < rc.rect.top || ry > rc.rect.bottom {
                return;
            }
            let t = t.clamp(0.0, 1.0);
            if t >= 0.99 { return; }
            let bw = (rc.rect.right - rc.rect.left).max(16.0);
            let bh = (rc.rect.bottom - rc.rect.top).max(16.0);
            let max_rad = (bw * bw + bh * bh).sqrt() * 0.72;
            let ease = 1.0 - (1.0 - t).powi(3);
            let rad = 6.0 + ease * max_rad;
            let alpha = (1.0 - t).powi(2) * 0.28;
            let dc = &self.dev.d2d_context;
            let el = D2D1_ELLIPSE {
                point: { let mut pt = D2D1_ELLIPSE::default().point; pt.X = rx; pt.Y = ry; pt },
                radiusX: rad,
                radiusY: rad,
            };
            unsafe {
                if let Ok(geom) = self.dev.d2d_factory.CreateRoundedRectangleGeometry(rc) {
                    let params = D2D1_LAYER_PARAMETERS1 {
                        contentBounds: rc.rect,
                        geometricMask: std::mem::ManuallyDrop::new(Some(geom.into())),
                        maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                        maskTransform: { let mut mt = D2D1_LAYER_PARAMETERS1::default().maskTransform; mt.M11 = 1.0; mt.M22 = 1.0; mt },
                        opacity: 1.0,
                        opacityBrush: std::mem::ManuallyDrop::new(None),
                        layerOptions: D2D1_LAYER_OPTIONS1_NONE,
                    };
                    dc.PushLayer(&params, None);
                    if let Ok(fbr) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: alpha * 0.50 }, None) {
                        dc.FillEllipse(&el, &fbr);
                    }
                    if let Ok(sbr) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: alpha }, None) {
                        dc.DrawEllipse(&el, &sbr, 1.35, None);
                    }
                    dc.PopLayer();
                    let _ = std::mem::ManuallyDrop::into_inner(params.geometricMask);
                }
            }
        }

        /// Unified 1.35px Direct2D vector icon library on a 14x14 DIP grid (replaces mixed Emoji/font glyphs).
        unsafe fn draw_luma_icon(&self, id: &str, cx: f32, cy: f32, sz: f32, brush: &ID2D1SolidColorBrush) -> bool {
            let dc = &self.dev.d2d_context;
            let r = sz * 0.5;
            let sw = 1.35f32;
            let pt = |x: f32, y: f32| {
                let mut p = D2D1_ELLIPSE::default().point;
                p.X = x;
                p.Y = y;
                p
            };
            unsafe {
                match id {
                    "wifi" => { self.draw_wifi_icon(cx, cy, sz, brush); true }
                    "bluetooth" => { self.draw_bluetooth_icon(cx, cy, sz, brush); true }
                    "ethernet" => { self.draw_ethernet_icon(cx, cy, sz, brush); true }
                    "usb" => { self.draw_usb_icon(cx, cy, sz, brush); true }
                    "back" => {
                        dc.DrawLine(pt(cx + r * 0.55, cy), pt(cx - r * 0.55, cy), brush, sw, None);
                        dc.DrawLine(pt(cx - r * 0.1, cy - r * 0.48), pt(cx - r * 0.58, cy), brush, sw, None);
                        dc.DrawLine(pt(cx - r * 0.1, cy + r * 0.48), pt(cx - r * 0.58, cy), brush, sw, None);
                        true
                    }
                    "search" => {
                        let c = D2D1_ELLIPSE { point: pt(cx - r * 0.16, cy - r * 0.16), radiusX: r * 0.52, radiusY: r * 0.52 };
                        dc.DrawEllipse(&c, brush, sw, None);
                        dc.DrawLine(pt(cx + r * 0.22, cy + r * 0.22), pt(cx + r * 0.68, cy + r * 0.68), brush, sw + 0.15, None);
                        true
                    }
                    "edit" => {
                        dc.DrawLine(pt(cx - r * 0.55, cy + r * 0.55), pt(cx + r * 0.45, cy - r * 0.45), brush, sw + 0.2, None);
                        dc.DrawLine(pt(cx + r * 0.25, cy - r * 0.62), pt(cx + r * 0.62, cy - r * 0.25), brush, sw, None);
                        dc.DrawLine(pt(cx - r * 0.62, cy + r * 0.62), pt(cx - r * 0.28, cy + r * 0.55), brush, sw, None);
                        true
                    }
                    "volume" | "volume_muted" => {
                        // Crisp speaker body + wave lines (or X when muted)
                        dc.DrawRectangle(&D2D_RECT_F { left: cx - r * 0.68, top: cy - r * 0.28, right: cx - r * 0.30, bottom: cy + r * 0.28 }, brush, sw, None);
                        dc.DrawLine(pt(cx - r * 0.30, cy - r * 0.28), pt(cx + r * 0.12, cy - r * 0.62), brush, sw, None);
                        dc.DrawLine(pt(cx - r * 0.30, cy + r * 0.28), pt(cx + r * 0.12, cy + r * 0.62), brush, sw, None);
                        dc.DrawLine(pt(cx + r * 0.12, cy - r * 0.62), pt(cx + r * 0.12, cy + r * 0.62), brush, sw, None);
                        if id == "volume_muted" {
                            dc.DrawLine(pt(cx + r * 0.32, cy - r * 0.26), pt(cx + r * 0.72, cy + r * 0.26), brush, sw, None);
                            dc.DrawLine(pt(cx + r * 0.72, cy - r * 0.26), pt(cx + r * 0.32, cy + r * 0.26), brush, sw, None);
                        } else {
                            dc.DrawLine(pt(cx + r * 0.36, cy - r * 0.24), pt(cx + r * 0.46, cy), brush, sw, None);
                            dc.DrawLine(pt(cx + r * 0.46, cy), pt(cx + r * 0.36, cy + r * 0.24), brush, sw, None);
                            dc.DrawLine(pt(cx + r * 0.58, cy - r * 0.46), pt(cx + r * 0.72, cy), brush, sw, None);
                            dc.DrawLine(pt(cx + r * 0.72, cy), pt(cx + r * 0.58, cy + r * 0.46), brush, sw, None);
                        }
                        true
                    }
                    "airplane" => {
                        dc.DrawLine(pt(cx - r * 0.70, cy), pt(cx + r * 0.72, cy), brush, sw + 0.1, None);
                        dc.DrawLine(pt(cx + r * 0.10, cy), pt(cx - r * 0.22, cy - r * 0.68), brush, sw, None);
                        dc.DrawLine(pt(cx + r * 0.10, cy), pt(cx - r * 0.22, cy + r * 0.68), brush, sw, None);
                        dc.DrawLine(pt(cx - r * 0.52, cy), pt(cx - r * 0.72, cy - r * 0.34), brush, sw, None);
                        dc.DrawLine(pt(cx - r * 0.52, cy), pt(cx - r * 0.72, cy + r * 0.34), brush, sw, None);
                        true
                    }
                    "night_light" => {
                        // Crisp geometric crescent moon
                        let outer = D2D1_ELLIPSE { point: pt(cx, cy), radiusX: r * 0.62, radiusY: r * 0.62 };
                        dc.DrawEllipse(&outer, brush, sw, None);
                        let inner = D2D1_ELLIPSE { point: pt(cx + r * 0.28, cy - r * 0.18), radiusX: r * 0.46, radiusY: r * 0.46 };
                        dc.FillEllipse(&inner, &self.dev.pill_bg_brush);
                        true
                    }
                    "energy_saver" => {
                        let body = D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: cx - r * 0.72, top: cy - r * 0.42, right: cx + r * 0.52, bottom: cy + r * 0.42 }, radiusX: 2.0, radiusY: 2.0 };
                        dc.DrawRoundedRectangle(&body, brush, sw, None);
                        dc.FillRectangle(&D2D_RECT_F { left: cx + r * 0.56, top: cy - r * 0.18, right: cx + r * 0.74, bottom: cy + r * 0.18 }, brush);
                        dc.FillRectangle(&D2D_RECT_F { left: cx - r * 0.46, top: cy - r * 0.18, right: cx + r * 0.18, bottom: cy + r * 0.18 }, brush);
                        true
                    }
                    "hotspot" => {
                        let c = D2D1_ELLIPSE { point: pt(cx, cy + r * 0.12), radiusX: 1.8, radiusY: 1.8 };
                        dc.FillEllipse(&c, brush);
                        let ring1 = D2D1_ELLIPSE { point: pt(cx, cy + r * 0.12), radiusX: r * 0.42, radiusY: r * 0.42 };
                        let ring2 = D2D1_ELLIPSE { point: pt(cx, cy + r * 0.12), radiusX: r * 0.72, radiusY: r * 0.72 };
                        dc.DrawEllipse(&ring1, brush, sw * 0.9, None);
                        dc.DrawEllipse(&ring2, brush, sw * 0.85, None);
                        true
                    }
                    "mic" => {
                        let cap = D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: cx - r * 0.28, top: cy - r * 0.68, right: cx + r * 0.28, bottom: cy + r * 0.12 }, radiusX: r * 0.28, radiusY: r * 0.28 };
                        dc.DrawRoundedRectangle(&cap, brush, sw, None);
                        dc.DrawLine(pt(cx - r * 0.48, cy - r * 0.05), pt(cx - r * 0.48, cy + r * 0.22), brush, sw, None);
                        dc.DrawLine(pt(cx + r * 0.48, cy - r * 0.05), pt(cx + r * 0.48, cy + r * 0.22), brush, sw, None);
                        dc.DrawLine(pt(cx - r * 0.48, cy + r * 0.22), pt(cx + r * 0.48, cy + r * 0.22), brush, sw, None);
                        dc.DrawLine(pt(cx, cy + r * 0.22), pt(cx, cy + r * 0.64), brush, sw, None);
                        dc.DrawLine(pt(cx - r * 0.34, cy + r * 0.64), pt(cx + r * 0.34, cy + r * 0.64), brush, sw, None);
                        true
                    }
                    "screenshot" => {
                        let box_rc = D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: cx - r * 0.62, top: cy - r * 0.48, right: cx + r * 0.62, bottom: cy + r * 0.48 }, radiusX: 2.0, radiusY: 2.0 };
                        dc.DrawRoundedRectangle(&box_rc, brush, sw, None);
                        let dot = D2D1_ELLIPSE { point: pt(cx, cy), radiusX: r * 0.22, radiusY: r * 0.22 };
                        dc.DrawEllipse(&dot, brush, sw, None);
                        true
                    }
                    "cast" => {
                        let scr = D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: cx - r * 0.68, top: cy - r * 0.52, right: cx + r * 0.68, bottom: cy + r * 0.36 }, radiusX: 2.0, radiusY: 2.0 };
                        dc.DrawRoundedRectangle(&scr, brush, sw, None);
                        dc.DrawLine(pt(cx - r * 0.36, cy + r * 0.60), pt(cx + r * 0.36, cy + r * 0.60), brush, sw, None);
                        true
                    }
                    "settings" => {
                        let outer = D2D1_ELLIPSE { point: pt(cx, cy), radiusX: r * 0.56, radiusY: r * 0.56 };
                        let inner = D2D1_ELLIPSE { point: pt(cx, cy), radiusX: r * 0.22, radiusY: r * 0.22 };
                        dc.DrawEllipse(&outer, brush, sw + 0.2, None);
                        dc.DrawEllipse(&inner, brush, sw, None);
                        true
                    }
                    "lock" => {
                        let body = D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: cx - r * 0.50, top: cy - r * 0.08, right: cx + r * 0.50, bottom: cy + r * 0.64 }, radiusX: 2.0, radiusY: 2.0 };
                        dc.DrawRoundedRectangle(&body, brush, sw, None);
                        let sh = D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: cx - r * 0.28, top: cy - r * 0.62, right: cx + r * 0.28, bottom: cy - r * 0.06 }, radiusX: r * 0.28, radiusY: r * 0.28 };
                        dc.DrawRoundedRectangle(&sh, brush, sw, None);
                        true
                    }
                    "sun" => {
                        let core = D2D1_ELLIPSE { point: pt(cx, cy), radiusX: r * 0.36, radiusY: r * 0.36 };
                        dc.DrawEllipse(&core, brush, sw, None);
                        for k in 0..8usize {
                            let ang = (k as f32) * std::f32::consts::FRAC_PI_4;
                            let (si, co) = ang.sin_cos();
                            dc.DrawLine(pt(cx + co * r * 0.54, cy + si * r * 0.54), pt(cx + co * r * 0.78, cy + si * r * 0.78), brush, sw * 0.9, None);
                        }
                        true
                    }
                    _ => false,
                }
            }
        }

        /// Universal overlay scrollbar (2.5 DIP idle, 4.5 DIP when hovered, auto-hidden when content fits).
        unsafe fn draw_luma_scrollbar(&self, x_right: f32, top: f32, bottom: f32, content_h: f32, scroll_y: f32, hovered: bool) {
            let vp_h = (bottom - top).max(1.0);
            if content_h <= vp_h + 2.0 {
                return;
            }
            let ratio = (vp_h / content_h).clamp(0.14, 1.0);
            let thumb_h = (vp_h * ratio).max(22.0);
            let max_s = (content_h - vp_h).max(1.0);
            let frac = (scroll_y / max_s).clamp(0.0, 1.0);
            let ty = top + (vp_h - thumb_h) * frac;
            let w = if hovered { 4.5 } else { 2.5 };
            let rc = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F { left: x_right - w, top: ty, right: x_right, bottom: ty + thumb_h },
                radiusX: w * 0.5,
                radiusY: w * 0.5,
            };
            unsafe {
                self.dev.d2d_context.FillRoundedRectangle(&rc, &self.dev.muted_brush);
            }
        }

        /// Universal Luma horizontal slider primitive shared across Control Center, Volume Mixer, and Settings.
        unsafe fn draw_luma_slider(&self, left: f32, right: f32, cy: f32, frac: f32, active: bool) {
            let dc = &self.dev.d2d_context;
            let f = frac.clamp(0.0, 1.0);
            let track = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F { left, top: cy - 2.0, right, bottom: cy + 2.0 },
                radiusX: 2.0,
                radiusY: 2.0,
            };
            let fill_r = left + (right - left) * f;
            let fill = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F { left, top: cy - 2.0, right: fill_r.max(left + 2.0), bottom: cy + 2.0 },
                radiusX: 2.0,
                radiusY: 2.0,
            };
            let kr = if active { 6.8 } else { 6.0 };
            let knob = D2D1_ELLIPSE {
                point: { let mut pt = D2D1_ELLIPSE::default().point; pt.X = fill_r; pt.Y = cy; pt },
                radiusX: kr,
                radiusY: kr,
            };
            unsafe {
                dc.FillRoundedRectangle(&track, &self.dev.pill_bg_brush);
                dc.FillRoundedRectangle(&fill, &self.dev.accent_brush);
                dc.FillEllipse(&knob, &self.dev.text_brush);
            }
        }

        fn draw_toggle_switch_anim(&self, right_x: f32, cy: f32, anim_t: f32, hovered: bool, pressed: bool) {
            unsafe {
                let dc = &self.dev.d2d_context;
                let t = anim_t.clamp(0.0, 1.0);
                let w = 40.0f32;
                let h = 20.0f32;
                let left = right_x - w;
                let top = cy - h * 0.5;
                let track = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F { left, top, right: right_x, bottom: cy + h * 0.5 },
                    radiusX: h * 0.5,
                    radiusY: h * 0.5,
                };
                let tr = 0.14 + (0.28 - 0.14) * t;
                let tg = 0.16 + (0.58 - 0.16) * t;
                let tb = 0.20 + (0.95 - 0.20) * t;
                let ta = 0.55 + (0.92 - 0.55) * t;
                if let Ok(tbr) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: tr, g: tg, b: tb, a: ta }, None) {
                    dc.FillRoundedRectangle(&track, &tbr);
                }
                if let Ok(rbr) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: if hovered { 0.34 } else { 0.18 } }, None) {
                    dc.DrawRoundedRectangle(&track, &rbr, 0.9, None);
                }
                let thumb_r = if pressed { 7.4 } else if hovered { 6.8 } else { 6.2 };
                let knob_x = (left + 10.0) + ((right_x - 10.0) - (left + 10.0)) * t;
                let knob = D2D1_ELLIPSE {
                    point: { let mut pt = D2D1_ELLIPSE::default().point; pt.X = knob_x; pt.Y = cy; pt },
                    radiusX: if pressed { thumb_r + 1.4 } else { thumb_r },
                    radiusY: thumb_r,
                };
                dc.FillEllipse(&knob, &self.dev.text_brush);
            }
        }

        fn draw_toggle_switch(&self, right_x: f32, cy: f32, on: bool, hovered: bool, pressed: bool) {
            unsafe {
                let dc = &self.dev.d2d_context;
                let light = self.light_theme.get();
                let w = 40.0f32;
                let h = 20.0f32;
                let left = right_x - w;
                let top = cy - h * 0.5;
                let track = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left,
                        top,
                        right: right_x,
                        bottom: cy + h * 0.5,
                    },
                    radiusX: h * 0.5,
                    radiusY: h * 0.5,
                };
                let mk_pt = |x: f32, y: f32| {
                    let mut p = D2D1_ELLIPSE::default().point;
                    p.X = x;
                    p.Y = y;
                    p
                };

                if on {
                    let stops = if light {
                        [
                            D2D1_GRADIENT_STOP { position: 0.0, color: D2D1_COLOR_F { r: if hovered { 0.22 } else { 0.17 }, g: if hovered { 0.24 } else { 0.19 }, b: if hovered { 0.28 } else { 0.22 }, a: 1.0 } },
                            D2D1_GRADIENT_STOP { position: 1.0, color: D2D1_COLOR_F { r: 0.08, g: 0.09, b: 0.11, a: 1.0 } },
                        ]
                    } else {
                        [
                            D2D1_GRADIENT_STOP { position: 0.0, color: D2D1_COLOR_F { r: 0.98, g: 0.98, b: 1.0, a: if hovered { 0.98 } else { 0.93 } } },
                            D2D1_GRADIENT_STOP { position: 1.0, color: D2D1_COLOR_F { r: 0.84, g: 0.86, b: 0.90, a: if hovered { 0.98 } else { 0.92 } } },
                        ]
                    };
                    let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                        startPoint: mk_pt(left, top),
                        endPoint: mk_pt(left, top + h),
                    };
                    if let Ok(sc) = ID2D1RenderTarget::CreateGradientStopCollection(dc, &stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
                        && let Ok(gb) = dc.CreateLinearGradientBrush(&props, None, &sc)
                    {
                        dc.FillRoundedRectangle(&track, &gb);
                    } else {
                        dc.FillRoundedRectangle(&track, &self.dev.accent_brush);
                    }
                } else {
                    let well_col = if light {
                        D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: if hovered { 0.11 } else { 0.06 } }
                    } else {
                        D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: if hovered { 0.18 } else { 0.30 } }
                    };
                    let rim_col = if light {
                        D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: if hovered { 0.56 } else { 0.38 } }
                    } else {
                        D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: if hovered { 0.58 } else { 0.36 } }
                    };
                    if let Ok(wb) = dc.CreateSolidColorBrush(&well_col, None) {
                        dc.FillRoundedRectangle(&track, &wb);
                    }
                    if let Ok(rb) = dc.CreateSolidColorBrush(&rim_col, None) {
                        dc.DrawRoundedRectangle(&track, &rb, 1.25, None);
                    }
                }

                // Authentic Win11 Fluent 2 thumb: subtle hover grow + press pill-stretch
                let (rx, ry) = if pressed {
                    (7.4f32, 6.0f32)
                } else if hovered {
                    (6.5f32, 6.5f32)
                } else {
                    (5.7f32, 5.7f32)
                };
                let thumb_cx = if on {
                    track.rect.right - 10.0 - if pressed { 1.0 } else { 0.0 }
                } else {
                    track.rect.left + 10.0 + if pressed { 1.0 } else { 0.0 }
                };

                // Soft floating drop shadow under thumb
                let sh_rect = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: thumb_cx - rx,
                        top: cy - ry + 0.8,
                        right: thumb_cx + rx,
                        bottom: cy + ry + 0.8,
                    },
                    radiusX: ry,
                    radiusY: ry,
                };
                if let Ok(sh_b) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.24 }, None) {
                    dc.FillRoundedRectangle(&sh_rect, &sh_b);
                }

                let thumb_rc = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: thumb_cx - rx,
                        top: cy - ry,
                        right: thumb_cx + rx,
                        bottom: cy + ry,
                    },
                    radiusX: ry,
                    radiusY: ry,
                };
                let thumb_col = if on {
                    if light {
                        D2D1_COLOR_F { r: 0.99, g: 0.99, b: 1.0, a: 1.0 }
                    } else {
                        D2D1_COLOR_F { r: 0.08, g: 0.09, b: 0.11, a: 1.0 }
                    }
                } else if light {
                    D2D1_COLOR_F { r: 0.22, g: 0.25, b: 0.30, a: 0.96 }
                } else {
                    D2D1_COLOR_F { r: 0.88, g: 0.90, b: 0.94, a: 0.96 }
                };
                if let Ok(tb) = dc.CreateSolidColorBrush(&thumb_col, None) {
                    dc.FillRoundedRectangle(&thumb_rc, &tb);
                } else {
                    dc.FillRoundedRectangle(&thumb_rc, &self.dev.text_brush);
                }
            }
        }

        /// Draws a textured anodized-obsidian black Windows 11 four-pane logo with subtle
        /// metallic diagonal sheen and crisp silver-graphite bevel rims so it reads with
        /// physical depth on dark glass surfaces.
        fn draw_obsidian_win11_logo(&self, cx: f32, cy: f32, size: f32, hovered: bool) {
            unsafe {
                let dc = &self.dev.d2d_context;
                let half = size * 0.5;
                let x0 = cx - half;
                let y0 = cy - half;
                let gap = (size * 0.115).clamp(1.2, 1.8);
                let pane = (size - gap) * 0.5;
                let rad = (size * 0.085).clamp(0.9, 1.3);


                let fill_stops = [
                    D2D1_GRADIENT_STOP {
                        position: 0.0,
                        color: D2D1_COLOR_F {
                            r: if hovered { 0.31 } else { 0.25 },
                            g: if hovered { 0.33 } else { 0.26 },
                            b: if hovered { 0.37 } else { 0.29 },
                            a: 1.0,
                        },
                    },
                    D2D1_GRADIENT_STOP {
                        position: 0.42,
                        color: D2D1_COLOR_F {
                            r: if hovered { 0.13 } else { 0.10 },
                            g: if hovered { 0.14 } else { 0.11 },
                            b: if hovered { 0.16 } else { 0.13 },
                            a: 1.0,
                        },
                    },
                    D2D1_GRADIENT_STOP {
                        position: 1.0,
                        color: D2D1_COLOR_F {
                            r: 0.035,
                            g: 0.04,
                            b: 0.05,
                            a: 1.0,
                        },
                    },
                ];
                let rim_stops = [
                    D2D1_GRADIENT_STOP {
                        position: 0.0,
                        color: D2D1_COLOR_F {
                            r: 0.92,
                            g: 0.95,
                            b: 1.0,
                            a: if hovered { 0.58 } else { 0.42 },
                        },
                    },
                    D2D1_GRADIENT_STOP {
                        position: 0.55,
                        color: D2D1_COLOR_F {
                            r: 0.65,
                            g: 0.68,
                            b: 0.74,
                            a: if hovered { 0.26 } else { 0.18 },
                        },
                    },
                    D2D1_GRADIENT_STOP {
                        position: 1.0,
                        color: D2D1_COLOR_F {
                            r: 0.40,
                            g: 0.42,
                            b: 0.48,
                            a: if hovered { 0.18 } else { 0.11 },
                        },
                    },
                ];
                let mk_pt = |x: f32, y: f32| {
                    let mut p = D2D1_ELLIPSE::default().point;
                    p.X = x;
                    p.Y = y;
                    p
                };
                let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: mk_pt(x0, y0),
                    endPoint: mk_pt(x0 + size, y0 + size),
                };
                let fill_brush = ID2D1RenderTarget::CreateGradientStopCollection(dc, &fill_stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
                    .ok()
                    .and_then(|sc| dc.CreateLinearGradientBrush(&props, None, &sc).ok());
                let rim_brush = ID2D1RenderTarget::CreateGradientStopCollection(dc, &rim_stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
                    .ok()
                    .and_then(|sc| dc.CreateLinearGradientBrush(&props, None, &sc).ok());

                let gloss_brush = dc
                    .CreateSolidColorBrush(
                        &D2D1_COLOR_F {
                            r: 1.0,
                            g: 1.0,
                            b: 1.0,
                            a: if hovered { 0.24 } else { 0.16 },
                        },
                        None,
                    )
                    .ok();

                let offsets = [
                    (0.0, 0.0, true),
                    (pane + gap, 0.0, true),
                    (0.0, pane + gap, false),
                    (pane + gap, pane + gap, false),
                ];
                for (ox, oy, is_top) in offsets {
                    let px = x0 + ox;
                    let py = y0 + oy;
                    let tile = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: px,
                            top: py,
                            right: px + pane,
                            bottom: py + pane,
                        },
                        radiusX: rad,
                        radiusY: rad,
                    };
                    if let Some(ref fb) = fill_brush {
                        dc.FillRoundedRectangle(&tile, fb);
                    } else {
                        dc.FillRoundedRectangle(&tile, &self.dev.panel_bg_brush);
                    }
                    if let Some(ref rb) = rim_brush {
                        dc.DrawRoundedRectangle(&tile, rb, 0.75, None);
                    } else {
                        dc.DrawRoundedRectangle(&tile, &self.dev.border_brush, 0.75, None);
                    }
                    // Subtle top-lip specular catchlight on the upper panes for anodized obsidian feel
                    if is_top && let Some(ref gb) = gloss_brush {
                        dc.DrawLine(
                            mk_pt(px + 1.0, py + 0.85),
                            mk_pt(px + pane - 1.0, py + 0.85),
                            gb,
                            0.6,
                            None,
                        );
                    }
                }
            }
        }

        #[allow(clippy::too_many_arguments)]
        pub fn render_topbar_v4(
            &self,
            surface: &WindowSurface,
            focus_title: &str,
            tray_items: &[TrayIconVisual],
            folded_tray_count: usize,
            privacy: &TopbarPrivacyVisual,
            modules: &[TopbarModuleVisual],
            hovered_hit: TopbarControlHit,
            overflow_open: bool,
            modules_alpha: f32,
            bottom_island_mode: bool,
        ) -> Result<(), GpuError> {
            let scale = 96.0 / surface.dpi.max(96.0);
            let w = surface.width_px as f32 * scale;
            let h = surface.height_px as f32 * scale;
            let title_utf16: Vec<u16> = focus_title.encode_utf16().collect();

            unsafe {
                let dc = &self.dev.d2d_context;
                dc.SetTarget(&surface.target_bitmap);
                dc.SetDpi(surface.dpi, surface.dpi);
                dc.BeginDraw();
                dc.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));

                let _ = privacy;
                let priv_w = 0.0f32;
                let lay = compute_topbar_right_layout_v4(
                    w,
                    h,
                    tray_items.len(),
                    folded_tray_count,
                    priv_w,
                    modules,
                );

                if bottom_island_mode {
                    // Bottom 3-Island mode (matching Dock height & corner radius, transparent center gap for Dock!)
                    let left_island = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: 10.5, top: 0.5, right: 98.5, bottom: (h - 0.5).max(16.0) },
                        radiusX: 14.0,
                        radiusY: 14.0,
                    };
                    self.draw_glass_panel(&left_island, 1.0);
                    let right_l = (lay.right_zone_left - 8.0).clamp(120.0, (w - 48.0).max(120.0));
                    let right_island = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: right_l, top: 0.5, right: (w - 10.5).max(right_l + 32.0), bottom: (h - 0.5).max(16.0) },
                        radiusX: 14.0,
                        radiusY: 14.0,
                    };
                    self.draw_glass_panel(&right_island, 1.0);
                } else {
                    // Edge-to-Edge Flush Top bar (zero floating gap, zero rounded corners)
                    let flush_rect = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: 0.0, top: 0.0, right: w, bottom: h },
                        radiusX: 0.0,
                        radiusY: 0.0,
                    };
                    self.draw_glass_panel(&flush_rect, 1.0);
                    dc.FillRectangle(
                        &D2D_RECT_F { left: 0.0, top: (h - 1.0).max(0.0), right: w, bottom: h },
                        &self.dev.border_brush,
                    );
                }

                // 1. Far-left Start pill
                let start_pill = if bottom_island_mode {
                    D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: 14.0, top: 5.0, right: 94.0, bottom: (h - 5.0).max(16.0) },
                        radiusX: 10.0,
                        radiusY: 10.0,
                    }
                } else {
                    D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: 8.0, top: 4.0, right: 88.0, bottom: (h - 4.0).max(16.0) },
                        radiusX: 6.5,
                        radiusY: 6.5,
                    }
                };
                let start_hov = hovered_hit == TopbarControlHit::StartPill;
                let start_prs = start_hov && super::shell_pointer_pressed();
                dc.FillRoundedRectangle(&start_pill, &self.dev.pill_bg_brush);
                if start_hov {
                    self.draw_control_feedback(
                        &start_pill,
                        super::ControlFeedbackState { hovered: true, pressed: start_prs, disabled: false, focused: false },
                    );
                } else {
                    dc.DrawRoundedRectangle(&start_pill, &self.dev.border_brush, 0.7, None);
                }
                let logo_u16: Vec<u16> = "✦ Luma".encode_utf16().collect();
                dc.DrawText(
                    &logo_u16,
                    &self.typo.dock_format,
                    &D2D_RECT_F {
                        left: start_pill.rect.left,
                        top: start_pill.rect.top + if start_prs { 1.0 } else { 0.0 },
                        right: start_pill.rect.right,
                        bottom: start_pill.rect.bottom + if start_prs { 1.0 } else { 0.0 },
                    },
                    &self.dev.text_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );

                // 2. Active window title (only shown in Flush Top mode; Bottom mode leaves center open for Dock!)
                let title_left = 98.0;
                let title_right = (lay.right_zone_left - 12.0).max(title_left + 40.0);
                if !bottom_island_mode && title_right > title_left + 32.0 {
                    dc.DrawText(
                        &title_utf16,
                        &self.typo.title_format,
                        &D2D_RECT_F { left: title_left, top: 4.0, right: title_right, bottom: h - 4.0 },
                        &self.dev.text_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }

                let fade_alpha = modules_alpha.clamp(0.0, 1.0);
                let use_fade_layer = fade_alpha < 0.995;
                if use_fade_layer {
                    let fade_params = D2D1_LAYER_PARAMETERS1 {
                        contentBounds: D2D_RECT_F { left: lay.right_zone_left - 8.0, top: 0.0, right: w, bottom: h },
                        geometricMask: std::mem::ManuallyDrop::new(None),
                        maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                        maskTransform: { let mut mt = D2D1_LAYER_PARAMETERS1::default().maskTransform; mt.M11 = 1.0; mt.M22 = 1.0; mt },
                        opacity: fade_alpha,
                        opacityBrush: std::mem::ManuallyDrop::new(None),
                        layerOptions: D2D1_LAYER_OPTIONS1_NONE,
                    };
                    dc.PushLayer(&fade_params, None);
                }

                // 3. Privacy badge
                if let Some((pl, pt, pr, pb)) = lay.privacy {
                    let prc = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: pl, top: pt, right: pr, bottom: pb },
                        radiusX: 7.0,
                        radiusY: 7.0,
                    };
                    let phov = privacy.hovered || hovered_hit == TopbarControlHit::PrivacyCapsule;
                    if let Ok(bg_br) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.92, g: 0.34, b: 0.14, a: if phov { 0.34 } else { 0.24 } }, None) {
                        dc.FillRoundedRectangle(&prc, &bg_br);
                    }
                    let pu16: Vec<u16> = privacy.label.encode_utf16().collect();
                    dc.DrawText(
                        &pu16,
                        &self.typo.dock_format,
                        &prc.rect,
                        &self.dev.text_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }

                // 4. Tray app icons
                for (i, &(l, t, r, b)) in lay.tray_slots.iter().enumerate() {
                    let Some(item) = tray_items.get(i) else { break; };
                    let trc = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: l, top: t, right: r, bottom: b },
                        radiusX: 6.0,
                        radiusY: 6.0,
                    };
                    let thov = item.hovered || hovered_hit == TopbarControlHit::TrayIcon(i);
                    if thov {
                        self.draw_control_feedback(
                            &trc,
                            super::ControlFeedbackState { hovered: true, pressed: super::shell_pointer_pressed(), disabled: false, focused: false },
                        );
                    }
                    let cx = (l + r) * 0.5;
                    let cy = (t + b) * 0.5;
                    let drew = item.icon_key.and_then(|k| self.icon_cache.borrow().get(&k).cloned()).map(|bmp| {
                        let dst = D2D_RECT_F { left: cx - 8.0, top: cy - 8.0, right: cx + 8.0, bottom: cy + 8.0 };
                        dc.DrawBitmap(&bmp, Some(&dst), 1.0, D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, None, None);
                    }).is_some();
                    if !drew {
                        let ch = item.label.chars().next().unwrap_or('•'); let fb: Vec<u16> = ch.to_string().encode_utf16().collect();
                        dc.DrawText(&fb, &self.typo.dock_format, &trc.rect, &self.dev.text_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                    }
                }

                // 5. Overflow chevron
                if let Some((ol, ot, or, ob)) = lay.overflow {
                    let orc = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: ol, top: ot, right: or, bottom: ob },
                        radiusX: 6.0,
                        radiusY: 6.0,
                    };
                    let ohov = hovered_hit == TopbarControlHit::OverflowButton;
                    dc.FillRoundedRectangle(&orc, if overflow_open { &self.dev.pill_active_brush } else { &self.dev.pill_bg_brush });
                    if ohov {
                        self.draw_control_feedback(
                            &orc,
                            super::ControlFeedbackState { hovered: true, pressed: super::shell_pointer_pressed(), disabled: false, focused: false },
                        );
                    }
                    // Mathematically centered crisp D2D vector up/down chevron
                    let pt = |x: f32, y: f32| {
                        let mut p = D2D1_ELLIPSE::default().point;
                        p.X = x;
                        p.Y = y;
                        p
                    };
                    let ocx = (ol + or) * 0.5;
                    let ocy = (ot + ob) * 0.5;
                    if overflow_open {
                        // Down chevron (v) centered at (ocx, ocy)
                        dc.DrawLine(pt(ocx - 4.0, ocy - 1.8), pt(ocx, ocy + 2.2), &self.dev.text_brush, 1.45, None);
                        dc.DrawLine(pt(ocx, ocy + 2.2), pt(ocx + 4.0, ocy - 1.8), &self.dev.text_brush, 1.45, None);
                    } else {
                        // Up chevron (^) centered at (ocx, ocy)
                        dc.DrawLine(pt(ocx - 4.0, ocy + 1.8), pt(ocx, ocy - 2.2), &self.dev.text_brush, 1.45, None);
                        dc.DrawLine(pt(ocx, ocy - 2.2), pt(ocx + 4.0, ocy + 1.8), &self.dev.text_brush, 1.45, None);
                    }
                }

                // 6. Ordered Unified System Modules (managed by Control Center Edit Mode)
                for (i, &(l, t, r, b)) in lay.module_slots.iter().enumerate() {
                    let Some(m) = modules.get(i) else { break; };
                    if m.id == "tray" {
                        continue;
                    }
                    let mrc = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: l, top: t, right: r, bottom: b },
                        radiusX: 6.5,
                        radiusY: 6.5,
                    };
                    let mhov = hovered_hit == TopbarControlHit::SystemModule(i);
                    let mprs = mhov && super::shell_pointer_pressed();
                    let mdy = if mprs { 1.0 } else { 0.0 };
                    dc.FillRoundedRectangle(
                        &mrc,
                        if m.active { &self.dev.pill_active_brush } else { &self.dev.pill_bg_brush },
                    );
                    if mhov {
                        self.draw_control_feedback(
                            &mrc,
                            super::ControlFeedbackState { hovered: true, pressed: mprs, disabled: false, focused: false },
                        );
                    } else if m.active {
                        dc.DrawRoundedRectangle(&mrc, &self.dev.accent_brush, 0.75, None);
                    } else {
                        dc.DrawRoundedRectangle(&mrc, &self.dev.border_brush, 0.55, None);
                    }
                    let cx = (l + r) * 0.5;
                    let cy = (t + b) * 0.5 + mdy;
                    if m.id == "network_dual" {
                        // Unified single pill containing BOTH Ethernet + Wi-Fi icons side-by-side!
                        self.draw_ethernet_icon(cx - 8.5, cy, 12.0, &self.dev.text_brush);
                        self.draw_wifi_icon(cx + 8.5, cy, 12.0, &self.dev.text_brush);
                    } else if m.id == "usb" {
                        self.draw_usb_icon(cx, cy, 13.0, &self.dev.text_brush);
                    } else if m.id == "volume" {
                        let is_muted = m.label.starts_with('🔇');
                        let _ = self.draw_luma_icon(if is_muted { "volume_muted" } else { "volume" }, l + 13.0, cy, 12.5, &self.dev.text_brush);
                        let pct_txt = m.label.trim_start_matches(['🔊', '🔇', ' ']);
                        let pu: Vec<u16> = pct_txt.encode_utf16().collect();
                        dc.DrawText(&pu, &self.typo.dock_format, &D2D_RECT_F { left: l + 22.0, top: t + mdy, right: r - 4.0, bottom: b + mdy }, &self.dev.text_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                    } else if m.id == "live_activity" {
                        if m.active {
                            if let Ok(bg_y) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.98, g: 0.72, b: 0.14, a: 0.28 }, None) {
                                dc.FillRoundedRectangle(&mrc, &bg_y);
                            }
                            if let Ok(rim_y) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 0.78, b: 0.22, a: 0.92 }, None) {
                                dc.DrawRoundedRectangle(&mrc, &rim_y, 1.15, None);
                                let outer = D2D1_ELLIPSE {
                                    point: { let mut p = D2D1_ELLIPSE::default().point; p.X = cx; p.Y = cy; p },
                                    radiusX: 6.2,
                                    radiusY: 6.2,
                                };
                                let core = D2D1_ELLIPSE {
                                    point: { let mut p = D2D1_ELLIPSE::default().point; p.X = cx; p.Y = cy; p },
                                    radiusX: 3.1,
                                    radiusY: 3.1,
                                };
                                dc.DrawEllipse(&outer, &rim_y, 1.25, None);
                                dc.FillEllipse(&core, &rim_y);
                            }
                        } else {
                            let ring = D2D1_ELLIPSE {
                                point: { let mut p = D2D1_ELLIPSE::default().point; p.X = cx; p.Y = cy; p },
                                radiusX: 5.5,
                                radiusY: 5.5,
                            };
                            let core = D2D1_ELLIPSE {
                                point: { let mut p = D2D1_ELLIPSE::default().point; p.X = cx; p.Y = cy; p },
                                radiusX: 2.4,
                                radiusY: 2.4,
                            };
                            dc.DrawEllipse(&ring, &self.dev.muted_brush, 1.2, None);
                            if let Ok(dot_y) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.98, g: 0.76, b: 0.24, a: 0.85 }, None) {
                                dc.FillEllipse(&core, &dot_y);
                            } else {
                                dc.FillEllipse(&core, &self.dev.text_brush);
                            }
                        }
                    } else if m.id == "wifi" {
                        self.draw_wifi_icon(cx, cy, 13.0, &self.dev.text_brush);
                    } else if m.id == "ethernet" {
                        self.draw_ethernet_icon(cx, cy, 13.0, &self.dev.text_brush);
                    } else if m.id == "bluetooth" {
                        self.draw_bluetooth_icon(cx, cy, 13.0, &self.dev.text_brush);
                    } else if m.id == "monitor" && m.width_dip <= 32.0 {
                        // Compact single-icon telemetry meter (3 crisp vertical activity bars)
                        let b1 = D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: cx - 5.5, top: cy - 1.0, right: cx - 3.0, bottom: cy + 5.0 }, radiusX: 1.0, radiusY: 1.0 };
                        let b2 = D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: cx - 1.2, top: cy - 5.0, right: cx + 1.3, bottom: cy + 5.0 }, radiusX: 1.0, radiusY: 1.0 };
                        let b3 = D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: cx + 3.0, top: cy - 2.8, right: cx + 5.5, bottom: cy + 5.0 }, radiusX: 1.0, radiusY: 1.0 };
                        dc.FillRoundedRectangle(&b1, &self.dev.accent_brush);
                        dc.FillRoundedRectangle(&b2, &self.dev.text_brush);
                        dc.FillRoundedRectangle(&b3, &self.dev.accent_brush);
                    } else if m.id == "ime" {
                        // Crisp vector keyboard-cap IME icon with mode/engine glyph centered inside
                        let cap = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: cx - 7.5, top: cy - 6.5, right: cx + 7.5, bottom: cy + 6.5 },
                            radiusX: 3.0,
                            radiusY: 3.0,
                        };
                        dc.DrawRoundedRectangle(&cap, &self.dev.muted_brush, 1.15, None);
                        let lbl_u16: Vec<u16> = m.label.encode_utf16().collect();
                        dc.DrawText(&lbl_u16, &self.typo.dock_format, &cap.rect, &self.dev.text_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                    } else if m.id == "show_desktop" {
                        // Crisp Windows-style Show Desktop vertical bar + desktop frame
                        let frame = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: cx - 5.5, top: cy - 4.5, right: cx + 5.5, bottom: cy + 4.5 },
                            radiusX: 1.5,
                            radiusY: 1.5,
                        };
                        dc.DrawRoundedRectangle(&frame, &self.dev.text_brush, 1.2, None);
                        dc.FillRectangle(
                            &D2D_RECT_F { left: cx + 2.5, top: cy - 4.0, right: cx + 5.0, bottom: cy + 4.0 },
                            &self.dev.accent_brush,
                        );
                    } else {
                        let lbl_u16: Vec<u16> = m.label.encode_utf16().collect();
                        dc.DrawText(
                            &lbl_u16,
                            &self.typo.dock_format,
                            &D2D_RECT_F { left: l + 1.0, top: t + mdy, right: r - 1.0, bottom: b + mdy },
                            &self.dev.text_brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                    if m.badge_count > 0 {
                        let dot = D2D1_ELLIPSE {
                            point: { let mut p = D2D1_ELLIPSE::default().point; p.X = r - 5.5; p.Y = t + 5.5; p },
                            radiusX: 3.0,
                            radiusY: 3.0,
                        };
                        dc.FillEllipse(&dot, &self.dev.accent_brush);
                    }
                }

                if use_fade_layer { dc.PopLayer(); }
                dc.EndDraw(None, None).map_err(|e| self.dev.map_present_error(e.code().0))?;
                dc.SetTarget(None);
                let _ = surface.swap_chain.Present(0, DXGI_PRESENT(0));
            }
            Ok(())
        }

        pub fn render_topbar(
            &self,
            surface: &WindowSurface,
            focus_title: &str,
            clock_text: &str,
            meta_text: &str,
            active_icon_key: Option<u64>,
            pinned_controls: &[PinnedControlVisual],
            tray_items: &[TrayIconVisual],
            folded_tray_count: usize,
            telemetry: &TopbarTelemetryVisual,
            privacy: &TopbarPrivacyVisual,
            show_input_tools: bool,
            ime_mode_label: &str,
            ime_label: &str,
            hovered_hit: TopbarControlHit,
            overflow_open: bool,
            cc_active: bool,
            clock_active: bool,
            show_notification_center: bool,
            notif_active: bool,
            notif_unread_count: usize,
        ) -> Result<(), GpuError> {
            let scale = 96.0 / surface.dpi.max(96.0);
            let w = surface.width_px as f32 * scale;
            let h = surface.height_px as f32 * scale;

            let title_utf16: Vec<u16> = focus_title.encode_utf16().collect();
            let clock_utf16: Vec<u16> = clock_text.encode_utf16().collect();
            let meta_utf16: Vec<u16> = meta_text.encode_utf16().collect();

            unsafe {
                let dc = &self.dev.d2d_context;
                dc.SetTarget(&surface.target_bitmap);
                dc.SetDpi(surface.dpi, surface.dpi);
                dc.BeginDraw();
                dc.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));

                let border_rect = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: 0.5,
                        top: 0.5,
                        right: (w - 0.5).max(1.0),
                        bottom: (h - 0.5).max(1.0),
                    },
                    radiusX: 7.5,
                    radiusY: 7.5,
                };
                self.draw_glass_panel(&border_rect, 1.0);
                let _ = active_icon_key;

                // 1. Far-left Start pill
                let start_pill = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: 10.0,
                        top: 5.0,
                        right: 76.0,
                        bottom: (h - 5.0).max(10.0),
                    },
                    radiusX: 6.0,
                    radiusY: 6.0,
                };
                let start_hov = hovered_hit == TopbarControlHit::StartPill;
                let start_prs = start_hov && super::shell_pointer_pressed();
                let start_dy = if start_prs { 1.0 } else { 0.0 };
                dc.FillRoundedRectangle(&start_pill, &self.dev.pill_bg_brush);
                if start_hov {
                    self.draw_control_feedback(
                        &start_pill,
                        super::ControlFeedbackState {
                            hovered: true,
                            pressed: start_prs,
                            disabled: false,
                            focused: false,
                        },
                    );
                } else {
                    dc.DrawRoundedRectangle(&start_pill, &self.dev.border_brush, 0.6, None);
                }
                // Textured obsidian-black Windows 11 4-pane logo (13x13 DIP)
                self.draw_obsidian_win11_logo(24.0, h * 0.5 + start_dy, 13.0, start_hov);
                let start_lbl: Vec<u16> = "开始".encode_utf16().collect();
                dc.DrawText(
                    &start_lbl,
                    &self.typo.dock_format,
                    &D2D_RECT_F {
                        left: 34.0,
                        top: 4.0 + start_dy,
                        right: 74.0,
                        bottom: (h - 4.0).max(10.0) + start_dy,
                    },
                    &self.dev.text_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );

                // 3. Compute structured right-side layout v3
                let mon_w_dip = if telemetry.visible && !telemetry.label.is_empty() {
                    let est = (telemetry.label.chars().count() as f32) * 6.8 + 44.0;
                    est.clamp(84.0, 210.0)
                } else {
                    0.0
                };
                let priv_w_dip = if privacy.active { 30.0 } else { 0.0 };
                let lay = compute_topbar_right_layout_v3(
                    w,
                    h,
                    tray_items.len(),
                    folded_tray_count,
                    pinned_controls.len(),
                    show_input_tools,
                    mon_w_dip,
                    priv_w_dip,
                    show_notification_center,
                );

                // Minimal middle hover hint (only when non-empty and enough room)
                let mid_left = 86.0;
                let mid_right = lay
                    .privacy
                    .map(|r| r.0 - 10.0)
                    .or_else(|| lay.monitor.map(|r| r.0 - 10.0))
                    .or_else(|| lay.overflow.map(|r| r.0 - 10.0))
                    .or_else(|| lay.tray_slots.first().map(|r| r.0 - 10.0))
                    .or_else(|| lay.pen.map(|r| r.0 - 10.0))
                    .or_else(|| lay.pinned_slots.first().map(|r| r.0 - 10.0))
                    .unwrap_or(lay.volume.0 - 10.0);
                if !title_utf16.is_empty() && mid_right - mid_left >= 90.0 {
                    dc.DrawText(
                        &title_utf16,
                        &self.typo.title_format,
                        &D2D_RECT_F {
                            left: mid_left,
                            top: 4.0,
                            right: mid_right,
                            bottom: (h - 4.0).max(10.0),
                        },
                        &self.dev.muted_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }

                // 3b. Live Privacy / Activity Pure-Icon Badge on the RIGHT side with breathing animation
                if let Some((pl, pt, pr, pb)) = lay.privacy
                    && privacy.active
                {
                    let pulse = privacy.pulse_alpha.clamp(0.25, 1.0);
                    let hov = privacy.hovered || hovered_hit == TopbarControlHit::PrivacyCapsule;
                    let cap_rc = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: pl, top: pt, right: pr, bottom: pb },
                        radiusX: 7.0,
                        radiusY: 7.0,
                    };
                    let (r, g, b) = if privacy.is_critical { (0.96, 0.32, 0.32) } else { (0.98, 0.57, 0.24) };
                    let bg_col = D2D1_COLOR_F { r, g, b, a: (0.14 + 0.22 * pulse) + if hov { 0.10 } else { 0.0 } };
                    let bd_col = D2D1_COLOR_F { r, g, b, a: (0.42 + 0.45 * pulse).min(0.95) };
                    let dot_col = D2D1_COLOR_F { r, g, b, a: (0.55 + 0.45 * pulse).min(1.0) };
                    if let Ok(bg_b) = dc.CreateSolidColorBrush(&bg_col, None) {
                        dc.FillRoundedRectangle(&cap_rc, &bg_b);
                    }
                    if let Ok(bd_b) = dc.CreateSolidColorBrush(&bd_col, None) {
                        dc.DrawRoundedRectangle(&cap_rc, &bd_b, if hov { 1.3 } else { 1.0 }, None);
                    }
                    let icon_str = if privacy.glyph.is_empty() { "🎙" } else { privacy.glyph.as_str() };
                    let g_u16: Vec<u16> = icon_str.encode_utf16().collect();
                    dc.DrawText(
                        &g_u16,
                        &self.typo.dock_format,
                        &cap_rc.rect,
                        &self.dev.text_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                    if let Ok(dot_b) = dc.CreateSolidColorBrush(&dot_col, None) {
                        let dot_rc = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: pr - 6.5, top: pt + 2.0, right: pr - 2.0, bottom: pt + 6.5 },
                            radiusX: 2.25,
                            radiusY: 2.25,
                        };
                        dc.FillRoundedRectangle(&dot_rc, &dot_b);
                    }
                }

                // 4. System Monitor Capsule (CPU/RAM/Net + mini sparkline)
                if let Some((ml, mt, mr, mb)) = lay.monitor {
                    let mon_rc = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: ml, top: mt, right: mr, bottom: mb },
                        radiusX: 6.5,
                        radiusY: 6.5,
                    };
                    let mon_hov = telemetry.hovered || hovered_hit == TopbarControlHit::MonitorPill;
                    let mon_brush = if telemetry.active {
                        &self.dev.pill_active_brush
                    } else {
                        &self.dev.pill_bg_brush
                    };
                    dc.FillRoundedRectangle(&mon_rc, mon_brush);
                    if mon_hov {
                        self.draw_control_feedback(
                            &mon_rc,
                            super::ControlFeedbackState {
                                hovered: true,
                                pressed: super::shell_pointer_pressed(),
                                disabled: false,
                                focused: false,
                            },
                        );
                    } else {
                        dc.DrawRoundedRectangle(
                            &mon_rc,
                            if telemetry.active { &self.dev.accent_brush } else { &self.dev.border_brush },
                            0.7,
                            None,
                        );
                    }
                    let m_u16: Vec<u16> = telemetry.label.encode_utf16().collect();
                    dc.DrawText(
                        &m_u16,
                        &self.typo.dock_format,
                        &D2D_RECT_F {
                            left: ml + 6.0,
                            top: mt,
                            right: (mr - 32.0).max(ml + 20.0),
                            bottom: mb,
                        },
                        &self.dev.text_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                    let sp_l = (mr - 29.0).max(ml + 4.0);
                    let sp_w = 22.0f32;
                    let sp_t = mt + 4.0;
                    let sp_h = (mb - mt - 8.0).max(4.0);
                    for i in 0..10 {
                        let bh = (sp_h * (telemetry.cpu_history[i] as f32 / 100.0).clamp(0.12, 1.0)).max(2.0);
                        let bx = sp_l + (i as f32) * (sp_w / 10.0);
                        let bar_rc = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: bx, top: sp_t + sp_h - bh, right: bx + 1.6, bottom: sp_t + sp_h },
                            radiusX: 0.8,
                            radiusY: 0.8,
                        };
                        dc.FillRoundedRectangle(&bar_rc, &self.dev.accent_brush);
                    }
                }

                // 5. Dual-tier Tray: Collapsed Overflow (^ +N) + Exposed Tray Icons
                if let Some((ol, ot, or, ob)) = lay.overflow {
                    let ov_rc = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: ol, top: ot, right: or, bottom: ob },
                        radiusX: 5.0,
                        radiusY: 5.0,
                    };
                    let ov_hov = hovered_hit == TopbarControlHit::OverflowButton;
                    dc.FillRoundedRectangle(
                        &ov_rc,
                        if overflow_open { &self.dev.pill_active_brush } else { &self.dev.pill_bg_brush },
                    );
                    if ov_hov {
                        self.draw_control_feedback(
                            &ov_rc,
                            super::ControlFeedbackState {
                                hovered: true,
                                pressed: super::shell_pointer_pressed(),
                                disabled: false,
                                focused: false,
                            },
                        );
                    }
                    let _ = folded_tray_count;
                    self.draw_chevron_icon(
                        (ol + or) * 0.5,
                        (ot + ob) * 0.5,
                        12.0,
                        !overflow_open,
                        &self.dev.text_brush,
                    );
                }

                for (i, &(l, t, r, b)) in lay.tray_slots.iter().enumerate() {
                    let Some(item) = tray_items.get(i) else { break; };
                    let slot_rc = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: l, top: t, right: r, bottom: b },
                        radiusX: 5.0,
                        radiusY: 5.0,
                    };
                    if item.hovered || hovered_hit == TopbarControlHit::TrayIcon(i) {
                        self.draw_control_feedback(
                            &slot_rc,
                            super::ControlFeedbackState {
                                hovered: true,
                                pressed: super::shell_pointer_pressed(),
                                disabled: false,
                                focused: false,
                            },
                        );
                    }
                    let icon_sz = 16.0f32;
                    let ix = l + ((r - l) - icon_sz) * 0.5;
                    let iy = t + ((b - t) - icon_sz) * 0.5;
                    if let Some(bmp) = item.icon_key.and_then(|k| self.icon_cache.borrow().get(&k).cloned()) {
                        dc.DrawBitmap(
                            &bmp,
                            Some(&D2D_RECT_F { left: ix, top: iy, right: ix + icon_sz, bottom: iy + icon_sz }),
                            1.0,
                            D2D1_INTERPOLATION_MODE_LINEAR,
                            None,
                            None,
                        );
                    } else {
                        let ch_u16: Vec<u16> = item.label.chars().take(1).collect::<String>().encode_utf16().collect();
                        dc.DrawText(
                            &ch_u16,
                            &self.typo.dock_format,
                            &slot_rc.rect,
                            &self.dev.text_brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                }

                // 6. Input & Pen Tools: [Pen] [TouchKB] [IME]
                let draw_small_btn = |rc_opt: Option<(f32, f32, f32, f32)>, glyph: &str, hit: TopbarControlHit| {
                    if let Some((l, t, r, b)) = rc_opt {
                        let rr = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: l, top: t, right: r, bottom: b },
                            radiusX: 5.5,
                            radiusY: 5.5,
                        };
                        if hovered_hit == hit {
                            self.draw_control_feedback(
                                &rr,
                                super::ControlFeedbackState {
                                    hovered: true,
                                    pressed: super::shell_pointer_pressed(),
                                    disabled: false,
                                    focused: false,
                                },
                            );
                        }
                        let g_u16: Vec<u16> = glyph.encode_utf16().collect();
                        dc.DrawText(
                            &g_u16,
                            &self.typo.dock_format,
                            &rr.rect,
                            &self.dev.text_brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                };
                draw_small_btn(lay.pen, "✎", TopbarControlHit::PenButton);
                draw_small_btn(lay.touch_kb, "⌨", TopbarControlHit::TouchKeyboardButton);
                draw_small_btn(lay.ime_mode, ime_mode_label, TopbarControlHit::ImeModeButton);
                draw_small_btn(lay.ime, ime_label, TopbarControlHit::ImeButton);

                // 7. Pinned Controls Zone
                for (i, &(l, t, r, b)) in lay.pinned_slots.iter().enumerate() {
                    let Some(pc) = pinned_controls.get(i) else { break; };
                    let prc = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: l, top: t, right: r, bottom: b },
                        radiusX: 6.0,
                        radiusY: 6.0,
                    };
                    let pc_hov = pc.hovered || hovered_hit == TopbarControlHit::PinnedControl(i);
                    if pc.active {
                        dc.FillRoundedRectangle(&prc, &self.dev.pill_active_brush);
                        dc.DrawRoundedRectangle(&prc, &self.dev.accent_brush, 0.7, None);
                    } else {
                        dc.FillRoundedRectangle(&prc, &self.dev.pill_bg_brush);
                    }
                    if pc_hov {
                        self.draw_control_feedback(
                            &prc,
                            super::ControlFeedbackState {
                                hovered: true,
                                pressed: super::shell_pointer_pressed(),
                                disabled: false,
                                focused: false,
                            },
                        );
                    }
                    let pcx = (l + r) * 0.5;
                    let pcy = (t + b) * 0.5;
                    if pc.id == "wifi" {
                        self.draw_wifi_icon(pcx, pcy, 13.0, &self.dev.text_brush);
                    } else if pc.id == "ethernet" {
                        self.draw_ethernet_icon(pcx, pcy, 13.0, &self.dev.text_brush);
                    } else if pc.id == "bluetooth" {
                        self.draw_bluetooth_icon(pcx, pcy, 13.0, &self.dev.text_brush);
                    } else {
                        let g_u16: Vec<u16> = pc.glyph.encode_utf16().collect();
                        dc.DrawText(
                            &g_u16,
                            &self.typo.dock_format,
                            &prc.rect,
                            &self.dev.text_brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                }

                // 8. Standalone Volume Pill
                let meta_pill = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F { left: lay.volume.0, top: lay.volume.1, right: lay.volume.2, bottom: lay.volume.3 },
                    radiusX: 6.5,
                    radiusY: 6.5,
                };
                let meta_hov = hovered_hit == TopbarControlHit::MetaPill;
                let meta_prs = meta_hov && super::shell_pointer_pressed();
                let meta_dy = if meta_prs { 1.0 } else { 0.0 };
                dc.FillRoundedRectangle(&meta_pill, &self.dev.pill_bg_brush);
                if meta_hov {
                    self.draw_control_feedback(
                        &meta_pill,
                        super::ControlFeedbackState {
                            hovered: true,
                            pressed: meta_prs,
                            disabled: false,
                            focused: false,
                        },
                    );
                } else {
                    dc.DrawRoundedRectangle(&meta_pill, &self.dev.border_brush, 0.6, None);
                }
                let meta_txt_rc = D2D_RECT_F {
                    left: meta_pill.rect.left,
                    top: meta_pill.rect.top + meta_dy,
                    right: meta_pill.rect.right,
                    bottom: meta_pill.rect.bottom + meta_dy,
                };
                dc.DrawText(
                    &meta_utf16,
                    &self.typo.dock_format,
                    &meta_txt_rc,
                    &self.dev.text_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );

                // 9. Control Center Toggle Button
                let cc_pill = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: lay.control_center.0,
                        top: lay.control_center.1,
                        right: lay.control_center.2,
                        bottom: lay.control_center.3,
                    },
                    radiusX: 6.5,
                    radiusY: 6.5,
                };
                let cc_hov = hovered_hit == TopbarControlHit::ControlCenterPill;
                let cc_prs = cc_hov && super::shell_pointer_pressed();
                let cc_dy = if cc_prs { 1.0 } else { 0.0 };
                dc.FillRoundedRectangle(
                    &cc_pill,
                    if cc_active { &self.dev.pill_active_brush } else { &self.dev.pill_bg_brush },
                );
                if cc_hov {
                    self.draw_control_feedback(
                        &cc_pill,
                        super::ControlFeedbackState {
                            hovered: true,
                            pressed: cc_prs,
                            disabled: false,
                            focused: false,
                        },
                    );
                } else {
                    dc.DrawRoundedRectangle(
                        &cc_pill,
                        if cc_active { &self.dev.accent_brush } else { &self.dev.border_brush },
                        0.7,
                        None,
                    );
                }
                let cc_txt_rc = D2D_RECT_F {
                    left: cc_pill.rect.left,
                    top: cc_pill.rect.top + cc_dy,
                    right: cc_pill.rect.right,
                    bottom: cc_pill.rect.bottom + cc_dy,
                };
                let cc_u16: Vec<u16> = "⊞".encode_utf16().collect();
                dc.DrawText(
                    &cc_u16,
                    &self.typo.dock_format,
                    &cc_txt_rc,
                    &self.dev.text_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );

                // 9b. Independent Notification Center Bell Button (right next to Control Center)
                if let Some((nl, nt, nr, nb)) = lay.notification {
                    let n_pill = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: nl, top: nt, right: nr, bottom: nb },
                        radiusX: 6.5,
                        radiusY: 6.5,
                    };
                    let n_hov = hovered_hit == TopbarControlHit::NotificationButton;
                    let n_prs = n_hov && super::shell_pointer_pressed();
                    let n_dy = if n_prs { 1.0 } else { 0.0 };
                    dc.FillRoundedRectangle(
                        &n_pill,
                        if notif_active { &self.dev.pill_active_brush } else { &self.dev.pill_bg_brush },
                    );
                    if n_hov {
                        self.draw_control_feedback(
                            &n_pill,
                            super::ControlFeedbackState {
                                hovered: true,
                                pressed: n_prs,
                                disabled: false,
                                focused: false,
                            },
                        );
                    } else {
                        dc.DrawRoundedRectangle(
                            &n_pill,
                            if notif_active { &self.dev.accent_brush } else { &self.dev.border_brush },
                            0.7,
                            None,
                        );
                    }
                    let n_txt_rc = D2D_RECT_F {
                        left: n_pill.rect.left,
                        top: n_pill.rect.top + n_dy,
                        right: n_pill.rect.right,
                        bottom: n_pill.rect.bottom + n_dy,
                    };
                    let bell_u16: Vec<u16> = "🔔".encode_utf16().collect();
                    dc.DrawText(
                        &bell_u16,
                        &self.typo.dock_format,
                        &n_txt_rc,
                        &self.dev.text_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                    if notif_unread_count > 0
                        && let Ok(dot_b) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.96, g: 0.34, b: 0.34, a: 1.0 }, None)
                    {
                        let mut pt = D2D1_ELLIPSE::default().point;
                        pt.X = nr - 5.5;
                        pt.Y = nt + 5.5;
                        dc.FillEllipse(&D2D1_ELLIPSE { point: pt, radiusX: 2.8, radiusY: 2.8 }, &dot_b);
                    }
                }

                // 10. Clock Pill (Far Right)
                let clock_pill = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F { left: lay.clock.0, top: lay.clock.1, right: lay.clock.2, bottom: lay.clock.3 },
                    radiusX: 6.5,
                    radiusY: 6.5,
                };
                let clk_hov = hovered_hit == TopbarControlHit::ClockPill;
                let clk_prs = clk_hov && super::shell_pointer_pressed();
                let clk_dy = if clk_prs { 1.0 } else { 0.0 };
                dc.FillRoundedRectangle(
                    &clock_pill,
                    if clock_active { &self.dev.pill_active_brush } else { &self.dev.pill_bg_brush },
                );
                if clk_hov {
                    self.draw_control_feedback(
                        &clock_pill,
                        super::ControlFeedbackState {
                            hovered: true,
                            pressed: clk_prs,
                            disabled: false,
                            focused: false,
                        },
                    );
                } else {
                    dc.DrawRoundedRectangle(
                        &clock_pill,
                        if clock_active { &self.dev.accent_brush } else { &self.dev.border_brush },
                        0.6,
                        None,
                    );
                }
                let clk_txt_rc = D2D_RECT_F {
                    left: clock_pill.rect.left,
                    top: clock_pill.rect.top + clk_dy,
                    right: clock_pill.rect.right,
                    bottom: clock_pill.rect.bottom + clk_dy,
                };
                dc.DrawText(
                    &clock_utf16,
                    &self.typo.dock_format,
                    &clk_txt_rc,
                    &self.dev.text_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );

                dc.EndDraw(None, None).map_err(|e| self.dev.map_present_error(e.code().0))?;
                dc.SetTarget(None);

                let hr = surface.swap_chain.Present(0, DXGI_PRESENT(0));
                if hr.is_err() {
                    return Err(self.dev.map_present_error(hr.0));
                }
                let _ = self.dev.dcomp_device.Commit();
            }
            Ok(())
        }

        pub fn render_tray_overflow(
            &self,
            surface: &WindowSurface,
            items: &[TrayIconVisual],
            cursor_dip: Option<(f32, f32)>,
            open_progress: f32,
        ) -> Result<(), GpuError> {
            let scale = 96.0 / surface.dpi.max(96.0);
            let w = surface.width_px as f32 * scale;
            let full_h = surface.height_px as f32 * scale;
            let p = open_progress.clamp(0.0, 1.0);
            let vis_h = (full_h * p).max(2.0);

            unsafe {
                let dc = &self.dev.d2d_context;
                dc.SetTarget(&surface.target_bitmap);
                dc.SetDpi(surface.dpi, surface.dpi);
                dc.BeginDraw();
                dc.Clear(Some(&D2D1_COLOR_F {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 0.0,
                }));

                if p > 0.05 {
                    let clip_rc = D2D_RECT_F {
                        left: 0.0,
                        top: 0.0,
                        right: w,
                        bottom: vis_h,
                    };
                    dc.PushAxisAlignedClip(&clip_rc, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);

                    let panel = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: 0.5,
                            top: 0.5,
                            right: (w - 0.5).max(1.0),
                            bottom: (vis_h - 0.5).max(1.5),
                        },
                        radiusX: 10.0,
                        radiusY: 10.0,
                    };
                    self.draw_obsidian_panel(&panel, 1.0, 0.94);
                    self.draw_panel_cursor_glow(&panel, cursor_dip);

                    let stride = TRAY_OVERFLOW_CELL_DIP + TRAY_OVERFLOW_GAP_DIP;
                    for (idx, item) in items.iter().take(TRAY_OVERFLOW_MAX_ITEMS).enumerate() {
                        let col = idx % TRAY_OVERFLOW_COLS;
                        let row = idx / TRAY_OVERFLOW_COLS;
                        let cx0 = TRAY_OVERFLOW_PAD_DIP + (col as f32) * stride;
                        let cy0 = TRAY_OVERFLOW_PAD_DIP + (row as f32) * stride;
                        let cell_rect = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: cx0,
                                top: cy0,
                                right: cx0 + TRAY_OVERFLOW_CELL_DIP,
                                bottom: cy0 + TRAY_OVERFLOW_CELL_DIP,
                            },
                            radiusX: 8.0,
                            radiusY: 8.0,
                        };
                        if item.hovered {
                            self.draw_control_feedback(
                                &cell_rect,
                                super::ControlFeedbackState {
                                    hovered: true,
                                    pressed: super::shell_pointer_pressed(),
                                    disabled: false,
                                    focused: false,
                                },
                            );
                        } else {
                            dc.FillRoundedRectangle(&cell_rect, &self.dev.pill_bg_brush);
                        }
                        self.draw_reveal_highlight(&cell_rect, cursor_dip, 76.0, 0.16, 0.52);
                        let icon_sz = 22.0f32;
                        let pad_ic = (TRAY_OVERFLOW_CELL_DIP - icon_sz) * 0.5;
                        let ic_rc = D2D_RECT_F {
                            left: cx0 + pad_ic,
                            top: cy0 + pad_ic,
                            right: cx0 + pad_ic + icon_sz,
                            bottom: cy0 + pad_ic + icon_sz,
                        };
                        if !self.draw_cached_icon(item.icon_key, &ic_rc, p) {
                            let ch_str = item
                                .label
                                .trim()
                                .chars()
                                .next()
                                .map(|c| c.to_uppercase().to_string())
                                .unwrap_or_else(|| "?".to_string());
                            let ch_u16: Vec<u16> = ch_str.encode_utf16().collect();
                            dc.DrawText(
                                &ch_u16,
                                &self.typo.dock_format,
                                &cell_rect.rect,
                                &self.dev.text_brush,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                    }

                    // Footer hover tooltip strip showing full app name/tooltip on hover
                    let footer_top = (full_h - TRAY_OVERFLOW_FOOTER_H_DIP).max(TRAY_OVERFLOW_PAD_DIP);
                    let div_rc = D2D_RECT_F {
                        left: TRAY_OVERFLOW_PAD_DIP,
                        top: footer_top,
                        right: (w - TRAY_OVERFLOW_PAD_DIP).max(TRAY_OVERFLOW_PAD_DIP + 1.0),
                        bottom: footer_top + 1.0,
                    };
                    dc.FillRectangle(&div_rc, &self.dev.pill_bg_brush);
                    let hovered_label = items
                        .iter()
                        .take(TRAY_OVERFLOW_MAX_ITEMS)
                        .find(|it| it.hovered)
                        .map(|it| {
                            let t = it.label.trim();
                            if t.is_empty() { "未命名托盘图标" } else { t }
                        });
                    let (footer_text, footer_brush) = match hovered_label {
                        Some(name) => (name, &self.dev.text_brush),
                        None => ("悬停查看名称 · 右键菜单 · 拖出固定", &self.dev.muted_brush),
                    };
                    let footer_u16: Vec<u16> = footer_text.encode_utf16().collect();
                    let footer_rc = D2D_RECT_F {
                        left: TRAY_OVERFLOW_PAD_DIP,
                        top: footer_top + 2.0,
                        right: (w - TRAY_OVERFLOW_PAD_DIP).max(TRAY_OVERFLOW_PAD_DIP + 1.0),
                        bottom: (full_h - 3.0).max(footer_top + 4.0),
                    };
                    dc.DrawText(
                        &footer_u16,
                        &self.typo.dock_format,
                        &footer_rc,
                        footer_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );

                    dc.PopAxisAlignedClip();
                }

                dc.EndDraw(None, None)
                    .map_err(|e| self.dev.map_present_error(e.code().0))?;
                dc.SetTarget(None);

                let hr = surface.swap_chain.Present(0, DXGI_PRESENT(0));
                if hr.is_err() {
                    return Err(self.dev.map_present_error(hr.0));
                }
                let _ = self.dev.dcomp_device.Commit();
            }
            Ok(())
        }


        /// Renders the Stage F obsidian-glass Clock & Quick Calendar Popover with top-edge
        /// height fold/unfold spring animation (`open_progress` 0.0 -> 1.0).
        #[allow(clippy::too_many_arguments)]
        /// Renders the standalone Obsidian Volume & Audio Output Device Switcher Popover.
        #[allow(clippy::too_many_arguments)]
        pub fn render_volume_popup(
            &self,
            surface: &WindowSurface,
            volume: f32,
            muted: bool,
            devices: &[VolumeDeviceVisual],
            mixer_expanded: bool,
            mixer_progress: f32,
            sessions: &[VolumeSessionVisual],
            mixer_scroll: usize,
            visible_mixer_rows: usize,
            hovered_action: VolumePopupAction,
            pressed: bool,
            cursor_dip: Option<(f32, f32)>,
            open_progress: f32,
        ) -> Result<(), GpuError> {
            let scale = 96.0 / surface.dpi.max(96.0);
            let w = surface.width_px as f32 * scale;
            let full_h = surface.height_px as f32 * scale;
            let p = open_progress.clamp(0.0, 1.0);
            let mp = mixer_progress.clamp(0.0, 1.0);
            let collapsed_h = compute_volume_popup_height_dip_v2(devices.len(), false, 0, full_h).0;
            let current_h = collapsed_h + (full_h - collapsed_h).max(0.0) * mp;
            let vis_h = (current_h * p).max(2.0);
            let vol = volume.clamp(0.0, 1.0);

            unsafe {
                let dc = &self.dev.d2d_context;
                dc.SetTarget(&surface.target_bitmap);
                dc.SetDpi(surface.dpi, surface.dpi);
                dc.BeginDraw();
                dc.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));

                if p > 0.05 {
                    let from_bot = self.open_from_bottom.get();
                    let clip_top = if from_bot { (full_h - vis_h).max(0.0) } else { 0.0 };
                    let clip_bot = if from_bot { full_h } else { vis_h };
                    let clip_rc = D2D_RECT_F { left: 0.0, top: clip_top, right: w, bottom: clip_bot };
                    dc.PushAxisAlignedClip(&clip_rc, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);

                    let panel = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: 0.5,
                            top: if from_bot { (clip_top + 0.5).min((full_h - 1.5).max(0.5)) } else { 0.5 },
                            right: (w - 0.5).max(1.0),
                            bottom: (clip_bot - 0.5).max(1.5),
                        },
                        radiusX: 16.0,
                        radiusY: 16.0,
                    };
                    self.draw_obsidian_panel(&panel, 1.0, 0.94);
                    self.draw_panel_cursor_glow(&panel, cursor_dip);

                    let pad = VOLUME_POPUP_PAD_DIP;
                    let show_back = self.show_back_arrow.get();
                    if show_back {
                        let back_rc = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: pad, top: 10.0, right: pad + 26.0, bottom: 36.0 },
                            radiusX: 7.0,
                            radiusY: 7.0,
                        };
                        let bhov = matches!(hovered_action, VolumePopupAction::BackToControlCenter);
                        self.draw_fluent_button(&back_rc, bhov, false, pressed);
                        let _ = self.draw_luma_icon("back", pad + 13.0, 23.0, 12.5, &self.dev.text_brush);
                    }
                    let hdr: Vec<u16> = "音量与输出设备".encode_utf16().collect();
                    dc.DrawText(
                        &hdr,
                        &self.typo.title_format,
                        &D2D_RECT_F { left: if show_back { pad + 32.0 } else { pad + 2.0 }, top: 12.0, right: w - 64.0, bottom: 36.0 },
                        &self.dev.text_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                    let pct = if muted { "静音".to_string() } else { format!("{}%", (vol * 100.0).round() as u32) };
                    let pct_u16: Vec<u16> = pct.encode_utf16().collect();
                    dc.DrawText(
                        &pct_u16,
                        &self.typo.meta_format,
                        &D2D_RECT_F { left: w - 64.0, top: 13.0, right: w - pad - 2.0, bottom: 36.0 },
                        &self.dev.text_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );

                    // Volume slider card (y = 44..102)
                    let card = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: pad, top: 44.0, right: w - pad, bottom: 102.0 },
                        radiusX: 10.0,
                        radiusY: 10.0,
                    };
                    dc.FillRoundedRectangle(&card, &self.dev.pill_bg_brush);
                    dc.DrawRoundedRectangle(&card, &self.dev.border_brush, 0.7, None);

                    let mute_hov = matches!(hovered_action, VolumePopupAction::ToggleMute);
                    let mute_btn = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: pad + 6.0, top: 56.0, right: pad + 40.0, bottom: 90.0 },
                        radiusX: 7.0,
                        radiusY: 7.0,
                    };
                    if mute_hov || muted {
                        dc.FillRoundedRectangle(&mute_btn, &self.dev.pill_hover_brush);
                        dc.DrawRoundedRectangle(&mute_btn, if mute_hov { &self.dev.accent_brush } else { &self.dev.border_brush }, 0.8, None);
                    }
                    let m_lbl: Vec<u16> = if muted { "静音" } else { "声音" }.encode_utf16().collect();
                    dc.DrawText(&m_lbl, &self.typo.dock_format, &mute_btn.rect, if muted { &self.dev.muted_brush } else { &self.dev.text_brush }, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);

                    let (sl, _, sr, _) = volume_popup_slider_rect(w);
                    let cy = 73.0;
                    let track = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: sl, top: cy - 3.0, right: sr, bottom: cy + 3.0 },
                        radiusX: 3.0,
                        radiusY: 3.0,
                    };
                    dc.FillRoundedRectangle(&track, &self.dev.pill_bg_brush);
                    dc.DrawRoundedRectangle(&track, &self.dev.border_brush, 0.6, None);
                    let active_r = if muted { 0.0 } else { vol };
                    let fill_r = sl + (sr - sl) * active_r;
                    if fill_r > sl + 2.0 {
                        let fill = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: sl, top: cy - 3.0, right: fill_r, bottom: cy + 3.0 },
                            radiusX: 3.0,
                            radiusY: 3.0,
                        };
                        dc.FillRoundedRectangle(&fill, &self.dev.accent_brush);
                    }
                    let tr = if matches!(hovered_action, VolumePopupAction::VolumeSlider(_)) { 8.0 } else { 6.5 };
                    let thumb = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: fill_r - tr, top: cy - tr, right: fill_r + tr, bottom: cy + tr },
                        radiusX: tr,
                        radiusY: tr,
                    };
                    dc.FillRoundedRectangle(&thumb, &self.dev.text_brush);
                    dc.DrawRoundedRectangle(&thumb, &self.dev.border_brush, 0.8, None);

                    // Output devices section label
                    let sec_lbl: Vec<u16> = "播放设备（点击切换）".encode_utf16().collect();
                    dc.DrawText(
                        &sec_lbl,
                        &self.typo.dock_format,
                        &D2D_RECT_F { left: pad + 2.0, top: 105.0, right: w - pad, bottom: 121.0 },
                        &self.dev.muted_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );

                    // Device rows
                    let dev_top = 122.0;
                    if devices.is_empty() {
                        let empty: Vec<u16> = "未检测到可用输出设备".encode_utf16().collect();
                        dc.DrawText(
                            &empty,
                            &self.typo.title_format,
                            &D2D_RECT_F { left: pad + 8.0, top: dev_top, right: w - pad - 8.0, bottom: dev_top + 30.0 },
                            &self.dev.muted_brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    } else {
                        for (i, dev) in devices.iter().take(VOLUME_POPUP_MAX_DEVICES).enumerate() {
                            let rt = dev_top + (i as f32) * VOLUME_POPUP_DEV_ROW_H_DIP;
                            let row = D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F { left: pad, top: rt, right: w - pad, bottom: rt + VOLUME_POPUP_DEV_ROW_H_DIP - 4.0 },
                                radiusX: 8.0,
                                radiusY: 8.0,
                            };
                            let hov = dev.hovered || hovered_action == VolumePopupAction::SelectDevice(i);
                            if hov || dev.is_default {
                                dc.FillRoundedRectangle(&row, if hov { &self.dev.pill_hover_brush } else { &self.dev.pill_bg_brush });
                                dc.DrawRoundedRectangle(&row, if dev.is_default || hov { &self.dev.accent_brush } else { &self.dev.border_brush }, if dev.is_default { 0.9 } else { 0.7 }, None);
                            }
                            self.draw_reveal_highlight(&row, cursor_dip, 96.0, 0.15, 0.52);
                            let prefix = if dev.is_default { "✓  " } else { "    " };
                            let line: Vec<u16> = format!("{prefix}{}", dev.name).encode_utf16().collect();
                            dc.DrawText(
                                &line,
                                &self.typo.title_format,
                                &D2D_RECT_F { left: pad + 10.0, top: rt + 3.0, right: w - pad - 10.0, bottom: rt + VOLUME_POPUP_DEV_ROW_H_DIP - 6.0 },
                                if dev.is_default { &self.dev.text_brush } else { &self.dev.muted_brush },
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                    }

                    // Inline Volume Mixer ▼ toggle header
                    let mixer_hdr_top = dev_top + (devices.len().clamp(1, VOLUME_POPUP_MAX_DEVICES) as f32) * VOLUME_POPUP_DEV_ROW_H_DIP + 4.0;
                    let mixer_hdr = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: pad, top: mixer_hdr_top, right: w - pad, bottom: mixer_hdr_top + VOLUME_MIXER_HEADER_H_DIP - 4.0 },
                        radiusX: 8.0,
                        radiusY: 8.0,
                    };
                    let mhov = hovered_action == VolumePopupAction::ToggleMixerExpand;
                    dc.FillRoundedRectangle(
                        &mixer_hdr,
                        if mhov { &self.dev.pill_hover_brush } else if mixer_expanded { &self.dev.pill_active_brush } else { &self.dev.pill_bg_brush },
                    );
                    dc.DrawRoundedRectangle(
                        &mixer_hdr,
                        if mhov || mixer_expanded { &self.dev.accent_brush } else { &self.dev.border_brush },
                        0.75,
                        None,
                    );
                    let arrow = if mixer_expanded { "▲" } else { "▼" };
                    let m_title: Vec<u16> = format!("音量合成器 ({})   {arrow}", sessions.len()).encode_utf16().collect();
                    dc.DrawText(
                        &m_title,
                        &self.typo.dock_format,
                        &mixer_hdr.rect,
                        &self.dev.text_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );

                    // Inline expanded per-app mixer rows (scrolls ONLY when sessions.len() > visible_mixer_rows)
                    if mixer_expanded || mp > 0.02 {
                        let list_top = mixer_hdr_top + VOLUME_MIXER_HEADER_H_DIP + 2.0;
                        if sessions.is_empty() {
                            let empty_m: Vec<u16> = "当前无活动音频应用".encode_utf16().collect();
                            dc.DrawText(
                                &empty_m,
                                &self.typo.dock_format,
                                &D2D_RECT_F { left: pad + 6.0, top: list_top + 6.0, right: w - pad - 6.0, bottom: list_top + 32.0 },
                                &self.dev.muted_brush,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        } else {
                            let (sl, sr) = volume_mixer_slider_rect(w);
                            let vis = visible_mixer_rows.max(1).min(sessions.len());
                            let start = mixer_scroll.min(sessions.len().saturating_sub(vis));
                            for (vi, sess) in sessions.iter().skip(start).take(vis).enumerate() {
                                let real_idx = start + vi;
                                let rt = list_top + (vi as f32) * VOLUME_MIXER_ROW_H_DIP;
                                let row_rc = D2D1_ROUNDED_RECT {
                                    rect: D2D_RECT_F { left: pad, top: rt, right: w - pad, bottom: rt + VOLUME_MIXER_ROW_H_DIP - 4.0 },
                                    radiusX: 8.0,
                                    radiusY: 8.0,
                                };
                                dc.FillRoundedRectangle(&row_rc, &self.dev.pill_bg_brush);
                                dc.DrawRoundedRectangle(&row_rc, &self.dev.border_brush, 0.55, None);

                                let name_u16: Vec<u16> = sess.name.encode_utf16().collect();
                                dc.DrawText(
                                    &name_u16,
                                    &self.typo.dock_format,
                                    &D2D_RECT_F { left: pad + 38.0, top: rt + 2.0, right: w - pad - 44.0, bottom: rt + 18.0 },
                                    &self.dev.text_brush,
                                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                    DWRITE_MEASURING_MODE_NATURAL,
                                );

                                let sm_hov = hovered_action == VolumePopupAction::ToggleSessionMute(real_idx);
                                let sm_rc = D2D1_ROUNDED_RECT {
                                    rect: D2D_RECT_F { left: pad + 4.0, top: rt + 6.0, right: pad + 34.0, bottom: rt + 34.0 },
                                    radiusX: 6.0,
                                    radiusY: 6.0,
                                };
                                if sm_hov || sess.muted {
                                    dc.FillRoundedRectangle(&sm_rc, &self.dev.pill_hover_brush);
                                    dc.DrawRoundedRectangle(&sm_rc, if sm_hov { &self.dev.accent_brush } else { &self.dev.border_brush }, 0.7, None);
                                }
                                let sm_g: Vec<u16> = if sess.muted { "🔇" } else { "🔊" }.encode_utf16().collect();
                                dc.DrawText(
                                    &sm_g,
                                    &self.typo.dock_format,
                                    &sm_rc.rect,
                                    if sess.muted { &self.dev.muted_brush } else { &self.dev.text_brush },
                                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                    DWRITE_MEASURING_MODE_NATURAL,
                                );

                                let scy = rt + 28.0;
                                let strack = D2D1_ROUNDED_RECT {
                                    rect: D2D_RECT_F { left: sl, top: scy - 2.5, right: sr, bottom: scy + 2.5 },
                                    radiusX: 2.5,
                                    radiusY: 2.5,
                                };
                                dc.FillRoundedRectangle(&strack, &self.dev.panel_bg_brush);
                                let svol = if sess.muted { 0.0 } else { sess.volume.clamp(0.0, 1.0) };
                                let sfill_r = sl + (sr - sl) * svol;
                                if sfill_r > sl + 2.0 {
                                    let sfill = D2D1_ROUNDED_RECT {
                                        rect: D2D_RECT_F { left: sl, top: scy - 2.5, right: sfill_r, bottom: scy + 2.5 },
                                        radiusX: 2.5,
                                        radiusY: 2.5,
                                    };
                                    dc.FillRoundedRectangle(&sfill, &self.dev.accent_brush);
                                }
                                let sthumb_r = if matches!(hovered_action, VolumePopupAction::SessionVolumeSlider(hi, _) if hi == real_idx) { 6.5 } else { 5.2 };
                                let sthumb = D2D1_ROUNDED_RECT {
                                    rect: D2D_RECT_F { left: sfill_r - sthumb_r, top: scy - sthumb_r, right: sfill_r + sthumb_r, bottom: scy + sthumb_r },
                                    radiusX: sthumb_r,
                                    radiusY: sthumb_r,
                                };
                                dc.FillRoundedRectangle(&sthumb, &self.dev.text_brush);

                                let spct: Vec<u16> = if sess.muted {
                                    "静音".to_string()
                                } else {
                                    format!("{}%", (sess.volume.clamp(0.0, 1.0) * 100.0).round() as u32)
                                }.encode_utf16().collect();
                                dc.DrawText(
                                    &spct,
                                    &self.typo.dock_format,
                                    &D2D_RECT_F { left: sr + 4.0, top: rt + 10.0, right: w - pad - 4.0, bottom: rt + 34.0 },
                                    &self.dev.muted_brush,
                                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                    DWRITE_MEASURING_MODE_NATURAL,
                                );
                            }
                            if sessions.len() > vis {
                                let list_h = (vis as f32) * VOLUME_MIXER_ROW_H_DIP - 4.0;
                                let bar_h = (list_h * (vis as f32 / sessions.len() as f32)).max(16.0);
                                let max_off = (sessions.len() - vis).max(1) as f32;
                                let bar_y = list_top + (list_h - bar_h) * (start as f32 / max_off);
                                let sb = D2D1_ROUNDED_RECT {
                                    rect: D2D_RECT_F { left: w - 6.0, top: bar_y, right: w - 3.0, bottom: bar_y + bar_h },
                                    radiusX: 1.5,
                                    radiusY: 1.5,
                                };
                                dc.FillRoundedRectangle(&sb, &self.dev.accent_brush);
                            }
                        }
                    }

                    // Footer sound settings button
                    let foot_top = full_h - pad - 30.0;
                    let foot = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: pad, top: foot_top, right: w - pad, bottom: foot_top + 30.0 },
                        radiusX: 8.0,
                        radiusY: 8.0,
                    };
                    let fhov = hovered_action == VolumePopupAction::OpenSoundSettings;
                    self.draw_fluent_button(&foot, fhov, false, pressed);
                    let f_lbl: Vec<u16> = "更多声音设置".encode_utf16().collect();
                    dc.DrawText(&f_lbl, &self.typo.dock_format, &foot.rect, &self.dev.text_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);

                    dc.PopAxisAlignedClip();
                }

                let end_hr = dc.EndDraw(None, None);
                if let Err(e) = end_hr {
                    return Err(self.dev.map_present_error(e.code().0));
                }
                dc.SetTarget(None);
                let hr = surface.swap_chain.Present(0, DXGI_PRESENT(0));
                if hr.is_err() {
                    return Err(self.dev.map_present_error(hr.0));
                }
                let _ = self.dev.dcomp_device.Commit();
            }
            Ok(())
        }

        /// Renders the Priority-Tiered Obsidian Control Center (P0 Wi-Fi/BT hero cards ->
        /// P1 4 compact toggles -> P2 System Monitor module with Topbar toggle -> P3 Brightness & Media).
        #[allow(clippy::too_many_arguments)]
        /// Renders the Dual-Column Control Center & Topbar Edit Mode (`680 × 540` DIP).
        pub fn render_control_center_edit(
            &self,
            surface: &WindowSurface,
            edit: &ControlCenterEditVisual,
            hovered_action: ControlCenterAction,
            pressed: bool,
            cursor_dip: Option<(f32, f32)>,
            open_progress: f32,
        ) -> Result<(), GpuError> {
            let scale = 96.0 / surface.dpi.max(96.0);
            let w = surface.width_px as f32 * scale;
            let h = surface.height_px as f32 * scale;
            let p = open_progress.clamp(0.0, 1.0);
            let vis_h = (h * p).max(2.0);
            let pad = CONTROL_CENTER_PAD_DIP;
            let mid = w * 0.5;
            let left_r = mid - 8.0;
            let right_l = mid + 8.0;

            unsafe {
                let dc = &self.dev.d2d_context;
                dc.SetTarget(&surface.target_bitmap);
                dc.SetDpi(surface.dpi, surface.dpi);
                dc.BeginDraw();
                dc.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));

                if p > 0.04 {
                    dc.PushAxisAlignedClip(
                        &D2D_RECT_F { left: 0.0, top: 0.0, right: w, bottom: vis_h },
                        D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    );
                    let et = edit.expand_t.clamp(0.0, 1.0);
                    let anim_left = ((w - CONTROL_CENTER_WIDTH_DIP).max(0.0) * (1.0 - et)).max(0.5);
                    let panel = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: anim_left, top: 0.5, right: w - 0.5, bottom: h - 0.5 },
                        radiusX: 18.0,
                        radiusY: 18.0,
                    };
                    dc.PushAxisAlignedClip(&panel.rect, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                    self.draw_obsidian_panel(&panel, 1.0, 0.96);
                    self.draw_panel_cursor_glow(&panel, cursor_dip);

                    // Top title + close
                    let hdr_u16: Vec<u16> = "自定义控制中心与顶部状态栏".encode_utf16().collect();
                    dc.DrawText(
                        &hdr_u16,
                        &self.typo.title_format,
                        &D2D_RECT_F { left: pad + 2.0, top: 12.0, right: w - pad - 36.0, bottom: 38.0 },
                        &self.dev.text_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                    let x_rc = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: w - pad - 28.0, top: 12.0, right: w - pad, bottom: 40.0 },
                        radiusX: 7.0,
                        radiusY: 7.0,
                    };
                    if hovered_action == ControlCenterAction::EditCancel {
                        self.draw_fluent_button(&x_rc, true, false, pressed);
                    }
                    let xu16: Vec<u16> = "✕".encode_utf16().collect();
                    dc.DrawText(&xu16, &self.typo.dock_format, &x_rc.rect, &self.dev.muted_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);

                    // Center vertical divider
                    dc.FillRectangle(
                        &D2D_RECT_F { left: mid - 0.5, top: 48.0, right: mid + 0.5, bottom: h - 52.0 },
                        &self.dev.border_brush,
                    );

                    // ==================== LEFT COLUMN: CONTROL CENTER TILES ====================
                    let lhdr: Vec<u16> = "控制中心磁贴（拖动换位 · 点 − 移除）".encode_utf16().collect();
                    dc.DrawText(
                        &lhdr,
                        &self.typo.dock_format,
                        &D2D_RECT_F { left: pad + 2.0, top: 48.0, right: left_r, bottom: 68.0 },
                        &self.dev.text_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );

                    let gap = 6.0f32;
                    let col_w = ((left_r - pad) - gap * 3.0) / 4.0;
                    let cell_h = 56.0f32;
                    for i in 0..edit.cc_grid_items.len().min(12) {
                        let (_, glyph, lbl) = &edit.cc_grid_items[i];
                        let row = i / 4;
                        let col = i % 4;
                        let l = pad + (col as f32) * (col_w + gap);
                        let t = 72.0 + (row as f32) * (cell_h + gap);
                        let rc = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: l, top: t, right: l + col_w, bottom: t + cell_h },
                            radiusX: 11.0,
                            radiusY: 11.0,
                        };
                        let hov = hovered_action == ControlCenterAction::EditCcGridItem(i);
                        let drop_hi = edit.cc_insert_slot == Some(i);
                        self.draw_fluent_button(&rc, hov || drop_hi, drop_hi, pressed && hov);
                        self.draw_reveal_highlight(&rc, cursor_dip, 96.0, 0.14, 0.42);
                        let gu16: Vec<u16> = glyph.encode_utf16().collect();
                        dc.DrawText(&gu16, &self.typo.dock_format, &D2D_RECT_F { left: l, top: t + 7.0, right: l + col_w, bottom: t + 33.0 }, &self.dev.text_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                        let lu16: Vec<u16> = lbl.encode_utf16().collect();
                        dc.DrawText(&lu16, &self.typo.dock_format, &D2D_RECT_F { left: l + 2.0, top: t + 34.0, right: l + col_w - 2.0, bottom: t + cell_h - 3.0 }, &self.dev.muted_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                        // Minus badge cleanly on top-right corner so centered icon is unobstructed
                        let bx = l + col_w - 9.0;
                        let by = t + 9.0;
                        let badge = D2D1_ELLIPSE {
                            point: { let mut pt = D2D1_ELLIPSE::default().point; pt.X = bx; pt.Y = by; pt },
                            radiusX: 6.5,
                            radiusY: 6.5,
                        };
                        if let Ok(bbr) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.85, g: 0.88, b: 0.94, a: 0.88 }, None) {
                            dc.FillEllipse(&badge, &bbr);
                        }
                        if let Ok(mbr) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.10, g: 0.12, b: 0.16, a: 1.0 }, None) {
                            dc.FillRectangle(&D2D_RECT_F { left: bx - 3.5, top: by - 0.9, right: bx + 3.5, bottom: by + 0.9 }, &mbr);
                        }
                    }

                    let lpool_hdr: Vec<u16> = "可添加的控制中心磁贴（点击或拖入上方）".encode_utf16().collect();
                    dc.DrawText(
                        &lpool_hdr,
                        &self.typo.dock_format,
                        &D2D_RECT_F { left: pad + 2.0, top: 270.0, right: left_r, bottom: 288.0 },
                        &self.dev.muted_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                    let foot_t = h - 44.0;
                    let pool_top = 292.0f32;
                    let pool_h = 42.0f32;
                    for i in 0..edit.cc_pool_items.len().min(16) {
                        let (_, glyph, lbl) = &edit.cc_pool_items[i];
                        let row = i / 4;
                        let col = i % 4;
                        let l = pad + (col as f32) * (col_w + gap);
                        let t = pool_top + (row as f32) * (pool_h + gap);
                        if t + pool_h > foot_t - 4.0 {
                            break;
                        }
                        let rc = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: l, top: t, right: l + col_w, bottom: t + pool_h },
                            radiusX: 9.0,
                            radiusY: 9.0,
                        };
                        let hov = hovered_action == ControlCenterAction::EditCcPoolItem(i);
                        self.draw_fluent_button(&rc, hov, false, pressed && hov);
                        self.draw_reveal_highlight(&rc, cursor_dip, 96.0, 0.14, 0.42);
                        let txt: Vec<u16> = format!("{glyph} {lbl}").encode_utf16().collect();
                        dc.DrawText(&txt, &self.typo.dock_format, &rc.rect, &self.dev.text_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                    }

                    // ==================== RIGHT COLUMN: TOPBAR STATUS STRIP ====================
                    let rhdr: Vec<u16> = "顶部状态栏预览（含托盘与系统模块）".encode_utf16().collect();
                    dc.DrawText(
                        &rhdr,
                        &self.typo.dock_format,
                        &D2D_RECT_F { left: right_l + 2.0, top: 48.0, right: w - pad, bottom: 68.0 },
                        &self.dev.text_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );

                    let strip_rc = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: right_l, top: 72.0, right: w - pad, bottom: 112.0 },
                        radiusX: 10.0,
                        radiusY: 10.0,
                    };
                    if let Ok(sbg) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.06 }, None) {
                        dc.FillRoundedRectangle(&strip_rc, &sbg);
                    }
                    dc.DrawRoundedRectangle(
                        &strip_rc,
                        if edit.insert_slot.is_some() { &self.dev.accent_brush } else { &self.dev.border_brush },
                        if edit.insert_slot.is_some() { 1.4 } else { 0.8 },
                        None,
                    );

                    let prects = compute_cc_edit_preview_rects(w, edit.preview_items.len(), edit.preview_scroll_x);
                    dc.PushAxisAlignedClip(
                        &D2D_RECT_F { left: right_l + 3.0, top: 73.0, right: w - pad - 3.0, bottom: 111.0 },
                        D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    );
                    for (i, &(l, t, r, b)) in prects.iter().enumerate() {
                        if r < right_l || l > w - pad { continue; }
                        let Some((id, short_lbl)) = edit.preview_items.get(i) else { break; };
                        let prc = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: l, top: t, right: r, bottom: b },
                            radiusX: 6.0,
                            radiusY: 6.0,
                        };
                        let fixed = id == "control_center";
                        let phov = hovered_action == ControlCenterAction::EditPreviewItem(i);
                        self.draw_fluent_button(&prc, phov && !fixed, fixed, pressed && phov);
                        self.draw_reveal_highlight(&prc, cursor_dip, 90.0, 0.14, 0.42);
                        let pu16: Vec<u16> = short_lbl.encode_utf16().collect();
                        dc.DrawText(&pu16, &self.typo.dock_format, &prc.rect, &self.dev.text_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                    }
                    dc.PopAxisAlignedClip();
                    // Horizontal scrollbar indicator when preview overflows
                    let max_sx = compute_cc_edit_preview_max_scroll(w, edit.preview_items.len());
                    if max_sx > 1.0 {
                        let track_l = right_l + 8.0;
                        let track_r = w - pad - 8.0;
                        let track_w = (track_r - track_l).max(40.0);
                        let total_w = track_w + max_sx;
                        let thumb_w = (track_w * (track_w / total_w)).clamp(28.0, track_w);
                        let ratio = (edit.preview_scroll_x / max_sx).clamp(0.0, 1.0);
                        let thumb_l = track_l + (track_w - thumb_w) * ratio;
                        let sbar = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: thumb_l, top: 107.0, right: thumb_l + thumb_w, bottom: 110.5 },
                            radiusX: 1.75,
                            radiusY: 1.75,
                        };
                        dc.FillRoundedRectangle(&sbar, &self.dev.muted_brush);
                    }

                    if let Some(slot) = edit.insert_slot {
                        let ix = if prects.is_empty() {
                            w - pad - 12.0
                        } else if slot < prects.len() {
                            prects[slot].0 - 1.5
                        } else {
                            prects[prects.len() - 1].2 + 1.5
                        };
                        let bar = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: ix - 1.5, top: 75.0, right: ix + 1.5, bottom: 109.0 },
                            radiusX: 1.5,
                            radiusY: 1.5,
                        };
                        dc.FillRoundedRectangle(&bar, &self.dev.accent_brush);
                    }

                    let rpool_hdr: Vec<u16> = "可添加的状态栏模块（滚轮横滑预览 · 点移除 · 拖入上方）".encode_utf16().collect();
                    dc.DrawText(
                        &rpool_hdr,
                        &self.typo.dock_format,
                        &D2D_RECT_F { left: right_l + 2.0, top: 124.0, right: w - pad, bottom: 144.0 },
                        &self.dev.muted_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );

                    let rw = (w - pad - right_l).max(120.0);
                    let rgap = 7.0f32;
                    let rtile_w = (rw - rgap * 2.0) / 3.0;
                    let rtile_h = 42.0f32;
                    let rpool_top = 158.0f32;
                    if edit.available_items.is_empty() {
                        let em: Vec<u16> = "全部状态栏模块均已添加".encode_utf16().collect();
                        dc.DrawText(&em, &self.typo.dock_format, &D2D_RECT_F { left: right_l + 4.0, top: rpool_top + 10.0, right: w - pad, bottom: rpool_top + 36.0 }, &self.dev.muted_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                    } else {
                        for (i, (_, lbl)) in edit.available_items.iter().enumerate() {
                            let row = i / 3;
                            let col = i % 3;
                            let l = right_l + (col as f32) * (rtile_w + rgap);
                            let t = rpool_top + (row as f32) * (rtile_h + rgap);
                            if t + rtile_h > foot_t - 4.0 {
                                break;
                            }
                            let trc = D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F { left: l, top: t, right: l + rtile_w, bottom: t + rtile_h },
                                radiusX: 9.0,
                                radiusY: 9.0,
                            };
                            let thov = hovered_action == ControlCenterAction::EditPoolItem(i);
                            self.draw_fluent_button(&trc, thov, false, pressed && thov);
                            let lu16: Vec<u16> = lbl.encode_utf16().collect();
                            dc.DrawText(&lu16, &self.typo.dock_format, &trc.rect, &self.dev.text_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                        }
                    }

                    // Bottom unified Apply / Cancel bar
                    let foot_b = h - 12.0;
                    let app_rc = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: pad, top: foot_t, right: mid - 6.0, bottom: foot_b },
                        radiusX: 8.0,
                        radiusY: 8.0,
                    };
                    let ahov = hovered_action == ControlCenterAction::EditApply;
                    self.draw_fluent_button(&app_rc, ahov, true, pressed && ahov);
                    let au16: Vec<u16> = "应用".encode_utf16().collect();
                    dc.DrawText(&au16, &self.typo.dock_format, &app_rc.rect, &self.dev.text_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);

                    let can_rc = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: mid + 6.0, top: foot_t, right: w - pad, bottom: foot_b },
                        radiusX: 8.0,
                        radiusY: 8.0,
                    };
                    let chov = hovered_action == ControlCenterAction::EditCancel;
                    self.draw_fluent_button(&can_rc, chov, false, pressed && chov);
                    let cu16: Vec<u16> = "取消".encode_utf16().collect();
                    dc.DrawText(&cu16, &self.typo.dock_format, &can_rc.rect, &self.dev.text_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);

                    // FLIP Fly-in / Fly-out Ghost Animation
                    if let Some((ref flbl, fx, fy, fw, fh)) = edit.fly_ghost {
                        let frc = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: fx, top: fy, right: fx + fw, bottom: fy + fh },
                            radiusX: 8.0,
                            radiusY: 8.0,
                        };
                        dc.FillRoundedRectangle(&frc, &self.dev.pill_active_brush);
                        dc.DrawRoundedRectangle(&frc, &self.dev.accent_brush, 1.4, None);
                        let fu16: Vec<u16> = flbl.encode_utf16().collect();
                        dc.DrawText(&fu16, &self.typo.dock_format, &frc.rect, &self.dev.text_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                    }

                    // Floating Drag Ghost
                    if edit.dragging_id.is_some()
                        && let Some((dx, dy)) = edit.drag_pos_dip
                    {
                        let gw = 86.0f32;
                        let gh = 30.0f32;
                        let grc = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: dx - gw * 0.5, top: dy - gh * 0.5, right: dx + gw * 0.5, bottom: dy + gh * 0.5 },
                            radiusX: 8.0,
                            radiusY: 8.0,
                        };
                        dc.FillRoundedRectangle(&grc, &self.dev.pill_active_brush);
                        dc.DrawRoundedRectangle(&grc, &self.dev.accent_brush, 1.5, None);
                        let gu16: Vec<u16> = edit.dragging_label.encode_utf16().collect();
                        dc.DrawText(&gu16, &self.typo.dock_format, &grc.rect, &self.dev.text_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                    }

                    dc.PopAxisAlignedClip();
                    dc.PopAxisAlignedClip();
                }

                dc.EndDraw(None, None).map_err(|e| self.dev.map_present_error(e.code().0))?;
                dc.SetTarget(None);
                let _ = surface.swap_chain.Present(0, DXGI_PRESENT(0));
            }
            Ok(())
        }

        /// Renders the Desktop 3-Column Fluent Control Center + Conditional DDC Brightness + Volume `>` + Detached Floating Media Card below.
        #[allow(clippy::too_many_arguments)]
        pub fn render_control_center_modular(
            &self,
            surface: &WindowSurface,
            brightness_sliders: &[(String, f32)],
            volume: f32,
            muted: bool,
            media_playing: bool,
            tele: &ControlCenterTelemetry,
            extras: &ControlCenterExtras,
            tiles: &[CcTileVisual],
            lock_pending: bool,
            hovered_action: ControlCenterAction,
            pressed: bool,
            cursor_dip: Option<(f32, f32)>,
            open_progress: f32,
            active_tab: u8,
            tab_t: f32,
            click_ripple: Option<((f32, f32), f32)>,
        ) -> Result<(), GpuError> {
            let scale = 96.0 / surface.dpi.max(96.0);
            let w = surface.width_px as f32 * scale;
            let h = surface.height_px as f32 * scale;
            let p = open_progress.clamp(0.0, 1.0);
            let vis_h = (h * p).max(2.0);
            let pad = CONTROL_CENTER_PAD_DIP;
            let cc_tab_t = tab_t.clamp(0.0, 1.0);
            let show_media = !extras.media_label.is_empty() && cc_tab_t < 0.5;
            let (ctrl_main_h, _) = compute_cc_desktop_layout_dip(tiles.len(), brightness_sliders.len(), show_media);
            let mon_main_h = 540.0f32;
            let main_h = (ctrl_main_h + (mon_main_h - ctrl_main_h) * cc_tab_t).min(h);

            unsafe {
                let dc = &self.dev.d2d_context;
                dc.SetTarget(&surface.target_bitmap);
                dc.SetDpi(surface.dpi, surface.dpi);
                dc.BeginDraw();
                dc.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));

                if p > 0.04 {
                    let from_bot = self.open_from_bottom.get();
                    let clip_top = if from_bot { (h - vis_h).max(0.0) } else { 0.0 };
                    let clip_bot = if from_bot { h } else { vis_h };
                    dc.PushAxisAlignedClip(
                        &D2D_RECT_F { left: 0.0, top: clip_top, right: w, bottom: clip_bot },
                        D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    );
                    let panel_y_off = if from_bot && show_media && main_h + 70.0 <= h + 1.0 { 70.0 } else { 0.0 };
                    let mut base_xf = Default::default();
                    dc.GetTransform(&mut base_xf);
                    if panel_y_off > 0.5 {
                        let mut m_off = base_xf;
                        m_off.M32 += panel_y_off;
                        dc.SetTransform(&m_off);
                    }

                    // Main Luma Obsidian Control Center Panel
                    let panel = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: 0.5, top: 0.5, right: w - 0.5, bottom: (main_h - 0.5).max(2.0) },
                        radiusX: 16.0,
                        radiusY: 16.0,
                    };
                    let panel_cursor = cursor_dip.map(|(cx, cy)| (cx, cy - panel_y_off));
                    self.draw_obsidian_panel(&panel, 1.0, 0.96);
                    self.draw_panel_cursor_glow(&panel, panel_cursor);

                    // Header: [控制] [监视] on left, [🔍] [✎] on right
                    let ind_x = pad + cc_tab_t * 60.0;
                    let ind_rc = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: ind_x, top: 14.0, right: ind_x + 54.0, bottom: 40.0 },
                        radiusX: 7.0,
                        radiusY: 7.0,
                    };
                    dc.FillRoundedRectangle(&ind_rc, &self.dev.pill_active_brush);
                    for (tidx, tlbl) in [(0u8, "控制"), (1u8, "监视")] {
                        let tx = pad + (tidx as f32) * 60.0;
                        let trc = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: tx, top: 14.0, right: tx + 54.0, bottom: 40.0 },
                            radiusX: 7.0,
                            radiusY: 7.0,
                        };
                        let act = active_tab == tidx;
                        let hov = hovered_action == ControlCenterAction::SelectTab(tidx);
                        if hov && !act {
                            self.draw_fluent_button(&trc, true, false, pressed);
                        }
                        let tu16: Vec<u16> = tlbl.encode_utf16().collect();
                        dc.DrawText(&tu16, &self.typo.dock_format, &trc.rect, if act { &self.dev.text_brush } else { &self.dev.muted_brush }, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                    }
                    for (icon_id, x0, act) in [
                        ("search", w - pad - 62.0, ControlCenterAction::OpenSearch),
                        ("edit", w - pad - 28.0, ControlCenterAction::ToggleEditMode),
                    ] {
                        let irc = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: x0, top: 14.0, right: x0 + 28.0, bottom: 40.0 },
                            radiusX: 7.0,
                            radiusY: 7.0,
                        };
                        let ihov = hovered_action == act;
                        if ihov {
                            self.draw_fluent_button(&irc, true, false, pressed);
                        }
                        let _ = self.draw_luma_icon(icon_id, x0 + 14.0, 27.0, 13.0, if ihov { &self.dev.text_brush } else { &self.dev.muted_brush });
                    }

                    // Clipped sliding body for smooth 180Hz horizontal transition between 控制 (0) and 监视 (1)
                    let mut cc_ident = Default::default();
                    dc.GetTransform(&mut cc_ident);
                    dc.PushAxisAlignedClip(
                        &D2D_RECT_F { left: 1.0, top: 46.0, right: (w - 1.0).max(2.0), bottom: (main_h - 1.0).max(48.0) },
                        D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    );

                    // ==================== PAGE 0: CONTROL CENTER ====================
                    if cc_tab_t < 0.995 {
                        let mut m0 = cc_ident;
                        m0.M31 -= cc_tab_t * w;
                        dc.SetTransform(&m0);

                        let gap = 8.0f32;
                        let inner_w = (w - pad * 2.0).max(160.0);
                        let col_w = (inner_w - gap * 2.0) / 3.0;
                        let grid_top = 54.0f32;
                        let row_pitch = 72.0f32;
                        let vis_tiles = tiles.len().min(12);
                        for (i, tile) in tiles.iter().take(vis_tiles).enumerate() {
                            let row = i / 3;
                            let col = i % 3;
                            let l = pad + (col as f32) * (col_w + gap);
                            let t = grid_top + (row as f32) * row_pitch;
                            let pill = D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F { left: l, top: t, right: l + col_w, bottom: t + 46.0 },
                                radiusX: 9.0,
                                radiusY: 9.0,
                            };
                            let hov = hovered_action == ControlCenterAction::CcGridTile(i) || hovered_action == ControlCenterAction::CcTileArrow(i);
                            self.draw_fluent_button(&pill, hov, tile.active, pressed && hov);
                            self.draw_reveal_highlight(&pill, cursor_dip, 96.0, 0.14, 0.45);
                            let is_split = tile.id == "wifi" || tile.id == "bluetooth";
                            let icon_cx = if is_split { l + (col_w - 28.0) * 0.5 } else { l + col_w * 0.5 };
                            let icon_cy = t + 23.0;
                            if !self.draw_luma_icon(&tile.id, icon_cx, icon_cy, 14.5, &self.dev.text_brush) {
                                let gu: Vec<u16> = tile.glyph.encode_utf16().collect();
                                dc.DrawText(&gu, &self.typo.dock_format, &pill.rect, &self.dev.text_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                            }
                            if is_split {
                                dc.FillRectangle(&D2D_RECT_F { left: l + col_w - 28.0, top: t + 11.0, right: l + col_w - 27.0, bottom: t + 35.0 }, &self.dev.border_brush);
                                let ar: Vec<u16> = "›".encode_utf16().collect();
                                dc.DrawText(&ar, &self.typo.dock_format, &D2D_RECT_F { left: l + col_w - 28.0, top: t, right: l + col_w, bottom: t + 46.0 }, &self.dev.text_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                            }
                            let lbl_str = if tile.id == "wifi" && !extras.wifi_ssid.is_empty() {
                                extras.wifi_ssid.as_str()
                            } else if tile.id == "bluetooth" && !extras.bt_device.is_empty() {
                                extras.bt_device.as_str()
                            } else {
                                tile.label.as_str()
                            };
                            let lu: Vec<u16> = lbl_str.encode_utf16().collect();
                            // Strictly centered label below pill using dock_format!
                            dc.DrawText(&lu, &self.typo.dock_format, &D2D_RECT_F { left: l - 2.0, top: t + 49.0, right: l + col_w + 2.0, bottom: t + 68.0 }, &self.dev.text_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                        }

                        // Two-Row Sliders: Top = real monitor/volume name + percentage/arrow, Bottom = full-width slider
                        let tile_rows = ((vis_tiles.max(1) + 2) / 3) as f32;
                        let mut sy = grid_top + tile_rows * row_pitch + 10.0;
                        let sl_l = pad + 6.0;
                        let sl_r = w - pad - 6.0;

                        let draw_hslider = |cy: f32, frac: f32| {
                            self.draw_luma_slider(sl_l, sl_r, cy, frac, pressed);
                        };

                        for (lbl, val) in brightness_sliders {
                            let lu: Vec<u16> = format!("☀ {lbl}").encode_utf16().collect();
                            dc.DrawText(&lu, &self.typo.title_format, &D2D_RECT_F { left: pad, top: sy, right: w - pad - 48.0, bottom: sy + 18.0 }, &self.dev.text_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                            let pu: Vec<u16> = format!("{}%", (val * 100.0).round() as i32).encode_utf16().collect();
                            dc.DrawText(&pu, &self.typo.meta_format, &D2D_RECT_F { left: w - pad - 48.0, top: sy, right: w - pad, bottom: sy + 18.0 }, &self.dev.muted_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                            draw_hslider(sy + 28.0, *val);
                            sy += 44.0;
                        }

                        // Volume two-row section: Top = `🔊 音量` on left + `21% ›` mixer button on right, Bottom = full-width slider
                        let vol_lbl: Vec<u16> = if muted { "🔇 音量（已静音）" } else { "🔊 音量" }.encode_utf16().collect();
                        dc.DrawText(&vol_lbl, &self.typo.title_format, &D2D_RECT_F { left: pad, top: sy, right: w - pad - 76.0, bottom: sy + 18.0 }, &self.dev.text_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                        let mix_rc = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: w - pad - 68.0, top: sy - 2.0, right: w - pad, bottom: sy + 19.0 },
                            radiusX: 6.0,
                            radiusY: 6.0,
                        };
                        if hovered_action == ControlCenterAction::OpenVolumeMixer {
                            self.draw_fluent_button(&mix_rc, true, false, pressed);
                            self.draw_reveal_highlight(&mix_rc, cursor_dip, 80.0, 0.14, 0.42);
                        }
                        let vpct = if muted { 0 } else { (volume * 100.0).round() as i32 };
                        let mar: Vec<u16> = format!("{vpct}%  ›").encode_utf16().collect();
                        dc.DrawText(&mar, &self.typo.meta_format, &D2D_RECT_F { left: mix_rc.rect.left, top: sy, right: mix_rc.rect.right - 2.0, bottom: sy + 18.0 }, &self.dev.muted_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                        draw_hslider(sy + 28.0, if muted { 0.0 } else { volume });

                        // Footer bar
                        let fy = ctrl_main_h - 40.0;
                        let set_rc = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: pad, top: fy, right: pad + 116.0, bottom: ctrl_main_h - 8.0 },
                            radiusX: 8.0,
                            radiusY: 8.0,
                        };
                        let shov = hovered_action == ControlCenterAction::OpenSystemSettings;
                        self.draw_fluent_button(&set_rc, shov, false, pressed && shov);
                        self.draw_reveal_highlight(&set_rc, cursor_dip, 96.0, 0.14, 0.42);
                        let su: Vec<u16> = "⚙ 系统设置".encode_utf16().collect();
                        dc.DrawText(&su, &self.typo.dock_format, &set_rc.rect, &self.dev.text_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);

                        let lock_w = if lock_pending { 96.0 } else { 78.0 };
                        let lock_rc = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: w - pad - lock_w, top: fy, right: w - pad, bottom: ctrl_main_h - 8.0 },
                            radiusX: 8.0,
                            radiusY: 8.0,
                        };
                        let lhov = hovered_action == ControlCenterAction::LockScreen;
                        self.draw_fluent_button(&lock_rc, lhov, lock_pending, pressed && lhov);
                        self.draw_reveal_highlight(&lock_rc, cursor_dip, 96.0, 0.14, 0.42);
                        let lku: Vec<u16> = if lock_pending { "确认锁屏" } else { "🔒 锁屏" }.encode_utf16().collect();
                        dc.DrawText(&lku, &self.typo.dock_format, &lock_rc.rect, &self.dev.text_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                    }

                    // ==================== PAGE 1: MONITOR TAB (SMOOTH HORIZONTAL SLIDE) ====================
                    if cc_tab_t > 0.005 {
                        let mut m1 = cc_ident;
                        m1.M31 += (1.0 - cc_tab_t) * w;
                        dc.SetTransform(&m1);
                        let light = self.light_theme.get();
                        let card_bg = dc.CreateSolidColorBrush(
                            &if light { D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.04 } } else { D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.055 } },
                            None,
                        ).ok();
                        let blue_accent = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.44, g: 0.72, b: 1.0, a: 1.0 }, None).ok();
                        let keycap_bg = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.08 }, None).ok();
                        let cpu_card = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: pad, top: 54.0, right: w - pad, bottom: 176.0 },
                            radiusX: 13.0,
                            radiusY: 13.0,
                        };
                        if let Some(ref bg) = card_bg { dc.FillRoundedRectangle(&cpu_card, bg); }
                        dc.DrawRoundedRectangle(&cpu_card, &self.dev.border_brush, 0.85, None);
                        let c_lbl: Vec<u16> = "CPU".encode_utf16().collect();
                        dc.DrawText(&c_lbl, &self.typo.title_format, &D2D_RECT_F { left: pad + 14.0, top: 62.0, right: pad + 80.0, bottom: 82.0 }, &self.dev.muted_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                        let c_meta: Vec<u16> = "180Hz 实时采样".encode_utf16().collect();
                        dc.DrawText(&c_meta, &self.typo.meta_format, &D2D_RECT_F { left: w - pad - 120.0, top: 62.0, right: w - pad - 14.0, bottom: 82.0 }, &self.dev.muted_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                        let c_big: Vec<u16> = format!("{}%", tele.cpu_pct).encode_utf16().collect();
                        dc.DrawText(&c_big, &self.typo.jump_letter_format, &D2D_RECT_F { left: pad + 14.0, top: 82.0, right: pad + 100.0, bottom: 112.0 }, &self.dev.text_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                        let gx0 = pad + 14.0;
                        let gx1 = w - pad - 14.0;
                        let gw = (gx1 - gx0).max(40.0);
                        let gy_bot = 164.0f32;
                        let gh = 42.0f32;
                        for i in 0..9usize {
                            let v0 = (tele.cpu_history[i].min(100) as f32) / 100.0;
                            let v1 = (tele.cpu_history[i + 1].min(100) as f32) / 100.0;
                            let mut p0 = D2D1_ELLIPSE::default().point; p0.X = gx0 + (i as f32) * (gw / 9.0); p0.Y = gy_bot - v0 * gh;
                            let mut p1 = D2D1_ELLIPSE::default().point; p1.X = gx0 + ((i + 1) as f32) * (gw / 9.0); p1.Y = gy_bot - v1 * gh;
                            dc.DrawLine(p0, p1, blue_accent.as_ref().unwrap_or(&self.dev.accent_brush), 1.8, None);
                        }
                        let half_w = (w - pad * 2.0 - 8.0) * 0.5;
                        for (ci, (ct, cv, cs)) in [
                            ("内存", format!("{:.1} GB", tele.ram_used_gb), format!("共 {:.0} GB", tele.ram_total_gb)),
                            ("网络", format!("↓ {}", tele.net_down_label), format!("↑ {}", tele.net_up_label)),
                        ].iter().enumerate() {
                            let cl = pad + (ci as f32) * (half_w + 8.0);
                            let rc = D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: cl, top: 186.0, right: cl + half_w, bottom: 268.0 }, radiusX: 12.0, radiusY: 12.0 };
                            if let Some(ref bg) = card_bg { dc.FillRoundedRectangle(&rc, bg); }
                            dc.DrawRoundedRectangle(&rc, &self.dev.border_brush, 0.85, None);
                            let tu: Vec<u16> = ct.encode_utf16().collect();
                            let vu: Vec<u16> = cv.encode_utf16().collect();
                            let su: Vec<u16> = cs.encode_utf16().collect();
                            dc.DrawText(&tu, &self.typo.title_format, &D2D_RECT_F { left: cl + 12.0, top: 194.0, right: cl + half_w - 8.0, bottom: 214.0 }, &self.dev.muted_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                            dc.DrawText(&vu, &self.typo.title_format, &D2D_RECT_F { left: cl + 12.0, top: 216.0, right: cl + half_w - 8.0, bottom: 240.0 }, &self.dev.text_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                            dc.DrawText(&su, &self.typo.title_format, &D2D_RECT_F { left: cl + 12.0, top: 240.0, right: cl + half_w - 8.0, bottom: 260.0 }, &self.dev.muted_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                        }
                        let ph: Vec<u16> = "顶栏状态监视项".encode_utf16().collect();
                        dc.DrawText(&ph, &self.typo.title_format, &D2D_RECT_F { left: pad + 4.0, top: 280.0, right: w - pad, bottom: 300.0 }, &self.dev.muted_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                        let rows = [
                            ("顶栏状态监视胶囊", tele.bar_visible, ControlCenterAction::ToggleMonitorOnBar),
                            ("显示 CPU 使用率", tele.show_cpu, ControlCenterAction::ToggleMonitorCpu),
                            ("显示内存占用", tele.show_ram, ControlCenterAction::ToggleMonitorRam),
                            ("显示实时网速", tele.show_net, ControlCenterAction::ToggleMonitorNet),
                        ];
                        for (ri, (rlbl, on, ract)) in rows.iter().enumerate() {
                            let ty = 306.0 + (ri as f32) * 34.0;
                            let rrc = D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: pad, top: ty, right: w - pad, bottom: ty + 30.0 }, radiusX: 8.0, radiusY: 8.0 };
                            let rhov = hovered_action == *ract;
                            if rhov {
                                self.draw_fluent_button(&rrc, true, false, pressed);
                                self.draw_reveal_highlight(&rrc, cursor_dip, 108.0, 0.14, 0.42);
                            }
                            let lu16: Vec<u16> = rlbl.encode_utf16().collect();
                            dc.DrawText(&lu16, &self.typo.title_format, &D2D_RECT_F { left: pad + 12.0, top: ty + 4.0, right: w - pad - 60.0, bottom: ty + 26.0 }, &self.dev.text_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                            self.draw_toggle_switch(w - pad - 8.0, ty + 15.0, *on, rhov, pressed && rhov);
                        }
                        dc.FillRectangle(&D2D_RECT_F { left: pad, top: 498.0, right: w - pad, bottom: 499.0 }, &self.dev.border_brush);
                        let tm_u16: Vec<u16> = "打开任务管理器".encode_utf16().collect();
                        dc.DrawText(&tm_u16, &self.typo.title_format, &D2D_RECT_F { left: pad + 4.0, top: 506.0, right: pad + 106.0, bottom: 530.0 }, &self.dev.muted_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                        let kc = D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: pad + 106.0, top: 508.0, right: pad + 194.0, bottom: 528.0 }, radiusX: 5.0, radiusY: 5.0 };
                        if let Some(ref kb) = keycap_bg { dc.FillRoundedRectangle(&kc, kb); }
                        let cse: Vec<u16> = "Ctrl Shift Esc".encode_utf16().collect();
                        dc.DrawText(&cse, &self.typo.dock_format, &kc.rect, &self.dev.muted_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                    }

                    dc.SetTransform(&cc_ident);
                    let _ = click_ripple;
                    dc.PopAxisAlignedClip();

                    if panel_y_off > 0.5 {
                        dc.SetTransform(&base_xf);
                    }
                    // Detached Independent Floating Media Card (below CC in Top mode, ABOVE CC in Bottom mode!)
                    if show_media && main_h + 70.0 <= h + 1.0 {
                        let m_top = if from_bot { 0.5 } else { main_h + 10.0 };
                        let m_panel = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: 0.5, top: m_top, right: w - 0.5, bottom: m_top + 60.0 },
                            radiusX: 14.0,
                            radiusY: 14.0,
                        };
                        self.draw_obsidian_panel(&m_panel, 1.0, 0.96);
                        let art = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: pad, top: m_top + 13.0, right: pad + 34.0, bottom: m_top + 47.0 },
                            radiusX: 8.0,
                            radiusY: 8.0,
                        };
                        dc.FillRoundedRectangle(&art, &self.dev.pill_active_brush);
                        let note: Vec<u16> = "♪".encode_utf16().collect();
                        dc.DrawText(&note, &self.typo.dock_format, &art.rect, &self.dev.text_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                        let mtu: Vec<u16> = extras.media_label.encode_utf16().collect();
                        dc.DrawText(&mtu, &self.typo.title_format, &D2D_RECT_F { left: pad + 44.0, top: m_top + 14.0, right: w - pad - 98.0, bottom: m_top + 46.0 }, &self.dev.text_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);

                        let ctrl_r = w - pad;
                        for (mg, l, r, act) in [
                            ("⏮", ctrl_r - 92.0, ctrl_r - 62.0, ControlCenterAction::MediaPrev),
                            (if media_playing { "⏸" } else { "▶" }, ctrl_r - 60.0, ctrl_r - 30.0, ControlCenterAction::MediaPlayPause),
                            ("⏭", ctrl_r - 28.0, ctrl_r, ControlCenterAction::MediaNext),
                        ] {
                            let brc = D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F { left: l, top: m_top + 14.0, right: r, bottom: m_top + 46.0 },
                                radiusX: 7.0,
                                radiusY: 7.0,
                            };
                            let bhov = hovered_action == act;
                            self.draw_fluent_button(&brc, bhov, false, pressed && bhov);
                            let gu: Vec<u16> = mg.encode_utf16().collect();
                            dc.DrawText(&gu, &self.typo.dock_format, &brc.rect, &self.dev.text_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                        }
                    }

                    dc.PopAxisAlignedClip();
                }

                dc.EndDraw(None, None).map_err(|e| self.dev.map_present_error(e.code().0))?;
                dc.SetTarget(None);
                let _ = surface.swap_chain.Present(0, DXGI_PRESENT(0));
            }
            Ok(())
        }

        pub fn render_control_center(
            &self,
            surface: &WindowSurface,
            brightness: f32,
            volume: f32,
            muted: bool,
            _media_playing: bool,
            mic_muted: bool,
            _theme_label: &str,
            _dock_label: &str,
            tele: &ControlCenterTelemetry,
            extras: &ControlCenterExtras,
            _pinned_controls: &[String],
            lock_pending: bool,
            hovered_action: ControlCenterAction,
            pressed: bool,
            cursor_dip: Option<(f32, f32)>,
            open_progress: f32,
            active_tab: u8,
            tab_t: f32,
        ) -> Result<(), GpuError> {
            let scale = 96.0 / surface.dpi.max(96.0);
            let w = surface.width_px as f32 * scale;
            let h = surface.height_px as f32 * scale;
            let p = open_progress.clamp(0.0, 1.0);
            let vis_h = (h * p).max(2.0);
            let pad = CONTROL_CENTER_PAD_DIP;
            let inner_w = (w - pad * 2.0).max(120.0);

            unsafe {
                let dc = &self.dev.d2d_context;
                dc.SetTarget(&surface.target_bitmap);
                dc.SetDpi(surface.dpi, surface.dpi);
                dc.BeginDraw();
                dc.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));

                if p > 0.04 {
                    dc.PushAxisAlignedClip(
                        &D2D_RECT_F { left: 0.0, top: 0.0, right: w, bottom: vis_h },
                        D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    );

                    let panel = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: 0.5, top: 0.5, right: w - 0.5, bottom: h - 0.5 },
                        radiusX: 18.0,
                        radiusY: 18.0,
                    };
                    self.draw_obsidian_panel(&panel, 1.0, 0.96);
                    self.draw_panel_cursor_glow(&panel, cursor_dip);

                    let blue_accent = dc
                        .CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.42, g: 0.72, b: 0.98, a: 0.96 }, None)
                        .ok();
                    let blue_tint = dc
                        .CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.16, g: 0.36, b: 0.58, a: 0.36 }, None)
                        .ok();
                    let blue_area = dc
                        .CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.32, g: 0.62, b: 0.92, a: 0.22 }, None)
                        .ok();
                    let card_bg = dc
                        .CreateSolidColorBrush(
                            &if self.light_theme.get() {
                                D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.045 }
                            } else {
                                D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.045 }
                            },
                            None,
                        )
                        .ok();
                    let keycap_bg = dc
                        .CreateSolidColorBrush(
                            &if self.light_theme.get() {
                                D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.08 }
                            } else {
                                D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.08 }
                            },
                            None,
                        )
                        .ok();

                    let cc_tab_t = tab_t.clamp(0.0, 1.0);
                    let ind_x = pad + cc_tab_t * 60.0;
                    let ind_rc = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: ind_x, top: 14.0, right: ind_x + 54.0, bottom: 42.0 },
                        radiusX: 8.0,
                        radiusY: 8.0,
                    };
                    dc.FillRoundedRectangle(&ind_rc, &self.dev.pill_active_brush);
                    dc.DrawRoundedRectangle(&ind_rc, &self.dev.accent_brush, 0.9, None);
                    for (tidx, tlbl) in [(0u8, "控制"), (1u8, "监视")] {
                        let tx = pad + (tidx as f32) * 60.0;
                        let trc = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: tx, top: 14.0, right: tx + 54.0, bottom: 42.0 },
                            radiusX: 8.0,
                            radiusY: 8.0,
                        };
                        let act = active_tab == tidx;
                        let hov = hovered_action == ControlCenterAction::SelectTab(tidx);
                        if act || hov {
                            self.draw_fluent_button(&trc, hov, act, pressed && hov);
                        }
                        self.draw_reveal_highlight(&trc, cursor_dip, 64.0, 0.12, 0.40);
                        let tu16: Vec<u16> = tlbl.encode_utf16().collect();
                        dc.DrawText(
                            &tu16,
                            &self.typo.dock_format,
                            &trc.rect,
                            if act { &self.dev.text_brush } else { &self.dev.muted_brush },
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                    for (icon, x0, act) in [
                        ("🔍", w - pad - 62.0, ControlCenterAction::OpenSearch),
                        ("✎", w - pad - 28.0, ControlCenterAction::ToggleEditMode),
                    ] {
                        let irc = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: x0, top: 14.0, right: x0 + 28.0, bottom: 42.0 },
                            radiusX: 7.0,
                            radiusY: 7.0,
                        };
                        let hov = hovered_action == act;
                        if hov {
                            self.draw_fluent_button(&irc, true, false, pressed);
                        }
                        let iu16: Vec<u16> = icon.encode_utf16().collect();
                        dc.DrawText(
                            &iu16,
                            &self.typo.dock_format,
                            &irc.rect,
                            &self.dev.muted_brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }

                    let _ = active_tab;
                    let mut cc_ident = Default::default();
                    dc.GetTransform(&mut cc_ident);
                    dc.PushAxisAlignedClip(
                        &D2D_RECT_F { left: 0.0, top: 48.0, right: w, bottom: h },
                        D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    );
                    if cc_tab_t < 0.99 {
                        let mut m0 = cc_ident;
                        m0.M31 += -cc_tab_t * w;
                        dc.SetTransform(&m0);
                        let wifi_card = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: pad, top: 54.0, right: w - pad, bottom: 186.0 },
                            radiusX: 13.0,
                            radiusY: 13.0,
                        };
                        if let Some(ref bg) = card_bg {
                            dc.FillRoundedRectangle(&wifi_card, bg);
                        }
                        dc.DrawRoundedRectangle(&wifi_card, &self.dev.border_brush, 0.7, None);
                        self.draw_reveal_highlight(&wifi_card, cursor_dip, 110.0, 0.08, 0.35);

                        let wifi_on = !extras.airplane_mode;
                        let wifi_hdr = if !extras.wifi_ssid.is_empty() {
                            "Wi-Fi  已连接"
                        } else if wifi_on {
                            "Wi-Fi  就绪"
                        } else {
                            "Wi-Fi  飞行模式"
                        };
                        let wh_u16: Vec<u16> = wifi_hdr.encode_utf16().collect();
                        dc.DrawText(
                            &wh_u16,
                            &self.typo.title_format,
                            &D2D_RECT_F { left: pad + 14.0, top: 62.0, right: w - pad - 64.0, bottom: 86.0 },
                            &self.dev.text_brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                        self.draw_toggle_switch(
                            w - pad - 12.0,
                            74.0,
                            wifi_on,
                            hovered_action == ControlCenterAction::OpenNetworkSettings,
                            false,
                        );

                        let net_row = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: pad + 8.0, top: 92.0, right: w - pad - 8.0, bottom: 120.0 },
                            radiusX: 8.0,
                            radiusY: 8.0,
                        };
                        if let Some(ref bt) = blue_tint {
                            dc.FillRoundedRectangle(&net_row, bt);
                        }
                        let ssid = if extras.wifi_ssid.is_empty() { "当前网络" } else { extras.wifi_ssid.as_str() };
                        let s_u16: Vec<u16> = format!("📶  {ssid}").encode_utf16().collect();
                        dc.DrawText(
                            &s_u16,
                            &self.typo.title_format,
                            &D2D_RECT_F { left: pad + 16.0, top: 94.0, right: w - pad - 108.0, bottom: 118.0 },
                            &self.dev.text_brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                        let net_meta: Vec<u16> = format!("{}  管理", tele.net_down_label).encode_utf16().collect();
                        dc.DrawText(
                            &net_meta,
                            &self.typo.meta_format,
                            &D2D_RECT_F { left: w - pad - 112.0, top: 94.0, right: w - pad - 14.0, bottom: 118.0 },
                            blue_accent.as_ref().unwrap_or(&self.dev.text_brush),
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );

                        let sub1: Vec<u16> = "📶  打开系统网络与 Wi-Fi 列表".encode_utf16().collect();
                        dc.DrawText(
                            &sub1,
                            &self.typo.title_format,
                            &D2D_RECT_F { left: pad + 16.0, top: 126.0, right: w - pad - 36.0, bottom: 148.0 },
                            &self.dev.muted_brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                        let hs_txt = if extras.hotspot_active { "📡  移动热点：已开启" } else { "📡  移动热点：已关闭" };
                        let sub2: Vec<u16> = hs_txt.encode_utf16().collect();
                        dc.DrawText(
                            &sub2,
                            &self.typo.title_format,
                            &D2D_RECT_F { left: pad + 16.0, top: 154.0, right: w - pad - 36.0, bottom: 178.0 },
                            if extras.hotspot_active { blue_accent.as_ref().unwrap_or(&self.dev.text_brush) } else { &self.dev.muted_brush },
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );

                        let bt_card = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: pad, top: 196.0, right: w - pad, bottom: 304.0 },
                            radiusX: 13.0,
                            radiusY: 13.0,
                        };
                        if let Some(ref bg) = card_bg {
                            dc.FillRoundedRectangle(&bt_card, bg);
                        }
                        dc.DrawRoundedRectangle(&bt_card, &self.dev.border_brush, 0.7, None);
                        self.draw_reveal_highlight(&bt_card, cursor_dip, 110.0, 0.08, 0.35);

                        let bt_connected = !extras.bt_device.is_empty();
                        let bt_hdr = if bt_connected { "ᛒ  蓝牙  已连接" } else { "ᛒ  蓝牙  设备管理" };
                        let bth_u16: Vec<u16> = bt_hdr.encode_utf16().collect();
                        dc.DrawText(
                            &bth_u16,
                            &self.typo.title_format,
                            &D2D_RECT_F { left: pad + 14.0, top: 204.0, right: w - pad - 64.0, bottom: 228.0 },
                            &self.dev.text_brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                        self.draw_toggle_switch(
                            w - pad - 12.0,
                            216.0,
                            bt_connected || !extras.airplane_mode,
                            hovered_action == ControlCenterAction::OpenBluetoothSettings,
                            false,
                        );

                        let dev1 = if bt_connected {
                            format!("🎧  {}", extras.bt_device)
                        } else {
                            "🎧  点击查看已配对蓝牙设备".to_string()
                        };
                        let d1_u16: Vec<u16> = dev1.encode_utf16().collect();
                        dc.DrawText(
                            &d1_u16,
                            &self.typo.title_format,
                            &D2D_RECT_F { left: pad + 16.0, top: 236.0, right: w - pad - 48.0, bottom: 260.0 },
                            &self.dev.text_brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                        let d2_u16: Vec<u16> = "🖱  蓝牙与外设设置  ›".encode_utf16().collect();
                        dc.DrawText(
                            &d2_u16,
                            &self.typo.title_format,
                            &D2D_RECT_F { left: pad + 16.0, top: 268.0, right: w - pad - 20.0, bottom: 292.0 },
                            &self.dev.muted_brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );

                        let strip_rc = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: pad, top: 314.0, right: w - pad, bottom: 350.0 },
                            radiusX: 11.0,
                            radiusY: 11.0,
                        };
                        let sh = hovered_action == ControlCenterAction::SelectTab(1);
                        if sh {
                            self.draw_fluent_button(&strip_rc, true, false, pressed);
                        } else if let Some(ref bg) = card_bg {
                            dc.FillRoundedRectangle(&strip_rc, bg);
                        }
                        dc.DrawRoundedRectangle(&strip_rc, &self.dev.border_brush, 0.7, None);
                        let cpu_txt: Vec<u16> = format!("CPU {}%", tele.cpu_pct).encode_utf16().collect();
                        dc.DrawText(
                            &cpu_txt,
                            &self.typo.title_format,
                            &D2D_RECT_F { left: pad + 12.0, top: 320.0, right: pad + 82.0, bottom: 344.0 },
                            &self.dev.text_brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                        if let Some(ref ba) = blue_accent {
                            let sx0 = pad + 84.0;
                            let sw = 40.0;
                            for i in 0..9usize {
                                let v0 = (tele.cpu_history[i].min(100) as f32) / 100.0;
                                let v1 = (tele.cpu_history[i + 1].min(100) as f32) / 100.0;
                                let mut p0 = D2D1_ELLIPSE::default().point;
                                p0.X = sx0 + (i as f32) * (sw / 9.0);
                                p0.Y = 342.0 - v0 * 18.0;
                                let mut p1 = D2D1_ELLIPSE::default().point;
                                p1.X = sx0 + ((i + 1) as f32) * (sw / 9.0);
                                p1.Y = 342.0 - v1 * 18.0;
                                dc.DrawLine(p0, p1, ba, 1.6, None);
                            }
                        }
                        let right_tel: Vec<u16> = format!(
                            "内存 {:.1} GB  ↓ {}  ›",
                            tele.ram_used_gb, tele.net_down_label
                        )
                        .encode_utf16()
                        .collect();
                        dc.DrawText(
                            &right_tel,
                            &self.typo.meta_format,
                            &D2D_RECT_F { left: pad + 128.0, top: 320.0, right: w - pad - 10.0, bottom: 344.0 },
                            &self.dev.muted_brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );

                        let sl = pad + 44.0;
                        let sr = (w - pad - 48.0).max(sl + 60.0);
                        let sliders = [
                            ("音量", if muted { 0.0 } else { volume.clamp(0.0, 1.0) }, 375.0f32),
                            ("亮度", brightness.clamp(0.0, 1.0), 409.0f32),
                        ];
                        for (lbl, val, cy) in sliders {
                            let lu16: Vec<u16> = lbl.encode_utf16().collect();
                            dc.DrawText(
                                &lu16,
                                &self.typo.title_format,
                                &D2D_RECT_F { left: pad + 4.0, top: cy - 11.0, right: sl - 4.0, bottom: cy + 11.0 },
                                &self.dev.muted_brush,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                            let track = D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F { left: sl, top: cy - 2.5, right: sr, bottom: cy + 2.5 },
                                radiusX: 2.5,
                                radiusY: 2.5,
                            };
                            dc.FillRoundedRectangle(&track, &self.dev.border_brush);
                            let fill_r = sl + (sr - sl) * val;
                            let fill = D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F { left: sl, top: cy - 2.5, right: fill_r.max(sl + 5.0), bottom: cy + 2.5 },
                                radiusX: 2.5,
                                radiusY: 2.5,
                            };
                            dc.FillRoundedRectangle(&fill, blue_accent.as_ref().unwrap_or(&self.dev.accent_brush));
                            let mut pt = D2D1_ELLIPSE::default().point;
                            pt.X = fill_r;
                            pt.Y = cy;
                            dc.FillEllipse(&D2D1_ELLIPSE { point: pt, radiusX: 6.5, radiusY: 6.5 }, &self.dev.text_brush);
                            let val_u16: Vec<u16> = format!("{} ›", (val * 100.0).round() as u32).encode_utf16().collect();
                            dc.DrawText(
                                &val_u16,
                                &self.typo.meta_format,
                                &D2D_RECT_F { left: sr + 4.0, top: cy - 11.0, right: w - pad, bottom: cy + 11.0 },
                                &self.dev.muted_brush,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }

                        let gap = 6.0;
                        let tile_w = (inner_w - gap * 5.0) / 6.0;
                        let quick_tiles = [
                            ("✈", "飞行", extras.airplane_mode, ControlCenterAction::ToggleAirplaneMode),
                            ("☾", "护眼", extras.night_light, ControlCenterAction::OpenNightLight),
                            ("🎤", "麦克风", !mic_muted, ControlCenterAction::ToggleMicMute),
                            ("✂", "截图", false, ControlCenterAction::QuickSnip),
                            ("◐", "主题", self.light_theme.get(), ControlCenterAction::CycleTheme),
                            ("❐", "多屏", false, ControlCenterAction::OpenDisplaySettings),
                        ];
                        for (i, (ico, lbl, active, act)) in quick_tiles.iter().enumerate() {
                            let tx = pad + (i as f32) * (tile_w + gap);
                            let trc = D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F { left: tx, top: 434.0, right: tx + tile_w, bottom: 472.0 },
                                radiusX: 10.0,
                                radiusY: 10.0,
                            };
                            let hov = hovered_action == *act;
                            if *active {
                                if let Some(ref bt) = blue_tint {
                                    dc.FillRoundedRectangle(&trc, bt);
                                }
                                dc.DrawRoundedRectangle(&trc, blue_accent.as_ref().unwrap_or(&self.dev.accent_brush), 0.9, None);
                            } else if hov {
                                self.draw_fluent_button(&trc, true, false, pressed);
                            } else if let Some(ref bg) = card_bg {
                                dc.FillRoundedRectangle(&trc, bg);
                                dc.DrawRoundedRectangle(&trc, &self.dev.border_brush, 0.6, None);
                            }
                            self.draw_reveal_highlight(&trc, cursor_dip, 62.0, 0.14, 0.42);
                            let iu16: Vec<u16> = ico.encode_utf16().collect();
                            dc.DrawText(
                                &iu16,
                                &self.typo.dock_format,
                                &trc.rect,
                                if *active { blue_accent.as_ref().unwrap_or(&self.dev.text_brush) } else { &self.dev.text_brush },
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                            let lu16: Vec<u16> = lbl.encode_utf16().collect();
                            dc.DrawText(
                                &lu16,
                                &self.typo.dock_format,
                                &D2D_RECT_F { left: tx - 2.0, top: 474.0, right: tx + tile_w + 2.0, bottom: 492.0 },
                                &self.dev.muted_brush,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }

                        dc.FillRectangle(
                            &D2D_RECT_F { left: pad, top: 498.0, right: w - pad, bottom: 499.0 },
                            &self.dev.border_brush,
                        );
                        // r151 #2: Real Fluent button pill for Settings (with hover/press + Reveal)
                        let set_btn = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: pad, top: 504.0, right: pad + 132.0, bottom: 532.0 },
                            radiusX: 8.0,
                            radiusY: 8.0,
                        };
                        let set_hov = hovered_action == ControlCenterAction::OpenSystemSettings;
                        self.draw_fluent_button(&set_btn, set_hov, false, pressed && set_hov);
                        self.draw_reveal_highlight(&set_btn, cursor_dip, 96.0, 0.14, 0.52);
                        let sys_u16: Vec<u16> = "⚙ 系统设置".encode_utf16().collect();
                        dc.DrawText(
                            &sys_u16,
                            &self.typo.dock_format,
                            &D2D_RECT_F { left: pad + 4.0, top: 506.0, right: pad + 84.0, bottom: 530.0 },
                            if set_hov { &self.dev.text_brush } else { &self.dev.muted_brush },
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                        let kc = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: pad + 84.0, top: 509.0, right: pad + 126.0, bottom: 527.0 },
                            radiusX: 5.0,
                            radiusY: 5.0,
                        };
                        if let Some(ref kb) = keycap_bg {
                            dc.FillRoundedRectangle(&kc, kb);
                        }
                        let wini: Vec<u16> = "Win I".encode_utf16().collect();
                        dc.DrawText(&wini, &self.typo.dock_format, &kc.rect, &self.dev.muted_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);

                        // r151 #3: Unclipped, wide Fluent pill for Lock / "确认锁屏"
                        let lock_hov = hovered_action == ControlCenterAction::LockScreen;
                        let lock_left = if lock_pending { w - pad - 114.0 } else { w - pad - 72.0 };
                        let lock_btn = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: lock_left, top: 504.0, right: w - pad - 36.0, bottom: 532.0 },
                            radiusX: 8.0,
                            radiusY: 8.0,
                        };
                        self.draw_fluent_button(&lock_btn, lock_hov, lock_pending, pressed && lock_hov);
                        self.draw_reveal_highlight(&lock_btn, cursor_dip, 84.0, 0.14, 0.52);
                        let lock_lbl = if lock_pending { "确认锁屏" } else { "🔒" };
                        let l_u16: Vec<u16> = lock_lbl.encode_utf16().collect();
                        dc.DrawText(
                            &l_u16,
                            &self.typo.dock_format,
                            &lock_btn.rect,
                            if lock_pending || lock_hov { &self.dev.text_brush } else { &self.dev.muted_brush },
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                        let pwr_btn = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: w - pad - 32.0, top: 504.0, right: w - pad, bottom: 532.0 },
                            radiusX: 8.0,
                            radiusY: 8.0,
                        };
                        self.draw_fluent_button(&pwr_btn, false, false, false);
                        self.draw_reveal_highlight(&pwr_btn, cursor_dip, 68.0, 0.12, 0.44);
                        let pwr: Vec<u16> = "⏻".encode_utf16().collect();
                        dc.DrawText(
                            &pwr,
                            &self.typo.dock_format,
                            &pwr_btn.rect,
                            &self.dev.muted_brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                    if cc_tab_t > 0.01 {
                        let mut m1 = cc_ident;
                        m1.M31 += (1.0 - cc_tab_t) * w;
                        dc.SetTransform(&m1);
                        let cpu_card = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: pad, top: 54.0, right: w - pad, bottom: 176.0 },
                            radiusX: 13.0,
                            radiusY: 13.0,
                        };
                        if let Some(ref bg) = card_bg {
                            dc.FillRoundedRectangle(&cpu_card, bg);
                        }
                        dc.DrawRoundedRectangle(&cpu_card, &self.dev.border_brush, 0.7, None);
                        let c_lbl: Vec<u16> = "CPU".encode_utf16().collect();
                        dc.DrawText(
                            &c_lbl,
                            &self.typo.title_format,
                            &D2D_RECT_F { left: pad + 14.0, top: 62.0, right: pad + 80.0, bottom: 82.0 },
                            &self.dev.muted_brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                        let c_meta: Vec<u16> = "180Hz 实时采样".encode_utf16().collect();
                        dc.DrawText(
                            &c_meta,
                            &self.typo.meta_format,
                            &D2D_RECT_F { left: w - pad - 120.0, top: 62.0, right: w - pad - 14.0, bottom: 82.0 },
                            &self.dev.muted_brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                        let c_big: Vec<u16> = format!("{}%", tele.cpu_pct).encode_utf16().collect();
                        dc.DrawText(
                            &c_big,
                            &self.typo.jump_letter_format,
                            &D2D_RECT_F { left: pad + 14.0, top: 82.0, right: pad + 100.0, bottom: 112.0 },
                            &self.dev.text_brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                        let gx0 = pad + 14.0;
                        let gx1 = w - pad - 14.0;
                        let gw = (gx1 - gx0).max(40.0);
                        let gy_bot = 164.0f32;
                        let gh = 42.0f32;
                        for i in 0..9usize {
                            let v0 = (tele.cpu_history[i].min(100) as f32) / 100.0;
                            let v1 = (tele.cpu_history[i + 1].min(100) as f32) / 100.0;
                            let x0 = gx0 + (i as f32) * (gw / 9.0);
                            let x1 = gx0 + ((i + 1) as f32) * (gw / 9.0);
                            let y0 = gy_bot - v0 * gh;
                            let y1 = gy_bot - v1 * gh;
                            if let Some(ref area) = blue_area {
                                let bar_top = y0.min(y1);
                                dc.FillRectangle(
                                    &D2D_RECT_F { left: x0, top: bar_top, right: x1, bottom: gy_bot },
                                    area,
                                );
                            }
                            if let Some(ref ba) = blue_accent {
                                let mut p0 = D2D1_ELLIPSE::default().point;
                                p0.X = x0;
                                p0.Y = y0;
                                let mut p1 = D2D1_ELLIPSE::default().point;
                                p1.X = x1;
                                p1.Y = y1;
                                dc.DrawLine(p0, p1, ba, 2.0, None);
                            }
                        }

                        let cw = (inner_w - 10.0) * 0.5;
                        let grid_items = [
                            (0, 0, "内存", format!("{:.1} GB", tele.ram_used_gb), format!("{:.0} GB", tele.ram_total_gb), (tele.ram_pct as f32) / 100.0),
                            (1, 0, "CPU 峰值", format!("{}%", tele.cpu_history.iter().copied().max().unwrap_or(tele.cpu_pct)), "近 10 采样".to_string(), (tele.cpu_pct as f32) / 100.0),
                            (0, 1, "下行网速", format!("↓ {}", tele.net_down_label), "实时".to_string(), 0.35),
                            (1, 1, "上行网速", format!("↑ {}", tele.net_up_label), "实时".to_string(), 0.18),
                        ];
                        for (col, row, title, main_val, sub_val, frac) in grid_items {
                            let gx = pad + (col as f32) * (cw + 10.0);
                            let gy = 186.0 + (row as f32) * 78.0;
                            let mcard = D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F { left: gx, top: gy, right: gx + cw, bottom: gy + 68.0 },
                                radiusX: 12.0,
                                radiusY: 12.0,
                            };
                            if let Some(ref bg) = card_bg {
                                dc.FillRoundedRectangle(&mcard, bg);
                            }
                            dc.DrawRoundedRectangle(&mcard, &self.dev.border_brush, 0.7, None);
                            let t_u16: Vec<u16> = title.encode_utf16().collect();
                            dc.DrawText(&t_u16, &self.typo.title_format, &D2D_RECT_F { left: gx + 12.0, top: gy + 8.0, right: gx + cw * 0.6, bottom: gy + 26.0 }, &self.dev.muted_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                            let s_u16: Vec<u16> = sub_val.encode_utf16().collect();
                            dc.DrawText(&s_u16, &self.typo.meta_format, &D2D_RECT_F { left: gx + cw * 0.5, top: gy + 8.0, right: gx + cw - 12.0, bottom: gy + 26.0 }, &self.dev.muted_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                            let m_u16: Vec<u16> = main_val.encode_utf16().collect();
                            dc.DrawText(&m_u16, &self.typo.title_format, &D2D_RECT_F { left: gx + 12.0, top: gy + 28.0, right: gx + cw - 12.0, bottom: gy + 50.0 }, &self.dev.text_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                            let bt = D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F { left: gx + 12.0, top: gy + 54.0, right: gx + cw - 12.0, bottom: gy + 58.0 },
                                radiusX: 2.0,
                                radiusY: 2.0,
                            };
                            dc.FillRoundedRectangle(&bt, &self.dev.border_brush);
                            let fw = ((cw - 24.0) * frac.clamp(0.05, 1.0)).max(6.0);
                            let bf = D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F { left: gx + 12.0, top: gy + 54.0, right: gx + 12.0 + fw, bottom: gy + 58.0 },
                                radiusX: 2.0,
                                radiusY: 2.0,
                            };
                            dc.FillRoundedRectangle(&bf, blue_accent.as_ref().unwrap_or(&self.dev.accent_brush));
                        }

                        let pcard = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: pad, top: 344.0, right: w - pad, bottom: 490.0 },
                            radiusX: 13.0,
                            radiusY: 13.0,
                        };
                        if let Some(ref bg) = card_bg {
                            dc.FillRoundedRectangle(&pcard, bg);
                        }
                        dc.DrawRoundedRectangle(&pcard, &self.dev.border_brush, 0.7, None);
                        let ph: Vec<u16> = "顶栏状态监视项（点击切换）".encode_utf16().collect();
                        dc.DrawText(&ph, &self.typo.title_format, &D2D_RECT_F { left: pad + 14.0, top: 352.0, right: w - pad - 14.0, bottom: 372.0 }, &self.dev.muted_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                        let mon_rows = [
                            ("顶栏状态监视胶囊", tele.bar_visible, ControlCenterAction::ToggleMonitorOnBar),
                            ("显示 CPU 实时占用", tele.show_cpu, ControlCenterAction::ToggleMonitorCpu),
                            ("显示内存实时占用", tele.show_ram, ControlCenterAction::ToggleMonitorRam),
                            ("显示实时下行网速", tele.show_net, ControlCenterAction::ToggleMonitorNet),
                        ];
                        for (i, (lbl, on, act)) in mon_rows.iter().enumerate() {
                            let ty = 376.0 + (i as f32) * 27.0;
                            let hov = hovered_action == *act;
                            if hov {
                                let rrc = D2D1_ROUNDED_RECT {
                                    rect: D2D_RECT_F { left: pad + 8.0, top: ty, right: w - pad - 8.0, bottom: ty + 25.0 },
                                    radiusX: 6.0,
                                    radiusY: 6.0,
                                };
                                self.draw_fluent_button(&rrc, true, *on, pressed);
                            }
                            let lu16: Vec<u16> = lbl.encode_utf16().collect();
                            dc.DrawText(&lu16, &self.typo.title_format, &D2D_RECT_F { left: pad + 16.0, top: ty + 2.0, right: w - pad - 64.0, bottom: ty + 23.0 }, &self.dev.text_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                            let st_u16: Vec<u16> = if *on { "已开启" } else { "已关闭" }.encode_utf16().collect();
                            dc.DrawText(&st_u16, &self.typo.meta_format, &D2D_RECT_F { left: w - pad - 72.0, top: ty + 2.0, right: w - pad - 14.0, bottom: ty + 23.0 }, if *on { blue_accent.as_ref().unwrap_or(&self.dev.text_brush) } else { &self.dev.muted_brush }, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                        }

                        dc.FillRectangle(
                            &D2D_RECT_F { left: pad, top: 498.0, right: w - pad, bottom: 499.0 },
                            &self.dev.border_brush,
                        );
                        let tm_u16: Vec<u16> = "打开任务管理器".encode_utf16().collect();
                        dc.DrawText(&tm_u16, &self.typo.title_format, &D2D_RECT_F { left: pad + 4.0, top: 506.0, right: pad + 106.0, bottom: 530.0 }, &self.dev.muted_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                        let kc = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: pad + 106.0, top: 508.0, right: pad + 194.0, bottom: 528.0 },
                            radiusX: 5.0,
                            radiusY: 5.0,
                        };
                        if let Some(ref kb) = keycap_bg {
                            dc.FillRoundedRectangle(&kc, kb);
                        }
                        let cse: Vec<u16> = "Ctrl Shift Esc".encode_utf16().collect();
                        dc.DrawText(&cse, &self.typo.dock_format, &kc.rect, &self.dev.muted_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                        let pin_u16: Vec<u16> = if tele.bar_visible { "已固定状态栏" } else { "固定到状态栏" }.encode_utf16().collect();
                        dc.DrawText(
                            &pin_u16,
                            &self.typo.meta_format,
                            &D2D_RECT_F { left: w - pad - 104.0, top: 506.0, right: w - pad - 2.0, bottom: 530.0 },
                            if tele.bar_visible { blue_accent.as_ref().unwrap_or(&self.dev.text_brush) } else { &self.dev.muted_brush },
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                    dc.SetTransform(&cc_ident);
                    dc.PopAxisAlignedClip();

                    dc.PopAxisAlignedClip();
                }

                dc.EndDraw(None, None).map_err(|e| GpuError::HResult(e.code().0 as u32))?;
                let hr = surface.swap_chain.Present(0, DXGI_PRESENT(0));
                if hr.is_err() {
                    return Err(GpuError::HResult(hr.0 as u32));
                }
            }
            Ok(())
        }

        pub fn render_monitor_popup(
            &self,
            surface: &WindowSurface,
            telemetry: &ControlCenterTelemetry,
            hovered_action: MonitorPopupAction,
            pressed: bool,
            cursor_dip: Option<(f32, f32)>,
            open_progress: f32,
        ) -> Result<(), GpuError> {
            let scale = 96.0 / surface.dpi.max(96.0);
            let w = surface.width_px as f32 * scale;
            let full_h = surface.height_px as f32 * scale;
            let p = open_progress.clamp(0.0, 1.0);
            let vis_h = (full_h * p).max(2.0);

            unsafe {
                let dc = &self.dev.d2d_context;
                dc.SetTarget(&surface.target_bitmap);
                dc.SetDpi(surface.dpi, surface.dpi);
                dc.BeginDraw();
                dc.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));

                if p > 0.05 {
                    let from_bot = self.open_from_bottom.get();
                    let clip_top = if from_bot { (full_h - vis_h).max(0.0) } else { 0.0 };
                    let clip_bot = if from_bot { full_h } else { vis_h };
                    let clip_rc = D2D_RECT_F { left: 0.0, top: clip_top, right: w, bottom: clip_bot };
                    dc.PushAxisAlignedClip(&clip_rc, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);

                    let panel = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: 0.5,
                            top: if from_bot { (clip_top + 0.5).min((full_h - 1.5).max(0.5)) } else { 0.5 },
                            right: (w - 0.5).max(1.0),
                            bottom: (clip_bot - 0.5).max(1.5),
                        },
                        radiusX: 14.0,
                        radiusY: 14.0,
                    };
                    self.draw_obsidian_panel(&panel, 1.0, 0.95);
                    self.draw_panel_cursor_glow(&panel, cursor_dip);

                    let pad = MONITOR_POPUP_PAD_DIP;
                    let hdr: Vec<u16> = "⚡ 系统监视".encode_utf16().collect();
                    dc.DrawText(
                        &hdr,
                        &self.typo.title_format,
                        &D2D_RECT_F { left: pad, top: 12.0, right: w - pad - 110.0, bottom: 36.0 },
                        &self.dev.text_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );

                    let sw_rc = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: w - pad - 104.0, top: 12.0, right: w - pad, bottom: 36.0 },
                        radiusX: 12.0,
                        radiusY: 12.0,
                    };
                    let sw_hov = hovered_action == MonitorPopupAction::ToggleBarMonitor;
                    dc.FillRoundedRectangle(
                        &sw_rc,
                        if telemetry.bar_visible {
                            &self.dev.pill_active_brush
                        } else if sw_hov {
                            &self.dev.pill_hover_brush
                        } else {
                            &self.dev.pill_bg_brush
                        },
                    );
                    dc.DrawRoundedRectangle(&sw_rc, if telemetry.bar_visible || sw_hov { &self.dev.accent_brush } else { &self.dev.border_brush }, 0.75, None);
                    let sw_u16: Vec<u16> = (if telemetry.bar_visible { "顶栏显示: 开" } else { "顶栏显示: 关" }).encode_utf16().collect();
                    dc.DrawText(&sw_u16, &self.typo.dock_format, &sw_rc.rect, &self.dev.text_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);

                    let chart_rc = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: pad, top: 46.0, right: w - pad, bottom: 126.0 },
                        radiusX: 10.0,
                        radiusY: 10.0,
                    };
                    dc.FillRoundedRectangle(&chart_rc, &self.dev.pill_bg_brush);
                    dc.DrawRoundedRectangle(&chart_rc, &self.dev.border_brush, 0.7, None);
                    let cpu_lbl = format!("CPU 实时负载: {}%", telemetry.cpu_pct);
                    let cpu_u16: Vec<u16> = cpu_lbl.encode_utf16().collect();
                    dc.DrawText(
                        &cpu_u16,
                        &self.typo.dock_format,
                        &D2D_RECT_F { left: pad + 10.0, top: 50.0, right: w - pad - 10.0, bottom: 70.0 },
                        &self.dev.text_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                    let sp_l = pad + 12.0;
                    let sp_w = (w - pad * 2.0 - 24.0).max(40.0);
                    let sp_t = 74.0f32;
                    let sp_h = 42.0f32;
                    let seg_w = (sp_w / 10.0).max(4.0);
                    for i in 0..10 {
                        let bh = (sp_h * (telemetry.cpu_history[i] as f32 / 100.0).clamp(0.08, 1.0)).max(3.0);
                        let bx = sp_l + (i as f32) * seg_w + 2.0;
                        let bar_rc = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: bx,
                                top: sp_t + sp_h - bh,
                                right: (bx + seg_w - 5.0).max(bx + 2.0),
                                bottom: sp_t + sp_h,
                            },
                            radiusX: 2.0,
                            radiusY: 2.0,
                        };
                        dc.FillRoundedRectangle(&bar_rc, &self.dev.accent_brush);
                    }

                    let half_w = (w - pad * 2.0 - 8.0) * 0.5;
                    let ram_rc = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: pad, top: 134.0, right: pad + half_w, bottom: 176.0 },
                        radiusX: 9.0,
                        radiusY: 9.0,
                    };
                    dc.FillRoundedRectangle(&ram_rc, &self.dev.pill_bg_brush);
                    let ram_s = format!("内存 {}% ({:.1}/{:.0}G)", telemetry.ram_pct, telemetry.ram_used_gb, telemetry.ram_total_gb);
                    let ram_u16: Vec<u16> = ram_s.encode_utf16().collect();
                    dc.DrawText(&ram_u16, &self.typo.dock_format, &ram_rc.rect, &self.dev.text_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);

                    let net_rc = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: pad + half_w + 8.0, top: 134.0, right: w - pad, bottom: 176.0 },
                        radiusX: 9.0,
                        radiusY: 9.0,
                    };
                    dc.FillRoundedRectangle(&net_rc, &self.dev.pill_bg_brush);
                    let net_s = format!("↓ {}  ↑ {}", telemetry.net_down_label, telemetry.net_up_label);
                    let net_u16: Vec<u16> = net_s.encode_utf16().collect();
                    dc.DrawText(&net_u16, &self.typo.dock_format, &net_rc.rect, &self.dev.text_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);

                    let seg = (w - pad * 2.0 - 12.0) / 3.0;
                    let mpills = [
                        (0, "显示 CPU", telemetry.show_cpu, MonitorPopupAction::ToggleCpu),
                        (1, "显示内存", telemetry.show_ram, MonitorPopupAction::ToggleRam),
                        (2, "显示网速", telemetry.show_net, MonitorPopupAction::ToggleNet),
                    ];
                    for (i, lbl, on, act) in mpills {
                        let l = pad + (i as f32) * (seg + 6.0);
                        let rc = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: l, top: 186.0, right: l + seg, bottom: 214.0 },
                            radiusX: 8.0,
                            radiusY: 8.0,
                        };
                        let hov = hovered_action == act;
                        dc.FillRoundedRectangle(&rc, if on { &self.dev.pill_active_brush } else if hov { &self.dev.pill_hover_brush } else { &self.dev.pill_bg_brush });
                        dc.DrawRoundedRectangle(&rc, if on || hov { &self.dev.accent_brush } else { &self.dev.border_brush }, 0.65, None);
                        let u16s: Vec<u16> = lbl.encode_utf16().collect();
                        dc.DrawText(&u16s, &self.typo.dock_format, &rc.rect, if on { &self.dev.text_brush } else { &self.dev.muted_brush }, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                    }

                    let tm_rc = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: pad, top: full_h - pad - 32.0, right: w - pad, bottom: full_h - pad },
                        radiusX: 9.0,
                        radiusY: 9.0,
                    };
                    self.draw_fluent_button(
                        &tm_rc,
                        hovered_action == MonitorPopupAction::OpenTaskManager,
                        false,
                        pressed,
                    );
                    self.draw_reveal_highlight(&tm_rc, cursor_dip, 110.0, 0.16, 0.55);
                    let tm_u16: Vec<u16> = "打开任务管理器 (Ctrl+Shift+Esc)".encode_utf16().collect();
                    dc.DrawText(&tm_u16, &self.typo.dock_format, &tm_rc.rect, &self.dev.text_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);

                    dc.PopAxisAlignedClip();
                }

                dc.EndDraw(None, None).map_err(|e| self.dev.map_present_error(e.code().0))?;
                dc.SetTarget(None);
                let hr = surface.swap_chain.Present(0, DXGI_PRESENT(0));
                if hr.is_err() {
                    return Err(self.dev.map_present_error(hr.0));
                }
                let _ = self.dev.dcomp_device.Commit();
            }
            Ok(())
        }

        /// Renders the standalone Live Privacy Activity Popover (mutually exclusive).
        pub fn render_privacy_popup(
            &self,
            surface: &WindowSurface,
            mic_app: Option<&str>,
            loc_app: Option<&str>,
            cam_app: Option<&str>,
            mic_muted: bool,
            hovered_action: PrivacyPopupAction,
            pressed: bool,
            cursor_dip: Option<(f32, f32)>,
            open_progress: f32,
        ) -> Result<(), GpuError> {
            let scale = 96.0 / surface.dpi.max(96.0);
            let w = surface.width_px as f32 * scale;
            let full_h = surface.height_px as f32 * scale;
            let p = open_progress.clamp(0.0, 1.0);
            let vis_h = (full_h * p).max(2.0);

            unsafe {
                let dc = &self.dev.d2d_context;
                dc.SetTarget(&surface.target_bitmap);
                dc.SetDpi(surface.dpi, surface.dpi);
                dc.BeginDraw();
                dc.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));

                if p > 0.05 {
                    let from_bot = self.open_from_bottom.get();
                    let clip_top = if from_bot { (full_h - vis_h).max(0.0) } else { 0.0 };
                    let clip_bot = if from_bot { full_h } else { vis_h };
                    let clip_rc = D2D_RECT_F { left: 0.0, top: clip_top, right: w, bottom: clip_bot };
                    dc.PushAxisAlignedClip(&clip_rc, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);

                    let panel = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: 0.5,
                            top: if from_bot { (clip_top + 0.5).min((full_h - 1.5).max(0.5)) } else { 0.5 },
                            right: (w - 0.5).max(1.0),
                            bottom: (clip_bot - 0.5).max(1.5),
                        },
                        radiusX: 14.0,
                        radiusY: 14.0,
                    };
                    self.draw_obsidian_panel(&panel, 1.0, 0.95);
                    self.draw_panel_cursor_glow(&panel, cursor_dip);

                    let pad = PRIVACY_POPUP_PAD_DIP;
                    let hdr: Vec<u16> = "● 实时活动与隐私占用".encode_utf16().collect();
                    dc.DrawText(
                        &hdr,
                        &self.typo.title_format,
                        &D2D_RECT_F { left: pad, top: 12.0, right: w - pad, bottom: 34.0 },
                        &self.dev.text_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );

                    let mut y = 42.0f32;
                    let rows = [
                        ("🎙 麦克风", mic_app),
                        ("📍 地理位置", loc_app),
                        ("📷 摄像头", cam_app),
                    ];
                    for (kind, app_opt) in rows {
                        let rc = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: pad, top: y, right: w - pad, bottom: y + 28.0 },
                            radiusX: 8.0,
                            radiusY: 8.0,
                        };
                        dc.FillRoundedRectangle(&rc, if app_opt.is_some() { &self.dev.pill_active_brush } else { &self.dev.pill_bg_brush });
                        let txt = match app_opt {
                            Some(app) => format!("{kind}: {app} 使用中"),
                            None => format!("{kind}: 空闲"),
                        };
                        let u16s: Vec<u16> = txt.encode_utf16().collect();
                        dc.DrawText(
                            &u16s,
                            &self.typo.dock_format,
                            &D2D_RECT_F { left: pad + 10.0, top: y, right: w - pad - 10.0, bottom: y + 28.0 },
                            if app_opt.is_some() { &self.dev.text_brush } else { &self.dev.muted_brush },
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                        y += 33.0;
                    }

                    let foot_t = full_h - pad - 32.0;
                    let seg = (w - pad * 2.0 - 12.0) / 3.0;
                    let btns = [
                        (0, if mic_muted { "取消静音" } else { "一键静音" }, PrivacyPopupAction::ToggleMicMute),
                        (1, "麦克风权限", PrivacyPopupAction::OpenMicPrivacy),
                        (2, "位置权限", PrivacyPopupAction::OpenLocPrivacy),
                    ];
                    for (i, lbl, act) in btns {
                        let l = pad + (i as f32) * (seg + 6.0);
                        let rc = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: l, top: foot_t, right: l + seg, bottom: full_h - pad },
                            radiusX: 8.0,
                            radiusY: 8.0,
                        };
                        let hov = hovered_action == act;
                        self.draw_fluent_button(&rc, hov, act == PrivacyPopupAction::ToggleMicMute && mic_muted, pressed);
                        self.draw_reveal_highlight(&rc, cursor_dip, 88.0, 0.16, 0.55);
                        let u16s: Vec<u16> = lbl.encode_utf16().collect();
                        dc.DrawText(&u16s, &self.typo.dock_format, &rc.rect, &self.dev.text_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                    }

                    dc.PopAxisAlignedClip();
                }

                dc.EndDraw(None, None).map_err(|e| self.dev.map_present_error(e.code().0))?;
                dc.SetTarget(None);
                let hr = surface.swap_chain.Present(0, DXGI_PRESENT(0));
                if hr.is_err() {
                    return Err(self.dev.map_present_error(hr.0));
                }
                let _ = self.dev.dcomp_device.Commit();
            }
            Ok(())
        }

        /// Renders the unified Start-Menu-style Quick Flyout Popover for Wi-Fi, Bluetooth, and IME.
        #[allow(clippy::too_many_arguments)]
        /// Renders the standalone LumaShell Settings Window (Obsidian/Light hot-swap glass,
        /// Start-Menu reveal highlight, 4 tabs consolidating Dock merge/style, Theme, Monitor & Shortcuts).
        /// Reusable Fluent Toggle Row (consistent card + Reveal Highlight + pill switch).
        unsafe fn draw_settings_toggle_row(
            &self,
            x0: f32,
            top: f32,
            x1: f32,
            h: f32,
            label: &str,
            on: bool,
            hovered: bool,
            pressed: bool,
            cursor_dip: Option<(f32, f32)>,
        ) {
            unsafe {
            let dc = &self.dev.d2d_context;
            let rc = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F { left: x0, top, right: x1, bottom: top + h },
                radiusX: 10.0,
                radiusY: 10.0,
            };
            self.draw_fluent_button(&rc, hovered, on, pressed);
            self.draw_reveal_highlight(&rc, cursor_dip, 110.0, 0.14, 0.48);
            let lu16: Vec<u16> = label.encode_utf16().collect();
            dc.DrawText(
                &lu16,
                &self.typo.title_format,
                &D2D_RECT_F { left: x0 + 14.0, top: top + 6.0, right: x1 - 92.0, bottom: top + h - 6.0 },
                &self.dev.text_brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
            let st_u16: Vec<u16> = if on { "开" } else { "关" }.encode_utf16().collect();
            dc.DrawText(
                &st_u16,
                &self.typo.dock_format,
                &D2D_RECT_F { left: x1 - 84.0, top: top + 6.0, right: x1 - 58.0, bottom: top + h - 6.0 },
                if on { &self.dev.text_brush } else { &self.dev.muted_brush },
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
            self.draw_toggle_switch(x1 - 12.0, top + h * 0.5, on, hovered, pressed && hovered);
            }
        }

        /// Reusable Fluent Radio Selection Card (title + subtitle + circular radio indicator).
        unsafe fn draw_settings_radio_card(
            &self,
            x0: f32,
            top: f32,
            x1: f32,
            h: f32,
            title: &str,
            desc: &str,
            selected: bool,
            hovered: bool,
            pressed: bool,
            cursor_dip: Option<(f32, f32)>,
        ) {
            unsafe {
            let dc = &self.dev.d2d_context;
            let rc = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F { left: x0, top, right: x1, bottom: top + h },
                radiusX: 11.0,
                radiusY: 11.0,
            };
            self.draw_fluent_button(&rc, hovered, selected, pressed);
            self.draw_reveal_highlight(&rc, cursor_dip, 120.0, 0.16, 0.54);
            let tu16: Vec<u16> = title.encode_utf16().collect();
            dc.DrawText(
                &tu16,
                &self.typo.title_format,
                &D2D_RECT_F { left: x0 + 14.0, top: top + 8.0, right: x1 - 52.0, bottom: top + 28.0 },
                &self.dev.text_brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
            let du16: Vec<u16> = desc.encode_utf16().collect();
            dc.DrawText(
                &du16,
                &self.typo.dock_format,
                &D2D_RECT_F { left: x0 + 14.0, top: top + 30.0, right: x1 - 52.0, bottom: top + 50.0 },
                &self.dev.muted_brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
            // Crisp Fluent circular radio indicator
            let rx = x1 - 24.0;
            let ry = top + h * 0.5;
            let mut pt = D2D1_ELLIPSE::default().point;
            pt.X = rx;
            pt.Y = ry;
            let outer = D2D1_ELLIPSE { point: pt, radiusX: 8.5, radiusY: 8.5 };
            dc.DrawEllipse(
                &outer,
                if selected { &self.dev.accent_brush } else { &self.dev.border_brush },
                1.5,
                None,
            );
            if selected {
                let inner = D2D1_ELLIPSE { point: pt, radiusX: 4.5, radiusY: 4.5 };
                dc.FillEllipse(&inner, &self.dev.accent_brush);
            }
            }
        }

        /// Reusable Fluent Segmented Control (unified pill track + active segment + Reveal Highlight).
        unsafe fn draw_settings_segmented_control(
            &self,
            x0: f32,
            top: f32,
            x1: f32,
            h: f32,
            labels: &[&str],
            active_idx: usize,
            hovered_idx: Option<usize>,
            pressed: bool,
            cursor_dip: Option<(f32, f32)>,
        ) {
            unsafe {
            if labels.is_empty() {
                return;
            }
            let dc = &self.dev.d2d_context;
            let track = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F { left: x0, top, right: x1, bottom: top + h },
                radiusX: 10.0,
                radiusY: 10.0,
            };
            dc.FillRoundedRectangle(&track, &self.dev.pill_bg_brush);
            dc.DrawRoundedRectangle(&track, &self.dev.border_brush, 0.8, None);
            let seg_w = (x1 - x0 - 8.0) / (labels.len() as f32);
            for (i, lbl) in labels.iter().enumerate() {
                let sx0 = x0 + 4.0 + (i as f32) * seg_w;
                let s_rc = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F { left: sx0 + 1.0, top: top + 4.0, right: sx0 + seg_w - 1.0, bottom: top + h - 4.0 },
                    radiusX: 7.0,
                    radiusY: 7.0,
                };
                let act = i == active_idx;
                let hov = hovered_idx == Some(i);
                if act || hov {
                    self.draw_fluent_button(&s_rc, hov, act, pressed && hov);
                }
                self.draw_reveal_highlight(&s_rc, cursor_dip, 84.0, 0.14, 0.46);
                let lu16: Vec<u16> = lbl.encode_utf16().collect();
                dc.DrawText(
                    &lu16,
                    &self.typo.dock_format,
                    &s_rc.rect,
                    if act { &self.dev.text_brush } else { &self.dev.muted_brush },
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
            }
            }
        }

        /// Reusable Fluent Secondary Action Button.
        unsafe fn draw_settings_action_button(
            &self,
            x0: f32,
            top: f32,
            x1: f32,
            h: f32,
            label: &str,
            hovered: bool,
            pressed: bool,
            cursor_dip: Option<(f32, f32)>,
        ) {
            unsafe {
            let dc = &self.dev.d2d_context;
            let rc = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F { left: x0, top, right: x1, bottom: top + h },
                radiusX: 10.0,
                radiusY: 10.0,
            };
            self.draw_fluent_button(&rc, hovered, false, pressed && hovered);
            self.draw_reveal_highlight(&rc, cursor_dip, 110.0, 0.14, 0.48);
            let lu16: Vec<u16> = label.encode_utf16().collect();
            dc.DrawText(
                &lu16,
                &self.typo.dock_format,
                &rc.rect,
                &self.dev.text_brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
            }
        }

        pub fn render_settings_window(
            &self,
            surface: &WindowSurface,
            state: &SettingsWinState,
            hovered_action: SettingsWinAction,
            pressed: bool,
            cursor_dip: Option<(f32, f32)>,
            open_progress: f32,
        ) -> Result<(), GpuError> {
            let scale = 96.0 / surface.dpi.max(96.0);
            let w = surface.width_px as f32 * scale;
            let h = surface.height_px as f32 * scale;
            let p = open_progress.clamp(0.0, 1.0);

            unsafe {
                let dc = &self.dev.d2d_context;
                dc.SetTarget(&surface.target_bitmap);
                dc.SetDpi(surface.dpi, surface.dpi);
                dc.BeginDraw();
                dc.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));

                if p > 0.02 {
                    let vis_h = (h * p).max(2.0);
                    dc.PushAxisAlignedClip(
                        &D2D_RECT_F { left: 0.0, top: 0.0, right: w, bottom: vis_h },
                        D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    );

                    // Outer window frosted obsidian glass frame
                    let bg_rr = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: 1.0, top: 1.0, right: w - 1.0, bottom: h - 1.0 },
                        radiusX: 16.0,
                        radiusY: 16.0,
                    };
                    dc.FillRoundedRectangle(&bg_rr, &self.dev.panel_bg_brush);
                    dc.DrawRoundedRectangle(&bg_rr, &self.dev.border_brush, 1.0, None);

                    // Top header bar
                    let title_u16: Vec<u16> = "Luma 设置".encode_utf16().collect();
                    dc.DrawText(
                        &title_u16,
                        &self.typo.title_format,
                        &D2D_RECT_F { left: 18.0, top: 8.0, right: w - 56.0, bottom: SETTINGS_HEADER_H_DIP - 4.0 },
                        &self.dev.text_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );

                    // r129: Native Windows 11 46x32 DIP flush top-right Close button (#C42B1C hover / #B0261A pressed)
                    let close_rect = D2D_RECT_F { left: w - 46.0, top: 0.0, right: w, bottom: 32.0 };
                    let close_hov = hovered_action == SettingsWinAction::Close;
                    if close_hov {
                        let ccol = if pressed {
                            D2D1_COLOR_F { r: 0.690, g: 0.149, b: 0.102, a: 1.0 } // #B0261A
                        } else {
                            D2D1_COLOR_F { r: 0.769, g: 0.169, b: 0.110, a: 1.0 } // #C42B1C
                        };
                        if let Ok(cbr) = dc.CreateSolidColorBrush(&ccol, None) {
                            dc.FillRectangle(&close_rect, &cbr);
                        }
                    }
                    let cx = w - 23.0;
                    let cy = 16.0;
                    let xcol = if close_hov {
                        D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 1.0 }
                    } else {
                        D2D1_COLOR_F { r: 0.90, g: 0.93, b: 0.97, a: 0.95 }
                    };
                    if let Ok(xbr) = dc.CreateSolidColorBrush(&xcol, None) {
                        let mut p1 = D2D1_ELLIPSE::default().point;
                        let mut p2 = D2D1_ELLIPSE::default().point;
                        let mut p3 = D2D1_ELLIPSE::default().point;
                        let mut p4 = D2D1_ELLIPSE::default().point;
                        p1.X = cx - 5.0; p1.Y = cy - 5.0;
                        p2.X = cx + 5.0; p2.Y = cy + 5.0;
                        p3.X = cx + 5.0; p3.Y = cy - 5.0;
                        p4.X = cx - 5.0; p4.Y = cy + 5.0;
                        dc.DrawLine(p1, p2, &xbr, 1.1, None);
                        dc.DrawLine(p3, p4, &xbr, 1.1, None);
                    }

                    // Header hairline divider & sidebar vertical divider
                    dc.FillRectangle(
                        &D2D_RECT_F { left: 12.0, top: SETTINGS_HEADER_H_DIP, right: w - 12.0, bottom: SETTINGS_HEADER_H_DIP + 1.0 },
                        &self.dev.border_brush,
                    );
                    dc.FillRectangle(
                        &D2D_RECT_F { left: SETTINGS_SIDEBAR_W_DIP, top: SETTINGS_HEADER_H_DIP + 8.0, right: SETTINGS_SIDEBAR_W_DIP + 1.0, bottom: h - 14.0 },
                        &self.dev.border_brush,
                    );

                    // Left unified 7-tab navigation
                    let nav_tabs = [
                        (0usize, "Dock 栏"),
                        (1usize, "外观与动效"),
                        (2usize, "顶栏与监视"),
                        (3usize, "显示器亮度"),
                        (4usize, "文件管理"),
                        (5usize, "右键菜单"),
                        (6usize, "接管与更新"),
                    ];
                    for (idx, lbl) in nav_tabs {
                        let top = SETTINGS_HEADER_H_DIP + 10.0 + (idx as f32) * 42.0;
                        let rc = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: 12.0, top, right: SETTINGS_SIDEBAR_W_DIP - 10.0, bottom: top + 36.0 },
                            radiusX: 9.0,
                            radiusY: 9.0,
                        };
                        let active = state.active_tab == idx;
                        let hov = hovered_action == SettingsWinAction::SelectTab(idx);
                        self.draw_fluent_button(&rc, hov, active, pressed);
                        self.draw_reveal_highlight(&rc, cursor_dip, 92.0, 0.15, 0.50);
                        if active {
                            let bar = D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F { left: 15.0, top: top + 9.0, right: 18.0, bottom: top + 27.0 },
                                radiusX: 1.5,
                                radiusY: 1.5,
                            };
                            dc.FillRoundedRectangle(&bar, &self.dev.accent_brush);
                        }
                        let lu16: Vec<u16> = lbl.encode_utf16().collect();
                        dc.DrawText(
                            &lu16,
                            &self.typo.title_format,
                            &D2D_RECT_F { left: 26.0, top, right: SETTINGS_SIDEBAR_W_DIP - 14.0, bottom: top + 36.0 },
                            if active { &self.dev.text_brush } else { &self.dev.muted_brush },
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }

                    // Right content pane header
                    let cx0 = SETTINGS_SIDEBAR_W_DIP + 16.0;
                    let cx1 = w - 22.0;
                    let sec_title = match state.active_tab {
                        0 => "Dock 栏合并与排列",
                        1 => "外观主题与全局动效",
                        2 => "顶栏状态监视与托盘",
                        3 => "显示器亮度控制 (DDC/CI)",
                        4 => "文件管理器常规与默认视图",
                        5 => "右键菜单与系统扩展（全局同步）",
                        _ => "LumaShell 快捷键与环境",
                    };
                    let st_u16: Vec<u16> = sec_title.encode_utf16().collect();
                    dc.DrawText(
                        &st_u16,
                        &self.typo.title_format,
                        &D2D_RECT_F { left: cx0, top: SETTINGS_HEADER_H_DIP + 12.0, right: cx1, bottom: SETTINGS_HEADER_H_DIP + 38.0 },
                        &self.dev.text_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );

                    // Clipped scrollable content area
                    let content_top = SETTINGS_HEADER_H_DIP + 46.0;
                    let content_bottom = h - 14.0;
                    let viewport_h = (content_bottom - content_top).max(80.0);
                    let total_h = settings_tab_content_height(state.active_tab, state.monitors.len());
                    let max_scroll = (total_h - viewport_h).max(0.0);
                    let sy = state.scroll_y.clamp(0.0, max_scroll);
                    let adj_cursor = cursor_dip.map(|(mx, my)| (mx, my + sy));

                    dc.PushAxisAlignedClip(
                        &D2D_RECT_F { left: cx0 - 2.0, top: content_top, right: w - 6.0, bottom: content_bottom },
                        D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    );
                    let base_y = content_top - sy;

                    match state.active_tab {
                        0 => {
                            let opts = [
                                (0u8, "合并紧凑", "同应用多窗口自动合并为单图标，显示堆叠角标与悬停预览"),
                                (1u8, "独立紧凑", "每个打开窗口单独占据一个紧凑图标，适合多窗直达"),
                                (2u8, "详细胶囊", "展开显示应用图标与窗口标题文字胶囊"),
                            ];
                            for (idx, title, desc) in opts {
                                let top = base_y + (idx as f32) * 64.0;
                                self.draw_settings_radio_card(
                                    cx0,
                                    top,
                                    cx1,
                                    56.0,
                                    title,
                                    desc,
                                    state.dock_style_idx == idx,
                                    hovered_action == SettingsWinAction::SetDockStyle(idx),
                                    pressed,
                                    adj_cursor,
                                );
                            }
                            let rst_top = base_y + 3.0 * 64.0 + 14.0;
                            self.draw_settings_action_button(
                                cx0,
                                rst_top,
                                cx1,
                                38.0,
                                "重置 Dock 栏应用排序",
                                hovered_action == SettingsWinAction::ResetDockOrder,
                                pressed,
                                adj_cursor,
                            );
                        }
                        1 => {
                            let opts = [
                                (0u8, "深色黑曜石", "纯中性曜黑磨砂玻璃与雪白文字，无蓝偏色（默认推荐）"),
                                (1u8, "浅色磨砂", "通透浅珠光玻璃配深墨黑高对比度文字，点击即刻热切换"),
                                (2u8, "跟随系统", "自动跟随 Windows 系统的深色/浅色应用主题设置"),
                            ];
                            for (idx, title, desc) in opts {
                                let top = base_y + (idx as f32) * 64.0;
                                self.draw_settings_radio_card(
                                    cx0,
                                    top,
                                    cx1,
                                    56.0,
                                    title,
                                    desc,
                                    state.theme_mode_idx == idx,
                                    hovered_action == SettingsWinAction::SetThemeMode(idx),
                                    pressed,
                                    adj_cursor,
                                );
                            }
                            let hdr_top = base_y + 3.0 * 64.0 + 12.0;
                            let mh_u16: Vec<u16> = "全局动效强度（桌面 · Dock · 弹出层 · 文件管理实时同步）".encode_utf16().collect();
                            dc.DrawText(
                                &mh_u16,
                                &self.typo.dock_format,
                                &D2D_RECT_F { left: cx0 + 2.0, top: hdr_top, right: cx1, bottom: hdr_top + 20.0 },
                                &self.dev.muted_brush,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                            let m_top = hdr_top + 24.0;
                            let m_hov = match hovered_action {
                                SettingsWinAction::SetMotionLevel(i) => Some(i as usize),
                                _ => None,
                            };
                            self.draw_settings_segmented_control(
                                cx0,
                                m_top,
                                cx1,
                                40.0,
                                &["关闭", "弱", "全部"],
                                state.motion_level_idx as usize,
                                m_hov,
                                pressed,
                                adj_cursor,
                            );
                            let desc_txt = match state.motion_level_idx {
                                0 => "当前：关闭 — 零动画定时器与光辉绘制，最低 CPU/GPU 占用",
                                1 => "当前：弱 — 轻量快收敛过渡，无过冲弹跳与高频跟随光辉",
                                _ => "当前：全部 — 完整 180Hz 阻尼弹簧、惯性滚动与 Fluent 光辉",
                            };
                            let dm_u16: Vec<u16> = desc_txt.encode_utf16().collect();
                            dc.DrawText(
                                &dm_u16,
                                &self.typo.dock_format,
                                &D2D_RECT_F { left: cx0 + 4.0, top: m_top + 46.0, right: cx1, bottom: m_top + 66.0 },
                                &self.dev.muted_brush,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                        2 => {
                            let ph_u16: Vec<u16> = "状态栏位置".encode_utf16().collect();
                            dc.DrawText(
                                &ph_u16,
                                &self.typo.title_format,
                                &D2D_RECT_F { left: cx0 + 2.0, top: base_y, right: cx1, bottom: base_y + 18.0 },
                                &self.dev.muted_brush,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                            let p_hov = match hovered_action {
                                SettingsWinAction::SetTopbarPosition(false) => Some(0usize),
                                SettingsWinAction::SetTopbarPosition(true) => Some(1usize),
                                _ => None,
                            };
                            self.draw_settings_segmented_control(
                                cx0,
                                base_y + 22.0,
                                cx1,
                                38.0,
                                &["紧贴顶部（占用顶栏空间）", "底部与 Dock 同层（不占任务栏）"],
                                if state.topbar_bottom { 1 } else { 0 },
                                p_hov,
                                pressed,
                                adj_cursor,
                            );
                            let tbase = base_y + 68.0;
                            let toggles = [
                                ("顶栏显示状态监视胶囊", state.show_monitor_bar, SettingsWinAction::ToggleMonitorBar),
                                ("显示 CPU 实时占用", state.show_cpu, SettingsWinAction::ToggleMonitorCpu),
                                ("显示内存实时占用", state.show_ram, SettingsWinAction::ToggleMonitorRam),
                                ("显示实时下行网速", state.show_net, SettingsWinAction::ToggleMonitorNet),
                            ];
                            for (i, (label, on, act)) in toggles.iter().enumerate() {
                                self.draw_settings_toggle_row(
                                    cx0,
                                    tbase + (i as f32) * 50.0,
                                    cx1,
                                    42.0,
                                    label,
                                    *on,
                                    hovered_action == *act,
                                    pressed,
                                    adj_cursor,
                                );
                            }
                            let rst_top = tbase + 4.0 * 50.0 + 12.0;
                            self.draw_settings_action_button(
                                cx0,
                                rst_top,
                                cx1,
                                38.0,
                                "恢复默认顶栏托盘与快捷固定项",
                                hovered_action == SettingsWinAction::ResetPinnedControls,
                                pressed,
                                adj_cursor,
                            );
                        }
                        3 => {
                            self.draw_settings_toggle_row(
                                cx0,
                                base_y,
                                cx1,
                                42.0,
                                "同步所有显示器亮度",
                                state.link_brightness,
                                hovered_action == SettingsWinAction::ToggleLinkBrightness,
                                pressed,
                                adj_cursor,
                            );
                            let cards_top = base_y + 54.0;
                            let sl = cx0 + 14.0;
                            let sr = (cx1 - 54.0).max(sl + 80.0);
                            if state.monitors.is_empty() {
                                let em_u16: Vec<u16> = "正在检测物理显示器 DDC/CI 亮度...".encode_utf16().collect();
                                dc.DrawText(
                                    &em_u16,
                                    &self.typo.title_format,
                                    &D2D_RECT_F { left: cx0 + 10.0, top: cards_top + 12.0, right: cx1 - 10.0, bottom: cards_top + 42.0 },
                                    &self.dev.muted_brush,
                                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                    DWRITE_MEASURING_MODE_NATURAL,
                                );
                            } else {
                                for (i, m) in state.monitors.iter().take(4).enumerate() {
                                    let ct = cards_top + (i as f32) * 76.0;
                                    let card = D2D1_ROUNDED_RECT {
                                        rect: D2D_RECT_F { left: cx0, top: ct, right: cx1, bottom: ct + 68.0 },
                                        radiusX: 11.0,
                                        radiusY: 11.0,
                                    };
                                    dc.FillRoundedRectangle(&card, &self.dev.pill_bg_brush);
                                    dc.DrawRoundedRectangle(&card, &self.dev.border_brush, 0.7, None);
                                    let nu16: Vec<u16> = m.name.encode_utf16().collect();
                                    dc.DrawText(
                                        &nu16,
                                        &self.typo.title_format,
                                        &D2D_RECT_F { left: cx0 + 14.0, top: ct + 8.0, right: cx1 - 74.0, bottom: ct + 28.0 },
                                        &self.dev.text_brush,
                                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                        DWRITE_MEASURING_MODE_NATURAL,
                                    );
                                    let pct_s = if m.supported {
                                        format!("{}%", (m.brightness * 100.0).round() as u32)
                                    } else {
                                        "软件".to_string()
                                    };
                                    let pu16: Vec<u16> = pct_s.encode_utf16().collect();
                                    dc.DrawText(
                                        &pu16,
                                        &self.typo.dock_format,
                                        &D2D_RECT_F { left: cx1 - 52.0, top: ct + 34.0, right: cx1 - 10.0, bottom: ct + 56.0 },
                                        &self.dev.text_brush,
                                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                        DWRITE_MEASURING_MODE_NATURAL,
                                    );
                                    let cy_s = ct + 45.0;
                                    let track_rr = D2D1_ROUNDED_RECT {
                                        rect: D2D_RECT_F { left: sl, top: cy_s - 3.0, right: sr, bottom: cy_s + 3.0 },
                                        radiusX: 3.0,
                                        radiusY: 3.0,
                                    };
                                    dc.FillRoundedRectangle(&track_rr, &self.dev.border_brush);
                                    let fill_r = sl + (sr - sl) * m.brightness.clamp(0.0, 1.0);
                                    let fill_rr = D2D1_ROUNDED_RECT {
                                        rect: D2D_RECT_F { left: sl, top: cy_s - 3.0, right: fill_r.max(sl + 6.0), bottom: cy_s + 3.0 },
                                        radiusX: 3.0,
                                        radiusY: 3.0,
                                    };
                                    dc.FillRoundedRectangle(&fill_rr, &self.dev.accent_brush);
                                    let mut pt = D2D1_ELLIPSE::default().point;
                                    pt.X = fill_r;
                                    pt.Y = cy_s;
                                    dc.FillEllipse(&D2D1_ELLIPSE { point: pt, radiusX: 7.5, radiusY: 7.5 }, &self.dev.text_brush);
                                    dc.DrawEllipse(&D2D1_ELLIPSE { point: pt, radiusX: 7.5, radiusY: 7.5 }, &self.dev.accent_brush, 1.6, None);
                                }
                            }
                            let ref_top = cards_top + 3.0 * 76.0 + 10.0;
                            self.draw_settings_action_button(
                                cx0,
                                ref_top,
                                cx1,
                                38.0,
                                "重新扫描物理显示器 (DDC/CI)",
                                hovered_action == SettingsWinAction::RefreshMonitors,
                                pressed,
                                adj_cursor,
                            );
                        }
                        4 => {
                            let file_toggles = [
                                (0u8, "显示隐藏的文件和文件夹", state.files_show_hidden),
                                (1u8, "显示受保护的操作系统文件", state.files_show_system),
                                (2u8, "显示已知文件类型的扩展名", state.files_show_extensions),
                                (3u8, "使用复选框选择项目", state.files_show_checkboxes),
                                (4u8, "显示左侧导航窗格", state.files_show_nav_pane),
                                (5u8, "使用紧凑行距视图", state.files_compact_rows),
                                (6u8, "显示右侧预览与详细信息窗格", state.files_preview_open),
                            ];
                            for (i, lbl, on) in file_toggles {
                                let top = base_y + (i as f32) * 48.0;
                                self.draw_settings_toggle_row(
                                    cx0,
                                    top,
                                    cx1,
                                    42.0,
                                    lbl,
                                    on,
                                    hovered_action == SettingsWinAction::ToggleFilesPref(i),
                                    pressed,
                                    adj_cursor,
                                );
                            }
                            let vh_top = base_y + 7.0 * 48.0 + 14.0;
                            let vh_u16: Vec<u16> = "默认文件视图".encode_utf16().collect();
                            dc.DrawText(
                                &vh_u16,
                                &self.typo.dock_format,
                                &D2D_RECT_F { left: cx0 + 2.0, top: vh_top, right: cx1, bottom: vh_top + 20.0 },
                                &self.dev.muted_brush,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                            let view_top = vh_top + 24.0;
                            let v_hov = match hovered_action {
                                SettingsWinAction::SetFilesDefaultView(i) => Some(i as usize),
                                _ => None,
                            };
                            self.draw_settings_segmented_control(
                                cx0,
                                view_top,
                                cx1,
                                40.0,
                                &["详细信息", "大图标", "列表", "分栏"],
                                state.files_default_view_idx as usize,
                                v_hov,
                                pressed,
                                adj_cursor,
                            );
                            let gh_top = view_top + 40.0 + 14.0;
                            let gh_u16: Vec<u16> = "默认分组依据".encode_utf16().collect();
                            dc.DrawText(
                                &gh_u16,
                                &self.typo.dock_format,
                                &D2D_RECT_F { left: cx0 + 2.0, top: gh_top, right: cx1, bottom: gh_top + 20.0 },
                                &self.dev.muted_brush,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                            let grp_top = gh_top + 24.0;
                            let g_hov = match hovered_action {
                                SettingsWinAction::SetFilesGroupBy(i) => Some(i as usize),
                                _ => None,
                            };
                            self.draw_settings_segmented_control(
                                cx0,
                                grp_top,
                                cx1,
                                40.0,
                                &["无", "名称", "日期", "类型", "大小"],
                                state.files_group_by_idx as usize,
                                g_hov,
                                pressed,
                                adj_cursor,
                            );
                        }
                        5 => {
                            self.draw_settings_toggle_row(
                                cx0,
                                base_y,
                                cx1,
                                42.0,
                                "加载系统 Shell 扩展与第三方右键项（火绒 / 7-Zip 等）",
                                state.ctx_load_shell_exts,
                                hovered_action == SettingsWinAction::ToggleCtxMenuPref(0),
                                pressed,
                                adj_cursor,
                            );
                            let sub_hdr = base_y + 50.0;
                            let sh_u16: Vec<u16> = "内置右键菜单项（修改即时同步至文件管理器与桌面）".encode_utf16().collect();
                            dc.DrawText(
                                &sh_u16,
                                &self.typo.dock_format,
                                &D2D_RECT_F { left: cx0 + 2.0, top: sub_hdr, right: cx1, bottom: sub_hdr + 20.0 },
                                &self.dev.muted_brush,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                            let ctx_rows = [
                                (1u8, "打开方式…", state.ctx_show_open_with),
                                (2u8, "在新标签页中打开", state.ctx_show_new_tab),
                                (3u8, "复制路径", state.ctx_show_copy_path),
                                (4u8, "压缩为 ZIP", state.ctx_show_zip),
                                (5u8, "发送到 ▸（系统 SendTo）", state.ctx_show_sendto),
                                (6u8, "底部颜色标记栏", state.ctx_show_tags_row),
                            ];
                            let list_top = base_y + 74.0;
                            for (i, (id, lbl, on)) in ctx_rows.iter().enumerate() {
                                let top = list_top + (i as f32) * 48.0;
                                self.draw_settings_toggle_row(
                                    cx0,
                                    top,
                                    cx1,
                                    42.0,
                                    lbl,
                                    *on,
                                    hovered_action == SettingsWinAction::ToggleCtxMenuPref(*id),
                                    pressed,
                                    adj_cursor,
                                );
                            }
                        }
                        _ => {
                            let takeovers = [
                                ("接管任务栏（顶栏、Dock 与控制中心）", state.takeover_taskbar, SettingsWinAction::ToggleTakeoverTaskbar),
                                ("接管桌面（桌面图标网格、文件夹与右键菜单）", state.takeover_desktop, SettingsWinAction::ToggleTakeoverDesktop),
                                ("接管默认文件管理器（Luma Files · HKCU 无损接管）", state.takeover_file_manager, SettingsWinAction::ToggleTakeoverFileManager),
                            ];
                            for (i, (lbl, on, act)) in takeovers.iter().enumerate() {
                                self.draw_settings_toggle_row(
                                    cx0,
                                    base_y + (i as f32) * 48.0,
                                    cx1,
                                    42.0,
                                    lbl,
                                    *on,
                                    hovered_action == *act,
                                    pressed,
                                    adj_cursor,
                                );
                            }
                            let info_y = base_y + 3.0 * 48.0 + 8.0;
                            let info_lines = [
                                format!("当前任务管理器：{}（按注册表 IFEO 解耦）", state.detected_task_manager),
                                format!("版本 v{} · 更新源 github.com/AYwlilwYA/luma-explorer", state.app_version),
                                state.update_status.clone(),
                            ];
                            for (i, ln) in info_lines.iter().enumerate() {
                                let top = info_y + (i as f32) * 26.0;
                                let lu16: Vec<u16> = ln.encode_utf16().collect();
                                dc.DrawText(
                                    &lu16,
                                    &self.typo.title_format,
                                    &D2D_RECT_F { left: cx0 + 4.0, top, right: cx1 - 4.0, bottom: top + 24.0 },
                                    if i == 2 { &self.dev.text_brush } else { &self.dev.muted_brush },
                                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                    DWRITE_MEASURING_MODE_NATURAL,
                                );
                            }
                            let btn_y = base_y + 3.0 * 48.0 + 96.0;
                            let chk_rc = D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F { left: cx0, top: btn_y, right: cx0 + 132.0, bottom: btn_y + 34.0 },
                                radiusX: 8.0,
                                radiusY: 8.0,
                            };
                            let chov = hovered_action == SettingsWinAction::CheckForUpdates;
                            self.draw_fluent_button(&chk_rc, chov, false, pressed && chov);
                            self.draw_reveal_highlight(&chk_rc, adj_cursor, 96.0, 0.14, 0.42);
                            let cu16: Vec<u16> = "检查更新".encode_utf16().collect();
                            dc.DrawText(&cu16, &self.typo.dock_format, &chk_rc.rect, &self.dev.text_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);

                            let dl_rc = D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F { left: cx0 + 144.0, top: btn_y, right: cx0 + 296.0, bottom: btn_y + 34.0 },
                                radiusX: 8.0,
                                radiusY: 8.0,
                            };
                            let dhov = hovered_action == SettingsWinAction::OpenUpdateDownload;
                            self.draw_fluent_button(&dl_rc, dhov, state.has_update_download, pressed && dhov);
                            self.draw_reveal_highlight(&dl_rc, adj_cursor, 96.0, 0.14, 0.42);
                            let du16: Vec<u16> = if state.has_update_download { "下载并安装更新" } else { "打开发布页面" }.encode_utf16().collect();
                            dc.DrawText(&du16, &self.typo.dock_format, &dl_rc.rect, &self.dev.text_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);

                            let hint_y = btn_y + 44.0;
                            let hu16: Vec<u16> = "紧急退出 Ctrl + Alt + Q：仅退出并还原桌面与任务栏，保留文件管理器接管状态。".encode_utf16().collect();
                            dc.DrawText(&hu16, &self.typo.title_format, &D2D_RECT_F { left: cx0 + 4.0, top: hint_y, right: cx1 - 4.0, bottom: hint_y + 24.0 }, &self.dev.muted_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                        }
                    }

                    dc.PopAxisAlignedClip();

                    // Crisp right-edge scrollbar thumb when content overflows viewport
                    if max_scroll > 0.5 {
                        let thumb_h = ((viewport_h / (viewport_h + max_scroll)) * viewport_h).clamp(30.0, viewport_h);
                        let frac = sy / max_scroll;
                        let ty = content_top + frac * (viewport_h - thumb_h);
                        let sb_rr = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: w - 13.0, top: ty, right: w - 9.0, bottom: ty + thumb_h },
                            radiusX: 2.0,
                            radiusY: 2.0,
                        };
                        dc.FillRoundedRectangle(&sb_rr, &self.dev.border_brush);
                    }
                    dc.PopAxisAlignedClip();
                }
                dc.EndDraw(None, None).map_err(|e| GpuError::HResult(e.code().0 as u32))?;
                let hr = surface.swap_chain.Present(0, DXGI_PRESENT(0));
                if hr.is_err() {
                    return Err(GpuError::HResult(hr.0 as u32));
                }
            }
            Ok(())
        }

        #[allow(clippy::too_many_arguments)]
        /// Renders the centered Obsidian First-Run Takeover Onboarding Dialog (Taskbar / Desktop / File Manager).
        pub fn render_onboarding_dialog(
            &self,
            surface: &WindowSurface,
            takeover_taskbar: bool,
            takeover_desktop: bool,
            takeover_file_manager: bool,
            hovered: OnboardingAction,
            pressed: bool,
            cursor_dip: Option<(f32, f32)>,
        ) -> Result<(), GpuError> {
            let scale = 96.0 / surface.dpi.max(96.0);
            let w = surface.width_px as f32 * scale;
            let h = surface.height_px as f32 * scale;
            let pad = 22.0f32;
            unsafe {
                let dc = &self.dev.d2d_context;
                dc.SetTarget(&surface.target_bitmap);
                dc.SetDpi(surface.dpi, surface.dpi);
                dc.BeginDraw();
                dc.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));

                let panel = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F { left: 0.5, top: 0.5, right: w - 0.5, bottom: h - 0.5 },
                    radiusX: 16.0,
                    radiusY: 16.0,
                };
                self.draw_obsidian_panel(&panel, 1.0, 0.97);
                self.draw_panel_cursor_glow(&panel, cursor_dip);

                let t1: Vec<u16> = "欢迎使用 LumaShell".encode_utf16().collect();
                dc.DrawText(&t1, &self.typo.radial_title_format, &D2D_RECT_F { left: pad, top: 18.0, right: w - pad, bottom: 44.0 }, &self.dev.text_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                let t2: Vec<u16> = "选择希望接管的系统组件，之后可随时在「设置 → 接管与更新」修改".encode_utf16().collect();
                dc.DrawText(&t2, &self.typo.title_format, &D2D_RECT_F { left: pad, top: 46.0, right: w - pad, bottom: 70.0 }, &self.dev.muted_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);

                let cards = [
                    ("接管任务栏", "隐藏系统原生任务栏，启用 Luma 顶栏、Dock 与控制中心", takeover_taskbar, OnboardingAction::ToggleTaskbar),
                    ("接管桌面", "启用 Luma 桌面图标网格、文件夹合并与自定义右键菜单", takeover_desktop, OnboardingAction::ToggleDesktop),
                    ("接管默认文件管理器", "将默认文件夹打开方式与 Win+E 替换为 Luma Files（可随时还原）", takeover_file_manager, OnboardingAction::ToggleFileManager),
                ];
                for (i, (title, sub, on, act)) in cards.iter().enumerate() {
                    let top = 84.0 + (i as f32) * 76.0;
                    let rc = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: pad, top, right: w - pad, bottom: top + 66.0 },
                        radiusX: 12.0,
                        radiusY: 12.0,
                    };
                    let hov = hovered == *act;
                    self.draw_fluent_button(&rc, hov, *on, pressed && hov);
                    self.draw_reveal_highlight(&rc, cursor_dip, 110.0, 0.14, 0.42);
                    let tu: Vec<u16> = title.encode_utf16().collect();
                    dc.DrawText(&tu, &self.typo.title_format, &D2D_RECT_F { left: pad + 14.0, top: top + 10.0, right: w - pad - 62.0, bottom: top + 32.0 }, &self.dev.text_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                    let su: Vec<u16> = sub.encode_utf16().collect();
                    dc.DrawText(&su, &self.typo.title_format, &D2D_RECT_F { left: pad + 14.0, top: top + 34.0, right: w - pad - 62.0, bottom: top + 56.0 }, &self.dev.muted_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                    self.draw_toggle_switch(w - pad - 12.0, top + 33.0, *on, hov, pressed && hov);
                }

                let hint: Vec<u16> = "按 Ctrl + Alt + Q 可紧急退出并还原桌面与任务栏（保留文件管理器接管）".encode_utf16().collect();
                dc.DrawText(&hint, &self.typo.title_format, &D2D_RECT_F { left: pad, top: h - 86.0, right: w - pad, bottom: h - 64.0 }, &self.dev.muted_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);

                let btn_top = h - 56.0;
                let btn_bot = h - 18.0;
                let can_rc = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F { left: pad, top: btn_top, right: pad + 110.0, bottom: btn_bot },
                    radiusX: 9.0,
                    radiusY: 9.0,
                };
                let chov = hovered == OnboardingAction::Cancel;
                self.draw_fluent_button(&can_rc, chov, false, pressed && chov);
                self.draw_reveal_highlight(&can_rc, cursor_dip, 80.0, 0.14, 0.42);
                let cu: Vec<u16> = "取消".encode_utf16().collect();
                dc.DrawText(&cu, &self.typo.dock_format, &can_rc.rect, &self.dev.muted_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);

                let ok_rc = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F { left: w - pad - 156.0, top: btn_top, right: w - pad, bottom: btn_bot },
                    radiusX: 9.0,
                    radiusY: 9.0,
                };
                let ohov = hovered == OnboardingAction::Confirm;
                self.draw_fluent_button(&ok_rc, ohov, true, pressed && ohov);
                self.draw_reveal_highlight(&ok_rc, cursor_dip, 96.0, 0.16, 0.48);
                let ou: Vec<u16> = "应用并启动".encode_utf16().collect();
                dc.DrawText(&ou, &self.typo.dock_format, &ok_rc.rect, &self.dev.text_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);

                dc.EndDraw(None, None).map_err(|e| self.dev.map_present_error(e.code().0))?;
                dc.SetTarget(None);
                let _ = surface.swap_chain.Present(0, DXGI_PRESENT(0));
            }
            Ok(())
        }

        pub fn render_quick_list_popup(
            &self,
            surface: &WindowSurface,
            header_title: &str,
            footer_label: &str,
            master_toggle: Option<bool>,
            loading: bool,
            empty_label: &str,
            items: &[QuickListItemVisual],
            hovered_action: QuickListAction,
            pressed: bool,
            cursor_dip: Option<(f32, f32)>,
            open_progress: f32,
        ) -> Result<(), GpuError> {
            self.render_quick_list_popup_ex(
                surface,
                header_title,
                footer_label,
                master_toggle,
                loading,
                empty_label,
                items,
                hovered_action,
                pressed,
                cursor_dip,
                open_progress,
                0.0,
                None,
                None,
                0.0,
                1.0,
                None,
                None,
            )
        }

        #[allow(clippy::too_many_arguments)]
        pub fn render_quick_list_popup_ex(
            &self,
            surface: &WindowSurface,
            header_title: &str,
            footer_label: &str,
            master_toggle: Option<bool>,
            loading: bool,
            empty_label: &str,
            items: &[QuickListItemVisual],
            hovered_action: QuickListAction,
            pressed: bool,
            cursor_dip: Option<(f32, f32)>,
            open_progress: f32,
            scroll_y_dip: f32,
            status_banner: Option<(&str, bool)>,
            wifi_form: Option<&QuickListWifiFormVisual>,
            scan_phase: f32,
            toggle_anim_t: f32,
            click_ripple: Option<((f32, f32), f32)>,
            top_toast: Option<(&str, bool, f32)>,
        ) -> Result<(), GpuError> {
            let scale = 96.0 / surface.dpi.max(96.0);
            let w = surface.width_px as f32 * scale;
            let full_h = surface.height_px as f32 * scale;
            let p = open_progress.clamp(0.0, 1.0);
            let vis_h = (full_h * p).max(2.0);

            unsafe {
                let dc = &self.dev.d2d_context;
                dc.SetTarget(&surface.target_bitmap);
                dc.SetDpi(surface.dpi, surface.dpi);
                dc.BeginDraw();
                dc.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));

                if p > 0.05 {
                    let from_bot = self.open_from_bottom.get();
                    let clip_top = if from_bot { (full_h - vis_h).max(0.0) } else { 0.0 };
                    let clip_bot = if from_bot { full_h } else { vis_h };
                    let clip_rc = D2D_RECT_F { left: 0.0, top: clip_top, right: w, bottom: clip_bot };
                    dc.PushAxisAlignedClip(&clip_rc, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);

                    let panel = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: 0.5,
                            top: if from_bot { (clip_top + 0.5).min((full_h - 1.5).max(0.5)) } else { 0.5 },
                            right: (w - 0.5).max(1.0),
                            bottom: (clip_bot - 0.5).max(1.5),
                        },
                        radiusX: 16.0,
                        radiusY: 16.0,
                    };
                    self.draw_obsidian_panel(&panel, 1.0, 0.95);
                    self.draw_panel_cursor_glow(&panel, cursor_dip);

                    let pad = QUICK_LIST_PAD_DIP;
                    let show_back = self.show_back_arrow.get();
                    let hdr_left = if show_back {
                        let brc = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: pad, top: 10.0, right: pad + 26.0, bottom: 36.0 },
                            radiusX: 7.0,
                            radiusY: 7.0,
                        };
                        let bhov = hovered_action == QuickListAction::BackToControlCenter;
                        if bhov {
                            self.draw_fluent_button(&brc, true, false, pressed);
                        }
                        let _ = self.draw_luma_icon("back", pad + 13.0, 23.0, 12.5, &self.dev.text_brush);
                        pad + 32.0
                    } else {
                        pad + 2.0
                    };
                    let hdr_right = if master_toggle.is_some() { w - pad - 114.0 } else { w - pad - 62.0 };
                    let hdr_u16: Vec<u16> = header_title.encode_utf16().collect();
                    dc.DrawText(
                        &hdr_u16,
                        &self.typo.title_format,
                        &D2D_RECT_F { left: hdr_left, top: 11.0, right: hdr_right, bottom: 35.0 },
                        &self.dev.text_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                    let ref_right = if let Some(_enabled) = master_toggle {
                        let thov = hovered_action == QuickListAction::ToggleMaster;
                        self.draw_toggle_switch_anim(w - pad, 23.0, toggle_anim_t, thov, pressed && thov);
                        w - pad - 50.0
                    } else {
                        w - pad
                    };

                    let ref_rc = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: ref_right - 52.0, top: 11.0, right: ref_right, bottom: 35.0 },
                        radiusX: 7.0,
                        radiusY: 7.0,
                    };
                    let rhov = hovered_action == QuickListAction::Refresh;
                    self.draw_fluent_button(&ref_rc, rhov, false, pressed);
                    self.draw_reveal_highlight(&ref_rc, cursor_dip, 72.0, 0.16, 0.52);
                    let ref_u16: Vec<u16> = if loading { "刷新中" } else { "刷新" }.encode_utf16().collect();
                    dc.DrawText(
                        &ref_u16,
                        &self.typo.dock_format,
                        &ref_rc.rect,
                        &self.dev.text_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );

                    if loading {
                        let bar_w = (w - pad * 2.0).max(60.0);
                        let seg_w = (bar_w * 0.34).clamp(48.0, 110.0);
                        let ph = scan_phase.rem_euclid(1.0);
                        let sx = pad - seg_w + (bar_w + seg_w) * ph;
                        dc.PushAxisAlignedClip(
                            &D2D_RECT_F { left: pad, top: 39.0, right: w - pad, bottom: 43.0 },
                            D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                        );
                        let sbar = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: sx, top: 39.8, right: sx + seg_w, bottom: 42.2 },
                            radiusX: 1.2,
                            radiusY: 1.2,
                        };
                        dc.FillRoundedRectangle(&sbar, &self.dev.accent_brush);
                        dc.PopAxisAlignedClip();
                    }
                    let mut cur_y = 46.0;
                    if let Some((msg, is_error)) = status_banner {
                        let ban_rc = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: pad, top: cur_y, right: w - pad, bottom: cur_y + 26.0 },
                            radiusX: 7.0,
                            radiusY: 7.0,
                        };
                        let bg_col = if is_error {
                            D2D1_COLOR_F { r: 0.72, g: 0.18, b: 0.22, a: 0.34 }
                        } else {
                            D2D1_COLOR_F { r: 0.16, g: 0.56, b: 0.88, a: 0.26 }
                        };
                        if let Ok(bg_br) = dc.CreateSolidColorBrush(&bg_col, None) {
                            dc.FillRoundedRectangle(&ban_rc, &bg_br);
                        }
                        let b_u16: Vec<u16> = msg.encode_utf16().collect();
                        dc.DrawText(
                            &b_u16,
                            &self.typo.dock_format,
                            &D2D_RECT_F { left: pad + 8.0, top: cur_y + 4.0, right: w - pad - 8.0, bottom: cur_y + 23.0 },
                            &self.dev.text_brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                        cur_y += 32.0;
                    }

                    if let Some(form) = wifi_form {
                        let fh = quick_list_wifi_form_h_dip(Some(form));
                        let box_rc = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: pad, top: cur_y, right: w - pad, bottom: cur_y + fh - 8.0 },
                            radiusX: 10.0,
                            radiusY: 10.0,
                        };
                        if let Ok(box_br) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.055 }, None) {
                            dc.FillRoundedRectangle(&box_rc, &box_br);
                        }
                        if let Ok(br_stroke) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.14 }, None) {
                            dc.DrawRoundedRectangle(&box_rc, &br_stroke, 1.0, None);
                        }

                        let fhdr: Vec<u16> = form.header.encode_utf16().collect();
                        dc.DrawText(
                            &fhdr,
                            &self.typo.title_format,
                            &D2D_RECT_F { left: pad + 10.0, top: cur_y + 5.0, right: w - pad - 10.0, bottom: cur_y + 24.0 },
                            &self.dev.text_brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );

                        let mut iy = cur_y + 28.0;
                        let input_bg = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.05, g: 0.06, b: 0.09, a: 0.65 }, None).ok();
                        let border_idle = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.22 }, None).ok();

                        if form.is_hidden {
                            let s_rc = D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F { left: pad + 10.0, top: iy, right: w - pad - 10.0, bottom: iy + 28.0 },
                                radiusX: 6.0,
                                radiusY: 6.0,
                            };
                            if let Some(br) = &input_bg {
                                dc.FillRoundedRectangle(&s_rc, br);
                            }
                            if form.focus_field == 0 {
                                dc.DrawRoundedRectangle(&s_rc, &self.dev.accent_brush, 1.4, None);
                            } else if let Some(br) = &border_idle {
                                dc.DrawRoundedRectangle(&s_rc, br, 1.0, None);
                            }
                            let (s_disp, s_muted) = if form.ssid.is_empty() {
                                ("输入网络名称 (SSID)".to_string(), true)
                            } else if form.focus_field == 0 {
                                (format!("{}|", form.ssid), false)
                            } else {
                                (form.ssid.clone(), false)
                            };
                            let s_u16: Vec<u16> = s_disp.encode_utf16().collect();
                            dc.DrawText(
                                &s_u16,
                                &self.typo.dock_format,
                                &D2D_RECT_F { left: pad + 18.0, top: iy + 5.0, right: w - pad - 18.0, bottom: iy + 24.0 },
                                if s_muted { &self.dev.muted_brush } else { &self.dev.text_brush },
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                            iy += 34.0;
                        }

                        // Password input field + eye toggle
                        let p_rc = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: pad + 10.0, top: iy, right: w - pad - 10.0, bottom: iy + 28.0 },
                            radiusX: 6.0,
                            radiusY: 6.0,
                        };
                        if let Some(br) = &input_bg {
                            dc.FillRoundedRectangle(&p_rc, br);
                        }
                        if form.focus_field == 1 {
                            dc.DrawRoundedRectangle(&p_rc, &self.dev.accent_brush, 1.4, None);
                        } else if let Some(br) = &border_idle {
                            dc.DrawRoundedRectangle(&p_rc, br, 1.0, None);
                        }
                        let (p_disp, p_muted) = if form.password.is_empty() {
                            (
                                if form.is_hidden {
                                    "输入安全密钥 (开放网络可留空)".to_string()
                                } else {
                                    "输入网络安全密钥".to_string()
                                },
                                true,
                            )
                        } else {
                            let body = if form.show_password {
                                form.password.clone()
                            } else {
                                "•".repeat(form.password.chars().count())
                            };
                            if form.focus_field == 1 {
                                (format!("{body}|"), false)
                            } else {
                                (body, false)
                            }
                        };
                        let p_u16: Vec<u16> = p_disp.encode_utf16().collect();
                        dc.DrawText(
                            &p_u16,
                            &self.typo.dock_format,
                            &D2D_RECT_F { left: pad + 18.0, top: iy + 5.0, right: w - pad - 54.0, bottom: iy + 24.0 },
                            if p_muted { &self.dev.muted_brush } else { &self.dev.text_brush },
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                        let eye_rc = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: w - pad - 50.0, top: iy + 3.0, right: w - pad - 13.0, bottom: iy + 25.0 },
                            radiusX: 5.0,
                            radiusY: 5.0,
                        };
                        let ehov = hovered_action == QuickListAction::WifiToggleShowPassword;
                        self.draw_fluent_button(&eye_rc, ehov, form.show_password, pressed && ehov);
                        let eye_u16: Vec<u16> = if form.show_password { "隐藏" } else { "显示" }.encode_utf16().collect();
                        dc.DrawText(
                            &eye_u16,
                            &self.typo.dock_format,
                            &eye_rc.rect,
                            &self.dev.text_brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                        iy += 34.0;

                        // Auto-connect checkbox row
                        let chk_rc = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: pad + 10.0, top: iy + 3.0, right: pad + 26.0, bottom: iy + 19.0 },
                            radiusX: 4.0,
                            radiusY: 4.0,
                        };
                        if form.auto_connect {
                            dc.FillRoundedRectangle(&chk_rc, &self.dev.accent_brush);
                            let tk: Vec<u16> = "✓".encode_utf16().collect();
                            dc.DrawText(
                                &tk,
                                &self.typo.dock_format,
                                &chk_rc.rect,
                                &self.dev.text_brush,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        } else if let Some(br) = &border_idle {
                            dc.DrawRoundedRectangle(&chk_rc, br, 1.2, None);
                        }
                        let auto_u16: Vec<u16> = "自动连接".encode_utf16().collect();
                        dc.DrawText(
                            &auto_u16,
                            &self.typo.dock_format,
                            &D2D_RECT_F { left: pad + 34.0, top: iy + 2.0, right: w - pad - 10.0, bottom: iy + 21.0 },
                            &self.dev.text_brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                        iy += 28.0;

                        // Connect / Cancel buttons
                        let mid = (pad + 10.0 + w - pad - 10.0) * 0.5;
                        let ok_rc = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: pad + 10.0, top: iy, right: mid - 4.0, bottom: iy + 28.0 },
                            radiusX: 7.0,
                            radiusY: 7.0,
                        };
                        let ok_hov = hovered_action == QuickListAction::WifiSubmitConnect;
                        self.draw_fluent_button(&ok_rc, ok_hov, true, pressed && ok_hov);
                        let ok_u16: Vec<u16> = if form.connecting { "连接中..." } else { "连接" }.encode_utf16().collect();
                        dc.DrawText(
                            &ok_u16,
                            &self.typo.dock_format,
                            &ok_rc.rect,
                            &self.dev.text_brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );

                        let can_rc = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: mid + 4.0, top: iy, right: w - pad - 10.0, bottom: iy + 28.0 },
                            radiusX: 7.0,
                            radiusY: 7.0,
                        };
                        let can_hov = hovered_action == QuickListAction::WifiCancelForm;
                        self.draw_fluent_button(&can_rc, can_hov, false, pressed && can_hov);
                        let can_u16: Vec<u16> = "取消".encode_utf16().collect();
                        dc.DrawText(
                            &can_u16,
                            &self.typo.dock_format,
                            &can_rc.rect,
                            &self.dev.text_brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );

                        cur_y += fh;
                    }

                    let foot_top = full_h - pad - 30.0;
                    let list_top = cur_y;
                    let list_bottom = (foot_top - 8.0).max(list_top + 1.0);
                    dc.PushAxisAlignedClip(
                        &D2D_RECT_F { left: 0.0, top: list_top, right: w, bottom: list_bottom },
                        D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    );
                    if items.is_empty() {
                        let msg = if loading { "正在扫描附近设备..." } else { empty_label };
                        let em_u16: Vec<u16> = msg.encode_utf16().collect();
                        dc.DrawText(
                            &em_u16,
                            &self.typo.title_format,
                            &D2D_RECT_F { left: pad + 6.0, top: list_top + 6.0, right: w - pad - 6.0, bottom: list_top + 38.0 },
                            &self.dev.muted_brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    } else {
                        let mut row_y = list_top - scroll_y_dip;
                        for (i, item) in items.iter().enumerate() {
                            let rh = quick_list_item_h_dip(item);
                            let rt = row_y;
                            row_y += rh;
                            if rt + rh < list_top || rt > list_bottom {
                                continue;
                            }
                            if item.is_section_header {
                                let sh_u16: Vec<u16> = item.title.encode_utf16().collect();
                                dc.DrawText(
                                    &sh_u16,
                                    &self.typo.title_format,
                                    &D2D_RECT_F { left: pad + 4.0, top: rt + 4.0, right: w - pad - 4.0, bottom: rt + rh - 2.0 },
                                    &self.dev.muted_brush,
                                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                    DWRITE_MEASURING_MODE_NATURAL,
                                );
                                continue;
                            }
                            let row = D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F { left: pad, top: rt, right: w - pad, bottom: rt + QUICK_LIST_ROW_H_DIP - 6.0 },
                                radiusX: 10.0,
                                radiusY: 10.0,
                            };
                            let hov = hovered_action == QuickListAction::SelectItem(i);
                            // Frameless Luma Obsidian design: unselected rows have zero border/box when idle;
                            // connected row has subtle elevated Obsidian surface without any blue left bar!
                            if item.active {
                                dc.FillRoundedRectangle(&row, &self.dev.pill_active_brush);
                                // Subtle emerald semantic dot on connected item
                                let edot = D2D1_ELLIPSE {
                                    point: { let mut pt = D2D1_ELLIPSE::default().point; pt.X = pad + 7.5; pt.Y = rt + 13.5; pt },
                                    radiusX: 2.8,
                                    radiusY: 2.8,
                                };
                                if let Ok(ebr) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.24, g: 0.84, b: 0.54, a: 0.95 }, None) {
                                    dc.FillEllipse(&edot, &ebr);
                                }
                                if hov {
                                    if self.motion_level.get() == 0 {
                                        if let Ok(wb) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.50 }, None) {
                                            dc.DrawRoundedRectangle(&row, &wb, 1.0, None);
                                        }
                                    } else {
                                        self.draw_reveal_highlight(&row, cursor_dip, 108.0, 0.14, 0.48);
                                    }
                                }
                            } else if item.selected {
                                if let Ok(sbg) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.065 }, None) {
                                    dc.FillRoundedRectangle(&row, &sbg);
                                }
                                if hov {
                                    self.draw_reveal_highlight(&row, cursor_dip, 108.0, 0.14, 0.48);
                                }
                            } else if hov {
                                if self.motion_level.get() == 0 {
                                    if let Ok(hb) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.15 }, None) {
                                        dc.FillRoundedRectangle(&row, &hb);
                                    }
                                    if let Ok(wb) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.52 }, None) {
                                        dc.DrawRoundedRectangle(&row, &wb, 1.0, None);
                                    }
                                } else {
                                    dc.FillRoundedRectangle(&row, &self.dev.pill_hover_brush);
                                    self.draw_reveal_highlight(&row, cursor_dip, 108.0, 0.14, 0.48);
                                }
                            }
                            self.draw_clipped_ripple_in_rect(&row, self.active_ripple.get());

                            let text_r = if item.secondary_label.is_some() { w - pad - 76.0 } else { w - pad - 12.0 };
                            let t_u16: Vec<u16> = item.title.encode_utf16().collect();
                            dc.DrawText(
                                &t_u16,
                                &self.typo.title_format,
                                &D2D_RECT_F { left: pad + 14.0, top: rt + 4.0, right: text_r, bottom: rt + 23.0 },
                                &self.dev.text_brush,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                            let s_u16: Vec<u16> = item.subtitle.encode_utf16().collect();
                            dc.DrawText(
                                &s_u16,
                                &self.typo.dock_format,
                                &D2D_RECT_F { left: pad + 14.0, top: rt + 23.0, right: text_r, bottom: rt + 41.0 },
                                &self.dev.muted_brush,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );

                            if let Some(sec_lbl) = &item.secondary_label {
                                if sec_lbl == "开" || sec_lbl == "关" {
                                    let on = sec_lbl == "开";
                                    let shov = hovered_action == QuickListAction::SecondaryItem(i) || hov;
                                    let cy = rt + (QUICK_LIST_ROW_H_DIP - 6.0) * 0.5;
                                    let st_u16: Vec<u16> = sec_lbl.encode_utf16().collect();
                                    dc.DrawText(
                                        &st_u16,
                                        &self.typo.dock_format,
                                        &D2D_RECT_F { left: w - pad - 76.0, top: rt + 8.0, right: w - pad - 52.0, bottom: rt + 34.0 },
                                        if on { &self.dev.text_brush } else { &self.dev.muted_brush },
                                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                        DWRITE_MEASURING_MODE_NATURAL,
                                    );
                                    self.draw_toggle_switch(w - pad - 8.0, cy, on, shov, pressed && shov);
                                } else {
                                    let sec_rc = D2D1_ROUNDED_RECT {
                                        rect: D2D_RECT_F { left: w - pad - 68.0, top: rt + 9.0, right: w - pad - 8.0, bottom: rt + 35.0 },
                                        radiusX: 7.0,
                                        radiusY: 7.0,
                                    };
                                    let shov = hovered_action == QuickListAction::SecondaryItem(i);
                                    self.draw_fluent_button(&sec_rc, shov, false, pressed);
                                    self.draw_reveal_highlight(&sec_rc, cursor_dip, 72.0, 0.16, 0.52);
                                    let s_u16: Vec<u16> = sec_lbl.encode_utf16().collect();
                                    dc.DrawText(
                                        &s_u16,
                                        &self.typo.dock_format,
                                        &sec_rc.rect,
                                        &self.dev.text_brush,
                                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                        DWRITE_MEASURING_MODE_NATURAL,
                                    );
                                }
                            }
                        }
                    }
                    let _ = click_ripple;
                    dc.PopAxisAlignedClip();
                    if let Some((tmsg, is_err, alpha)) = top_toast
                        && alpha > 0.02
                    {
                        let a = alpha.clamp(0.0, 1.0);
                        let toast_rc = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: pad + 12.0, top: 44.0, right: w - pad - 12.0, bottom: 70.0 },
                            radiusX: 13.0,
                            radiusY: 13.0,
                        };
                        let bg = if is_err {
                            D2D1_COLOR_F { r: 0.48, g: 0.14, b: 0.18, a: 0.92 * a }
                        } else {
                            D2D1_COLOR_F { r: 0.14, g: 0.18, b: 0.24, a: 0.94 * a }
                        };
                        if let Ok(tbg) = dc.CreateSolidColorBrush(&bg, None) {
                            dc.FillRoundedRectangle(&toast_rc, &tbg);
                        }
                        if let Ok(trim) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.24 * a }, None) {
                            dc.DrawRoundedRectangle(&toast_rc, &trim, 0.9, None);
                        }
                        if let Ok(tbr) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.96 * a }, None) {
                            let tu16: Vec<u16> = tmsg.encode_utf16().collect();
                            dc.DrawText(&tu16, &self.typo.dock_format, &toast_rc.rect, &tbr, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                        }
                    }

                    // Unified Luma overlay scrollbar (2.5 DIP idle -> 4.5 DIP hover, auto-hidden when content fits)
                    let total_list_h = quick_list_content_h_dip(items);
                    let sb_hov = cursor_dip.is_some_and(|(cx, cy)| cx >= w - 16.0 && cy >= list_top && cy <= list_bottom);
                    self.draw_luma_scrollbar(w - 2.5, list_top, list_bottom, total_list_h, scroll_y_dip, sb_hov);

                    let foot = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: pad, top: foot_top, right: w - pad, bottom: foot_top + 30.0 },
                        radiusX: 8.0,
                        radiusY: 8.0,
                    };
                    let fhov = hovered_action == QuickListAction::OpenSettings;
                    self.draw_fluent_button(&foot, fhov, false, pressed);
                    self.draw_reveal_highlight(&foot, cursor_dip, 108.0, 0.16, 0.55);
                    let f_u16: Vec<u16> = footer_label.encode_utf16().collect();
                    dc.DrawText(
                        &f_u16,
                        &self.typo.dock_format,
                        &foot.rect,
                        &self.dev.text_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );

                    dc.PopAxisAlignedClip();
                }

                dc.EndDraw(None, None).map_err(|e| self.dev.map_present_error(e.code().0))?;
                dc.SetTarget(None);
                let hr = surface.swap_chain.Present(0, DXGI_PRESENT(0));
                if hr.is_err() {
                    return Err(self.dev.map_present_error(hr.0));
                }
                let _ = self.dev.dcomp_device.Commit();
            }
            Ok(())
        }

        pub fn render_clock_popup(
            &self,
            surface: &WindowSurface,
            header_date: &str,
            clock_hhmm: &str,
            status_line: &str,
            first_weekday_mon0: u32,
            days_in_month: u32,
            today: u32,
            muted: bool,
            dnd_enabled: bool,
            notifications: &[NotificationVisual],
            hovered_action: ClockPopupAction,
            pressed: bool,
            cursor_dip: Option<(f32, f32)>,
            open_progress: f32,
            notif_mode: bool,
            notif_scroll_y: f32,
        ) -> Result<(), GpuError> {
            let scale = 96.0 / surface.dpi.max(96.0);
            let w = surface.width_px as f32 * scale;
            let full_h = surface.height_px as f32 * scale;
            let p = open_progress.clamp(0.0, 1.0);
            let vis_h = (full_h * p).max(2.0);

            unsafe {
                let dc = &self.dev.d2d_context;
                dc.SetTarget(&surface.target_bitmap);
                dc.SetDpi(surface.dpi, surface.dpi);
                dc.BeginDraw();
                dc.Clear(Some(&D2D1_COLOR_F {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 0.0,
                }));

                if p > 0.03 {
                    let ease = 1.0 - (1.0 - p).powi(3);
                    let slide_dx = if notif_mode { (1.0 - ease) * (w + 20.0) } else { 0.0 };
                    let clip_rc = D2D_RECT_F {
                        left: 0.0,
                        top: 0.0,
                        right: w,
                        bottom: if notif_mode { full_h } else { vis_h },
                    };
                    dc.PushAxisAlignedClip(&clip_rc, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);

                    let panel = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: slide_dx + 0.5,
                            top: 0.5,
                            right: (slide_dx + w - 0.5).max(slide_dx + 1.0),
                            bottom: (if notif_mode { full_h } else { vis_h } - 0.5).max(1.5),
                        },
                        radiusX: 13.0,
                        radiusY: 13.0,
                    };
                    self.draw_obsidian_panel(&panel, (p * 1.4).clamp(0.0, 1.0), 0.94);
                    self.draw_panel_cursor_glow(&panel, cursor_dip);

                    let pad = CLOCK_POPUP_PAD_DIP;
                    if notif_mode {
                    // ===== WIN11 NOTIFICATION CENTER (right-to-left slide + staggered cards) =====
                    let ny = full_h;
                    let ox = slide_dx;
                    let nh_u16: Vec<u16> = "通知".encode_utf16().collect();
                    dc.DrawText(
                        &nh_u16,
                        &self.typo.title_format,
                        &D2D_RECT_F { left: ox + pad + 2.0, top: 15.0, right: ox + pad + 56.0, bottom: 39.0 },
                        &self.dev.text_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                    if !notifications.is_empty() {
                        let badge_rc = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: ox + pad + 48.0, top: 17.0, right: ox + pad + 74.0, bottom: 35.0 },
                            radiusX: 9.0,
                            radiusY: 9.0,
                        };
                        dc.FillRoundedRectangle(&badge_rc, &self.dev.pill_active_brush);
                        dc.DrawRoundedRectangle(&badge_rc, &self.dev.accent_brush, 0.9, None);
                        let cnt_u16: Vec<u16> = notifications.len().to_string().encode_utf16().collect();
                        dc.DrawText(&cnt_u16, &self.typo.dock_format, &badge_rc.rect, &self.dev.accent_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                    }

                    // r151 #5: Always display "勿扰" label right next to toggle switch; place "全部清除" to its left
                    if !notifications.is_empty() {
                        let clr_rc = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: ox + w - pad - 154.0, top: 15.0, right: ox + w - pad - 84.0, bottom: 38.0 },
                            radiusX: 7.0,
                            radiusY: 7.0,
                        };
                        let chov = hovered_action == ClockPopupAction::ClearAllNotifications;
                        self.draw_fluent_button(&clr_rc, chov, false, pressed && chov);
                        self.draw_reveal_highlight(&clr_rc, cursor_dip, 80.0, 0.14, 0.52);
                        let cu16: Vec<u16> = "全部清除".encode_utf16().collect();
                        dc.DrawText(&cu16, &self.typo.dock_format, &clr_rc.rect, &self.dev.text_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                    }
                    let dnd_lbl: Vec<u16> = "勿扰".encode_utf16().collect();
                    dc.DrawText(
                        &dnd_lbl,
                        &self.typo.dock_format,
                        &D2D_RECT_F { left: ox + w - pad - 78.0, top: 16.0, right: ox + w - pad - 44.0, bottom: 38.0 },
                        if dnd_enabled { &self.dev.accent_brush } else { &self.dev.muted_brush },
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                    let dnd_hov = hovered_action == ClockPopupAction::ToggleDnd;
                    self.draw_toggle_switch(ox + w - pad, 26.5, dnd_enabled, dnd_hov, pressed && dnd_hov);

                    // Header divider
                    dc.FillRectangle(
                        &D2D_RECT_F { left: ox + pad, top: 47.0, right: ox + w - pad, bottom: 48.0 },
                        &self.dev.border_brush,
                    );

                    // r151 #4: Scrollable Win11 notification viewport (wheel-scrollable through ALL notifications)
                    let list_top = 58.0f32;
                    let footer_top = (ny - 42.0).max(list_top + 90.0);
                    if notifications.is_empty() {
                        let empty_rc = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: ox + pad, top: list_top + 6.0, right: ox + w - pad, bottom: footer_top - 10.0 },
                            radiusX: 12.0,
                            radiusY: 12.0,
                        };
                        dc.FillRoundedRectangle(&empty_rc, &self.dev.pill_bg_brush);
                        dc.DrawRoundedRectangle(&empty_rc, &self.dev.border_brush, 0.7, None);
                        self.draw_reveal_highlight(&empty_rc, cursor_dip, 130.0, 0.08, 0.35);
                        let mid_y = (empty_rc.rect.top + empty_rc.rect.bottom) * 0.5;
                        let icon_txt: Vec<u16> = if dnd_enabled { "🌙" } else { "🔔" }.encode_utf16().collect();
                        dc.DrawText(
                            &icon_txt,
                            &self.typo.jump_letter_format,
                            &D2D_RECT_F { left: ox + pad, top: mid_y - 44.0, right: ox + w - pad, bottom: mid_y - 10.0 },
                            &self.dev.muted_brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                        let em_title: Vec<u16> = if dnd_enabled { "勿扰模式已开启" } else { "没有新通知" }.encode_utf16().collect();
                        dc.DrawText(
                            &em_title,
                            &self.typo.dock_format,
                            &D2D_RECT_F { left: ox + pad + 12.0, top: mid_y - 4.0, right: ox + w - pad - 12.0, bottom: mid_y + 18.0 },
                            &self.dev.text_brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                        let em_sub: Vec<u16> = if dnd_enabled {
                            "已开启勿扰，新通知不会弹出提醒"
                        } else {
                            "暂时没有新的系统或应用通知"
                        }.encode_utf16().collect();
                        dc.DrawText(
                            &em_sub,
                            &self.typo.dock_format,
                            &D2D_RECT_F { left: ox + pad + 16.0, top: mid_y + 20.0, right: ox + w - pad - 16.0, bottom: mid_y + 44.0 },
                            &self.dev.muted_brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    } else {
                        let pitch = 84.0f32;
                        let card_h = 76.0f32;
                        let view_h = (footer_top - list_top - 4.0).max(60.0);
                        let total_h = (notifications.len() as f32) * pitch;
                        let max_scroll = (total_h - view_h).max(0.0);
                        let sy = notif_scroll_y.clamp(-48.0, max_scroll + 48.0);
                        let sb_sy = sy.clamp(0.0, max_scroll);
                        dc.PushAxisAlignedClip(
                            &D2D_RECT_F { left: ox, top: list_top, right: ox + w, bottom: footer_top - 4.0 },
                            D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                        );
                        for (i, n) in notifications.iter().enumerate() {
                            let ct = list_top + (i as f32) * pitch - sy;
                            if ct + card_h < list_top {
                                continue;
                            }
                            if ct > footer_top {
                                break;
                            }
                            let delay = ((i as f32) * 0.06).min(0.24);
                            let cp = ((p - delay) / (1.0 - delay).max(0.2)).clamp(0.0, 1.0);
                            let ce = 1.0 - (1.0 - cp).powi(3);
                            let card_dx = (1.0 - ce) * 42.0;
                            let cl = ox + pad + card_dx;
                            let cr = ox + w - pad - (if max_scroll > 1.0 { 6.0 } else { 0.0 }) + card_dx;
                            let card = D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F { left: cl, top: ct, right: cr, bottom: ct + card_h },
                                radiusX: 11.0,
                                radiusY: 11.0,
                            };
                            dc.FillRoundedRectangle(&card, &self.dev.pill_bg_brush);
                            dc.DrawRoundedRectangle(&card, &self.dev.border_brush, 0.85, None);
                            self.draw_reveal_highlight(&card, cursor_dip, 130.0, 0.14, 0.56);

                            let acc = D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F { left: cl + 6.0, top: ct + 12.0, right: cl + 9.0, bottom: ct + card_h - 12.0 },
                                radiusX: 1.5,
                                radiusY: 1.5,
                            };
                            dc.FillRoundedRectangle(&acc, &self.dev.accent_brush);

                            let tu16: Vec<u16> = n.title.encode_utf16().collect();
                            dc.DrawText(
                                &tu16,
                                &self.typo.title_format,
                                &D2D_RECT_F { left: cl + 16.0, top: ct + 8.0, right: cr - 34.0, bottom: ct + 30.0 },
                                &self.dev.text_brush,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                            if !n.body.is_empty() {
                                let bu16: Vec<u16> = n.body.encode_utf16().collect();
                                dc.DrawText(
                                    &bu16,
                                    &self.typo.meta_format,
                                    &D2D_RECT_F { left: cl + 16.0, top: ct + 31.0, right: cr - 14.0, bottom: ct + card_h - 8.0 },
                                    &self.dev.muted_brush,
                                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                    DWRITE_MEASURING_MODE_NATURAL,
                                );
                            }
                            let x_rc = D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F { left: cr - 28.0, top: ct + 6.0, right: cr - 6.0, bottom: ct + 28.0 },
                                radiusX: 6.0,
                                radiusY: 6.0,
                            };
                            let xhov = hovered_action == ClockPopupAction::DismissNotification(i);
                            if xhov {
                                dc.FillRoundedRectangle(&x_rc, &self.dev.pill_hover_brush);
                            }
                            let xu16: Vec<u16> = "×".encode_utf16().collect();
                            dc.DrawText(
                                &xu16,
                                &self.typo.dock_format,
                                &x_rc.rect,
                                if xhov { &self.dev.text_brush } else { &self.dev.muted_brush },
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                        if max_scroll > 1.0 {
                            let thumb_h = (view_h * (view_h / total_h)).clamp(24.0, view_h - 8.0);
                            let thumb_y = list_top + (sb_sy / max_scroll) * (view_h - thumb_h);
                            let sb = D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F { left: ox + w - 9.0, top: thumb_y, right: ox + w - 5.0, bottom: thumb_y + thumb_h },
                                radiusX: 2.0,
                                radiusY: 2.0,
                            };
                            dc.FillRoundedRectangle(&sb, &self.dev.muted_brush);
                        }
                        dc.PopAxisAlignedClip();
                    }

                    // Bottom Win11 date & status bar (r151 #13: clean user-facing copy)
                    dc.FillRectangle(
                        &D2D_RECT_F { left: ox + pad, top: footer_top, right: ox + w - pad, bottom: footer_top + 1.0 },
                        &self.dev.border_brush,
                    );
                    let foot_l: Vec<u16> = format!("{header_date}  {clock_hhmm}").encode_utf16().collect();
                    dc.DrawText(
                        &foot_l,
                        &self.typo.meta_format,
                        &D2D_RECT_F { left: ox + pad + 2.0, top: footer_top + 10.0, right: ox + w - pad - 88.0, bottom: ny - 8.0 },
                        &self.dev.muted_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                    let foot_r: Vec<u16> = if dnd_enabled { "勿扰模式" } else { "通知已开启" }.encode_utf16().collect();
                    dc.DrawText(
                        &foot_r,
                        &self.typo.dock_format,
                        &D2D_RECT_F { left: ox + w - pad - 84.0, top: footer_top + 9.0, right: ox + w - pad, bottom: ny - 8.0 },
                        if dnd_enabled { &self.dev.accent_brush } else { &self.dev.muted_brush },
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );

                    } else {
                    // ===== CLOCK & CALENDAR ONLY (standalone popover, zero notifications!) =====
                    let ny = 0.0f32;
                    // Header: date on left, HH:MM on right
                    let date_rc = D2D_RECT_F {
                        left: CLOCK_POPUP_PAD_DIP,
                        top: 12.0 + ny,
                        right: w - 74.0,
                        bottom: 34.0 + ny,
                    };
                    let date_u16: Vec<u16> = header_date.encode_utf16().collect();
                    dc.DrawText(
                        &date_u16,
                        &self.typo.title_format,
                        &date_rc,
                        &self.dev.text_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                    let time_rc = D2D_RECT_F {
                        left: w - 74.0,
                        top: 12.0 + ny,
                        right: w - CLOCK_POPUP_PAD_DIP,
                        bottom: 34.0 + ny,
                    };
                    let time_u16: Vec<u16> = clock_hhmm.encode_utf16().collect();
                    dc.DrawText(
                        &time_u16,
                        &self.typo.clock_format,
                        &time_rc,
                        &self.dev.accent_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );

                    // Weekday header row (Mon..Sun)
                    let inner_w = (w - CLOCK_POPUP_PAD_DIP * 2.0).max(70.0);
                    let cell_w = inner_w / 7.0;
                    let cell_h = 24.0;
                    let wd_top = 42.0 + ny;
                    for (col, wd) in ["一", "二", "三", "四", "五", "六", "日"].iter().enumerate() {
                        let rc = D2D_RECT_F {
                            left: CLOCK_POPUP_PAD_DIP + (col as f32) * cell_w,
                            top: wd_top,
                            right: CLOCK_POPUP_PAD_DIP + ((col + 1) as f32) * cell_w,
                            bottom: wd_top + 20.0,
                        };
                        let u16s: Vec<u16> = wd.encode_utf16().collect();
                        dc.DrawText(
                            &u16s,
                            &self.typo.dock_format,
                            &rc,
                            &self.dev.muted_brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }

                    // Calendar day grid (up to 6 rows)
                    let grid_top = wd_top + 22.0;
                    for day in 1..=days_in_month {
                        let slot = first_weekday_mon0 + (day - 1);
                        let row = slot / 7;
                        let col = slot % 7;
                        if row >= 6 {
                            break;
                        }
                        let cx = CLOCK_POPUP_PAD_DIP + (col as f32) * cell_w;
                        let cy = grid_top + (row as f32) * cell_h;
                        let rc = D2D_RECT_F {
                            left: cx + 2.0,
                            top: cy + 1.0,
                            right: cx + cell_w - 2.0,
                            bottom: cy + cell_h - 1.0,
                        };
                        if day == today {
                            let tr = D2D1_ROUNDED_RECT {
                                rect: rc,
                                radiusX: 6.0,
                                radiusY: 6.0,
                            };
                            dc.FillRoundedRectangle(&tr, &self.dev.pill_hover_brush);
                            dc.DrawRoundedRectangle(&tr, &self.dev.accent_brush, 1.1, None);
                        }
                        let d_str = day.to_string();
                        let d_u16: Vec<u16> = d_str.encode_utf16().collect();
                        dc.DrawText(
                            &d_u16,
                            &self.typo.dock_format,
                            &rc,
                            if day == today {
                                &self.dev.accent_brush
                            } else {
                                &self.dev.text_brush
                            },
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }

                    // Status telemetry line
                    let _status_rc = D2D_RECT_F {
                        left: CLOCK_POPUP_PAD_DIP,
                        top: full_h - 106.0,
                        right: w - CLOCK_POPUP_PAD_DIP,
                        bottom: full_h - 86.0,
                    };
                    let _ = (status_line, muted, hovered_action);
                    }
                    dc.PopAxisAlignedClip();
                }

                dc.EndDraw(None, None)
                    .map_err(|e| self.dev.map_present_error(e.code().0))?;
                dc.SetTarget(None);

                let hr = surface.swap_chain.Present(0, DXGI_PRESENT(0));
                if hr.is_err() {
                    return Err(self.dev.map_present_error(hr.0));
                }
                let _ = self.dev.dcomp_device.Commit();
            }
            Ok(())
        }


        /// Stage K r148: Renders the top-right live notification toast banner sliding in from right to left.
        pub fn render_toast_banner(
            &self,
            surface: &WindowSurface,
            title: &str,
            body: &str,
            open_progress: f32,
            close_hovered: bool,
            cursor_dip: Option<(f32, f32)>,
        ) -> Result<(), GpuError> {
            let scale = 96.0 / surface.dpi.max(96.0);
            let w = surface.width_px as f32 * scale;
            let h = surface.height_px as f32 * scale;
            let p = open_progress.clamp(0.0, 1.0);

            unsafe {
                let dc = &self.dev.d2d_context;
                dc.SetTarget(&surface.target_bitmap);
                dc.SetDpi(surface.dpi, surface.dpi);
                dc.BeginDraw();
                dc.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));

                if p > 0.02 {
                    let ease = 1.0 - (1.0 - p).powi(3);
                    let dx = (1.0 - ease) * (w + 18.0);
                    let alpha = (p * 1.45).clamp(0.0, 1.0);
                    dc.PushAxisAlignedClip(
                        &D2D_RECT_F { left: 0.0, top: 0.0, right: w, bottom: h },
                        D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    );
                    let card = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: dx + 1.0,
                            top: 1.0,
                            right: (dx + w - 1.0).max(dx + 2.0),
                            bottom: (h - 1.0).max(2.0),
                        },
                        radiusX: 12.0,
                        radiusY: 12.0,
                    };
                    self.draw_obsidian_panel(&card, alpha, 0.94);
                    self.draw_reveal_highlight(&card, cursor_dip, 140.0, 0.14, 0.58);

                    // Left Win11 accent indicator strip
                    let acc = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: dx + 8.0, top: 14.0, right: dx + 11.5, bottom: h - 14.0 },
                        radiusX: 1.75,
                        radiusY: 1.75,
                    };
                    dc.FillRoundedRectangle(&acc, &self.dev.accent_brush);

                    let badge_u16: Vec<u16> = "新通知".encode_utf16().collect();
                    dc.DrawText(
                        &badge_u16,
                        &self.typo.meta_format,
                        &D2D_RECT_F { left: dx + 20.0, top: 9.0, right: dx + 110.0, bottom: 26.0 },
                        &self.dev.accent_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );

                    let tu16: Vec<u16> = title.encode_utf16().collect();
                    dc.DrawText(
                        &tu16,
                        &self.typo.title_format,
                        &D2D_RECT_F { left: dx + 20.0, top: 26.0, right: dx + w - 38.0, bottom: 49.0 },
                        &self.dev.text_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );

                    if !body.is_empty() {
                        let bu16: Vec<u16> = body.encode_utf16().collect();
                        dc.DrawText(
                            &bu16,
                            &self.typo.meta_format,
                            &D2D_RECT_F { left: dx + 20.0, top: 50.0, right: dx + w - 16.0, bottom: h - 10.0 },
                            &self.dev.muted_brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }

                    let x_rc = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: dx + w - 32.0, top: 8.0, right: dx + w - 8.0, bottom: 32.0 },
                        radiusX: 6.0,
                        radiusY: 6.0,
                    };
                    if close_hovered {
                        dc.FillRoundedRectangle(&x_rc, &self.dev.pill_hover_brush);
                    }
                    let xu16: Vec<u16> = "×".encode_utf16().collect();
                    dc.DrawText(
                        &xu16,
                        &self.typo.dock_format,
                        &x_rc.rect,
                        if close_hovered { &self.dev.text_brush } else { &self.dev.muted_brush },
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );

                    dc.PopAxisAlignedClip();
                }

                dc.EndDraw(None, None).map_err(|e| GpuError::HResult(e.code().0 as u32))?;
                dc.SetTarget(None);
                let hr = surface.swap_chain.Present(0, DXGI_PRESENT(0));
                if hr.is_err() {
                    return Err(self.dev.map_present_error(hr.0));
                }
                self.dev
                    .dcomp_device
                    .Commit()
                    .map_err(|e| self.dev.map_present_error(e.code().0))?;
                Ok(())
            }
        }

        /// Renders the Stage F r3 Windows 11-style Dock hover live thumbnail preview strip
        /// unfolding upward from the bottom Dock edge (`open_progress` 0.0 -> 1.0).
        /// Stage F r9 (#11): Renders the top-layer cursor-centered pure app icon during drag.
        /// Stage K r37a: Renders the 100% transparent DirectComposition Desktop icon layer
        /// (`rgba(0,0,0,0)` clear so Wallpaper Engine / Lively / Windows Spotlight shine through untouched).
        pub fn render_desktop(
            &self,
            surface: &WindowSurface,
            icons: &[DesktopIconRenderItem],
            marquee_rect: Option<(f32, f32, f32, f32)>,
            drag_target_cell: Option<(f32, f32, f32, f32)>,
            folder_overlay: Option<&DesktopFolderOverlayVisual>,
            show_icons: bool,
            dirty_dip: Option<(f32, f32, f32, f32)>,
        ) -> Result<(), GpuError> {
            let scale = 96.0 / surface.dpi.max(96.0);
            let inv_scale = surface.dpi.max(96.0) / 96.0;
            let _w = surface.width_px as f32 * scale;
            let _h = surface.height_px as f32 * scale;

            // Compute partial dirty-rect for 3-buffer FLIP_SEQUENTIAL when only a small region changed!
            let can_partial = dirty_dip.is_some()
                && marquee_rect.is_none()
                && folder_overlay.is_none()
                && surface.full_frames_needed.get() == 0;
            let partial_px: Option<(i32, i32, i32, i32)> = if can_partial {
                if let Some((dl, dt, dr, db)) = dirty_dip {
                    let cur_l = ((dl * inv_scale).floor() as i32 - 4).clamp(0, surface.width_px as i32);
                    let cur_t = ((dt * inv_scale).floor() as i32 - 4).clamp(0, surface.height_px as i32);
                    let cur_r = ((dr * inv_scale).ceil() as i32 + 4).clamp(cur_l, surface.width_px as i32);
                    let cur_b = ((db * inv_scale).ceil() as i32 + 4).clamp(cur_t, surface.height_px as i32);
                    if cur_r > cur_l && cur_b > cur_t {
                        let mut ring = surface.dirty_ring.borrow_mut();
                        let mut u = (cur_l, cur_t, cur_r, cur_b);
                        for prev in ring.iter().take(2).flatten() {
                            u.0 = u.0.min(prev.0);
                            u.1 = u.1.min(prev.1);
                            u.2 = u.2.max(prev.2);
                            u.3 = u.3.max(prev.3);
                        }
                        ring[2] = ring[1];
                        ring[1] = ring[0];
                        ring[0] = Some((cur_l, cur_t, cur_r, cur_b));
                        let area = (u.2 - u.0) as i64 * (u.3 - u.1) as i64;
                        let total = (surface.width_px as i64) * (surface.height_px as i64);
                        if area * 2 < total {
                            Some(u)
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                } else {
                    None
                }
            } else {
                let rem = surface.full_frames_needed.get();
                if dirty_dip.is_none() || marquee_rect.is_some() || folder_overlay.is_some() {
                    // Ensure all 3 swapchain backbuffers receive a clean full frame before partial mode resumes
                    surface.full_frames_needed.set(rem.max(2).saturating_sub(1));
                } else {
                    surface.full_frames_needed.set(rem.saturating_sub(1));
                }
                *surface.dirty_ring.borrow_mut() = [None, None, None];
                None
            };
            let clip_dip: Option<D2D_RECT_F> = partial_px.map(|(l, t, r, b)| D2D_RECT_F {
                left: l as f32 * scale,
                top: t as f32 * scale,
                right: r as f32 * scale,
                bottom: b as f32 * scale,
            });

            unsafe {
                let dc = &self.dev.d2d_context;
                dc.SetTarget(&surface.target_bitmap);
                dc.SetDpi(surface.dpi, surface.dpi);
                dc.BeginDraw();
                if let Some(cr) = &clip_dip {
                    dc.PushAxisAlignedClip(cr, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                }
                // Pure transparent clear (scoped to dirty clip rect when partial!)
                dc.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));

                if show_icons {
                    // Subtle drop-target cell glow while dragging
                    if let Some((tx, ty, tw, th)) = drag_target_cell {
                        let rr = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: tx + 2.0, top: ty + 2.0, right: tx + tw - 2.0, bottom: ty + th - 2.0 },
                            radiusX: 12.0,
                            radiusY: 12.0,
                        };
                        if let Ok(fb) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.88, g: 0.92, b: 1.0, a: 0.14 }, None) {
                            dc.FillRoundedRectangle(&rr, &fb);
                        }
                        if let Ok(bb) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.88, g: 0.92, b: 1.0, a: 0.38 }, None) {
                            dc.DrawRoundedRectangle(&rr, &bb, 1.2, None);
                        }
                    }

                    let shadow_brush = dc
                        .CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.72 }, None)
                        .ok();
                    let label_brush = dc
                        .CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.97, g: 0.98, b: 1.0, a: 0.98 }, None)
                        .ok();
                    let sel_fill = dc
                        .CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.36, g: 0.62, b: 0.98, a: 0.28 }, None)
                        .ok();
                    let sel_border = dc
                        .CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.56, g: 0.78, b: 1.0, a: 0.72 }, None)
                        .ok();

                    // Draw non-dragging icons first, dragged icon last (on top)
                    for pass_drag in [false, true] {
                        for it in icons.iter().filter(|it| it.is_dragging == pass_drag) {
                            if let Some(cr) = &clip_dip {
                                let pad = 28.0f32;
                                if it.x_dip + it.w_dip + pad < cr.left
                                    || it.x_dip - pad > cr.right
                                    || it.y_dip + it.h_dip + pad < cr.top
                                    || it.y_dip - pad > cr.bottom
                                {
                                    continue;
                                }
                            }
                            // Desktop hover: no outer border/box, smoothly scale icon up slightly instead!
                            let hover_mul = if it.is_folder && (it.span_cols > 1 || it.span_rows > 1) {
                                1.0
                            } else {
                                1.0 + 0.11 * it.hover.clamp(0.0, 1.2)
                            };
                            let s = (it.scale * hover_mul).clamp(0.05, 1.40);
                            let cx = it.x_dip + it.w_dip * 0.5;
                            let cy = it.y_dip + it.h_dip * 0.5;
                            let bw = it.w_dip * s;
                            let bh = it.h_dip * s;
                            let bx = cx - bw * 0.5;
                            let by = cy - bh * 0.5;

                            let card_rr = D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F { left: bx + 2.0, top: by + 2.0, right: bx + bw - 2.0, bottom: by + bh - 2.0 },
                                radiusX: 11.0,
                                radiusY: 11.0,
                            };

                            if it.selected {
                                if let Some(b) = &sel_fill { dc.FillRoundedRectangle(&card_rr, b); }
                                if let Some(b) = &sel_border { dc.DrawRoundedRectangle(&card_rr, b, 1.15, None); }
                            } else if it.is_dragging {
                                if let Ok(hb) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.10, g: 0.12, b: 0.18, a: 0.24 }, None) {
                                    dc.FillRoundedRectangle(&card_rr, &hb);
                                }
                            }

                            if it.is_merge_target {
                                if let Ok(mb) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.44, g: 0.76, b: 1.0, a: 0.85 }, None) {
                                    dc.DrawRoundedRectangle(&card_rr, &mb, 2.2, None);
                                }
                            }

                            if it.is_folder {
                                let is_large = it.span_cols > 1 || it.span_rows > 1;
                                let title_band = 24.0f32;
                                let card_rad = if is_large { 22.0 } else { 15.0 * s };
                                let glass_rr = D2D1_ROUNDED_RECT {
                                    rect: if is_large {
                                        D2D_RECT_F {
                                            left: bx + 4.0,
                                            top: by + 4.0,
                                            right: bx + bw - 4.0,
                                            bottom: (by + bh - title_band).max(by + 40.0),
                                        }
                                    } else {
                                        let gsz = 56.0 * s;
                                        D2D_RECT_F { left: cx - gsz * 0.5, top: by + 4.0 * s, right: cx + gsz * 0.5, bottom: by + 4.0 * s + gsz }
                                    },
                                    radiusX: card_rad,
                                    radiusY: card_rad,
                                };
                                // ColorOS 15 frosted translucent dark glass card
                                if let Ok(gb) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.12, g: 0.14, b: 0.18, a: 0.66 }, None) {
                                    dc.FillRoundedRectangle(&glass_rr, &gb);
                                }
                                let border_col = if it.is_resizing {
                                    D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.42 }
                                } else {
                                    D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.22 + 0.16 * it.hover }
                                };
                                if let Ok(bb) = dc.CreateSolidColorBrush(&border_col, None) {
                                    dc.DrawRoundedRectangle(&glass_rr, &bb, 1.15, None);
                                }

                                let (ic, ir) = match (it.span_cols, it.span_rows) {
                                    (1, 1) => (2usize, 2usize),
                                    (sc, 1) => ((sc as usize + 1).max(3), 1),
                                    (1, sr) => (1, (sr as usize + 1).max(3)),
                                    (2, 2) => (3, 3),
                                    (sc, sr) => (
                                        ((sc as f32 * 1.35).round() as usize).max(sc as usize + 1),
                                        ((sr as f32 * 1.35).round() as usize).max(sr as usize + 1),
                                    ),
                                };
                                let cap = ic * ir;
                                let ipad = if is_large { 12.0 } else { 7.0 * s };
                                let gx = glass_rr.rect.left + ipad;
                                let gy = glass_rr.rect.top + ipad;
                                let gw = (glass_rr.rect.right - glass_rr.rect.left - ipad * 2.0).max(16.0);
                                let gh = (glass_rr.rect.bottom - glass_rr.rect.top - ipad * 2.0).max(16.0);
                                let cw = gw / ic as f32;
                                let ch = gh / ir as f32;
                                let has_more = is_large && it.children.len() > cap;
                                let visible_cap = if has_more { (cap - 1).max(1) } else { cap };
                                let pages = ((it.children.len() + visible_cap - 1) / visible_cap).max(1);
                                let page = it.folder_page.min(pages - 1);
                                let page_start = page * visible_cap;
                                let slide_dx = if is_large { it.page_slide_x } else { 0.0 };
                                dc.PushAxisAlignedClip(&glass_rr.rect, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                                for (slot_i, child) in it.children.iter().skip(page_start).take(visible_cap).enumerate() {
                                    let global_ci = page_start + slot_i;
                                    let r = slot_i / ic;
                                    let c = slot_i % ic;
                                    let ch_t = if is_large { it.child_hover_values.get(global_ci).copied().unwrap_or(0.0).clamp(0.0, 1.2) } else { 0.0 };
                                    let child_hover_mul = 1.0 + 0.14 * ch_t;
                                    let child_lift = 2.5 * ch_t;
                                    let sz = (cw.min(ch) * (if is_large { 0.74 } else { 0.80 })).clamp(14.0, 44.0) * child_hover_mul;
                                    let il = gx + (c as f32 + 0.5) * cw - sz * 0.5 + slide_dx;
                                    let itop = gy + (r as f32 + 0.5) * ch - sz * 0.5 - child_lift;
                                    let irc = D2D_RECT_F { left: il, top: itop, right: il + sz, bottom: itop + sz };
                                    if let Some(k) = child.icon_key
                                        && let Some(bmp) = self.icon_cache.borrow().get(&k)
                                    {
                                        dc.DrawBitmap(bmp, Some(&irc), 1.0, D2D1_INTERPOLATION_MODE_LINEAR, None, None);
                                    } else if let Ok(fb) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.30, g: 0.36, b: 0.48, a: 0.85 }, None) {
                                        dc.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: irc, radiusX: 6.0, radiusY: 6.0 }, &fb);
                                    }
                                }
                                // Bottom-right "More" 2x2 mini-icon cluster for overflowing large folders
                                if has_more {
                                    let more_slot = cap - 1;
                                    let r = more_slot / ic;
                                    let c = more_slot % ic;
                                    let sz = (cw.min(ch) * 0.74).clamp(18.0, 44.0);
                                    let ml = gx + (c as f32 + 0.5) * cw - sz * 0.5;
                                    let mt = gy + (r as f32 + 0.5) * ch - sz * 0.5;
                                    let mrr = D2D1_ROUNDED_RECT {
                                        rect: D2D_RECT_F { left: ml, top: mt, right: ml + sz, bottom: mt + sz },
                                        radiusX: 8.0,
                                        radiusY: 8.0,
                                    };
                                    if let Ok(mb) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.12 }, None) {
                                        dc.FillRoundedRectangle(&mrr, &mb);
                                    }
                                    if let Ok(mbd) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.24 }, None) {
                                        dc.DrawRoundedRectangle(&mrr, &mbd, 1.0, None);
                                    }
                                    let mpad = 4.0f32;
                                    let mgap = 2.5f32;
                                    let msz = ((sz - mpad * 2.0 - mgap) * 0.5).max(5.0);
                                    let overflow_start = (page_start + visible_cap).min(it.children.len().saturating_sub(1));
                                    for (mi, mchild) in it.children.iter().skip(overflow_start).take(4).enumerate() {
                                        let mc = mi % 2;
                                        let mr = mi / 2;
                                        let mil = ml + mpad + (mc as f32) * (msz + mgap);
                                        let mit = mt + mpad + (mr as f32) * (msz + mgap);
                                        let mirc = D2D_RECT_F { left: mil, top: mit, right: mil + msz, bottom: mit + msz };
                                        if let Some(k) = mchild.icon_key
                                            && let Some(bmp) = self.icon_cache.borrow().get(&k)
                                        {
                                            dc.DrawBitmap(bmp, Some(&mirc), 0.95, D2D1_INTERPOLATION_MODE_LINEAR, None, None);
                                        } else if let Ok(fb) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.52, g: 0.60, b: 0.76, a: 0.85 }, None) {
                                            dc.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: mirc, radiusX: 3.0, radiusY: 3.0 }, &fb);
                                        }
                                    }
                                }
                                dc.PopAxisAlignedClip();
                                // Multi-page indicator dots (• ○ ○) at bottom of Large Folder card!
                                if is_large && pages > 1 {
                                    let dot_gap = 8.0f32;
                                    let total_w = (pages.saturating_sub(1) as f32) * dot_gap;
                                    let dot_y = glass_rr.rect.bottom - 7.0;
                                    let start_x = cx - total_w * 0.5;
                                    for p_i in 0..pages.min(8) {
                                        let mut pt = D2D1_ELLIPSE::default().point;
                                        pt.X = start_x + (p_i as f32) * dot_gap;
                                        pt.Y = dot_y;
                                        let active_dot = p_i == page;
                                        let col = if active_dot {
                                            D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.92 }
                                        } else {
                                            D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.32 }
                                        };
                                        if let Ok(db) = dc.CreateSolidColorBrush(&col, None) {
                                            let r_dot = if active_dot { 2.4 } else { 1.8 };
                                            dc.FillEllipse(&D2D1_ELLIPSE { point: pt, radiusX: r_dot, radiusY: r_dot }, &db);
                                        }
                                    }
                                }

                                // Centered folder title cleanly BELOW the glass card (or glowing inline rename box!)
                                let lbl_rc = D2D_RECT_F {
                                    left: bx + 4.0,
                                    top: glass_rr.rect.bottom + 3.0,
                                    right: bx + bw - 4.0,
                                    bottom: by + bh,
                                };
                                if it.is_renaming {
                                    let edit_rr = D2D1_ROUNDED_RECT {
                                        rect: D2D_RECT_F { left: lbl_rc.left + 4.0, top: lbl_rc.top - 1.0, right: lbl_rc.right - 4.0, bottom: lbl_rc.bottom - 1.0 },
                                        radiusX: 6.0,
                                        radiusY: 6.0,
                                    };
                                    if let Ok(eb) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.08, g: 0.12, b: 0.20, a: 0.92 }, None) {
                                        dc.FillRoundedRectangle(&edit_rr, &eb);
                                    }
                                    if let Ok(ab) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.45, g: 0.78, b: 1.0, a: 0.96 }, None) {
                                        dc.DrawRoundedRectangle(&edit_rr, &ab, 1.3, None);
                                    }
                                    let edit_str = format!("{}|", it.rename_text);
                                    let edit_u16: Vec<u16> = edit_str.encode_utf16().collect();
                                    if let Some(lb) = &label_brush {
                                        dc.DrawText(&edit_u16, &self.typo.dock_format, &edit_rr.rect, lb, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                                    }
                                } else {
                                    let lbl_u16: Vec<u16> = it.label.encode_utf16().collect();
                                    if let Some(sb) = &shadow_brush {
                                        dc.DrawText(&lbl_u16, &self.typo.dock_format, &D2D_RECT_F { left: lbl_rc.left + 1.0, top: lbl_rc.top + 1.0, right: lbl_rc.right + 1.0, bottom: lbl_rc.bottom + 1.0 }, sb, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                                    }
                                    if let Some(lb) = &label_brush {
                                        dc.DrawText(&lbl_u16, &self.typo.dock_format, &lbl_rc, lb, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                                    }
                                }

                                // ColorOS 15 curved white quarter-circle arc handle hugging bottom-right corner!
                                if it.is_resizing {
                                    let rh = it.resize_handle_hover.clamp(0.0, 1.2);
                                    let arc_r = (card_rad + 3.0 + 2.6 * rh).clamp(16.0, 30.0);
                                    let acx = glass_rr.rect.right - card_rad;
                                    let acy = glass_rr.rect.bottom - card_rad;
                                    if let Ok(wb) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.98 }, None) {
                                        let segs = 12usize;
                                        let a0 = 0.08f32;
                                        let a1 = std::f32::consts::FRAC_PI_2 - 0.08;
                                        for k in 0..segs {
                                            let t0 = a0 + (a1 - a0) * (k as f32 / segs as f32);
                                            let t1 = a0 + (a1 - a0) * ((k + 1) as f32 / segs as f32);
                                            let mut p0 = D2D1_ELLIPSE::default().point;
                                            p0.X = acx + arc_r * t0.cos();
                                            p0.Y = acy + arc_r * t0.sin();
                                            let mut p1 = D2D1_ELLIPSE::default().point;
                                            p1.X = acx + arc_r * t1.cos();
                                            p1.Y = acy + arc_r * t1.sin();
                                            dc.DrawLine(p0, p1, &wb, 3.6, None);
                                        }
                                        // Rounded end-caps
                                        for ang in [a0, a1] {
                                            let mut cap_pt = D2D1_ELLIPSE::default().point;
                                            cap_pt.X = acx + arc_r * ang.cos();
                                            cap_pt.Y = acy + arc_r * ang.sin();
                                            dc.FillEllipse(&D2D1_ELLIPSE { point: cap_pt, radiusX: 1.8, radiusY: 1.8 }, &wb);
                                        }
                                    }
                                }
                                continue;
                            }

                            // 42x42 DIP icon centered in upper portion
                            let ico_sz = 42.0 * s;
                            let ico_l = cx - ico_sz * 0.5;
                            let ico_t = by + 8.0 * s;
                            let ico_rc = D2D_RECT_F {
                                left: ico_l,
                                top: ico_t,
                                right: ico_l + ico_sz,
                                bottom: ico_t + ico_sz,
                            };
                            let mut drew_icon = false;
                            if let Some(key) = it.icon_key
                                && let Some(bmp) = self.icon_cache.borrow().get(&key)
                            {
                                dc.DrawBitmap(
                                    bmp,
                                    Some(&ico_rc),
                                    if it.is_dragging { 0.92 } else { 1.0 },
                                    D2D1_INTERPOLATION_MODE_LINEAR,
                                    None,
                                    None,
                                );
                                drew_icon = true;
                            }
                            if !drew_icon {
                                let badge_rr = D2D1_ROUNDED_RECT {
                                    rect: ico_rc,
                                    radiusX: 11.0 * s,
                                    radiusY: 11.0 * s,
                                };
                                let col = if it.is_special {
                                    D2D1_COLOR_F { r: 0.16, g: 0.22, b: 0.32, a: 0.78 }
                                } else if it.is_dir {
                                    D2D1_COLOR_F { r: 0.28, g: 0.24, b: 0.16, a: 0.78 }
                                } else {
                                    D2D1_COLOR_F { r: 0.16, g: 0.18, b: 0.24, a: 0.74 }
                                };
                                if let Ok(fb) = dc.CreateSolidColorBrush(&col, None) {
                                    dc.FillRoundedRectangle(&badge_rr, &fb);
                                }
                                if let Ok(sb) = dc.CreateSolidColorBrush(
                                    &D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.16 },
                                    None,
                                ) {
                                    dc.DrawRoundedRectangle(&badge_rr, &sb, 1.0 * s, None);
                                }
                                let glyph = if it.label.contains("此电脑") {
                                    "PC"
                                } else if it.label.contains("回收站") {
                                    "♻"
                                } else if it.is_dir {
                                    "📁"
                                } else {
                                    "📄"
                                };
                                let g_u16: Vec<u16> = glyph.encode_utf16().collect();
                                if let Some(lb) = &label_brush {
                                    dc.DrawText(
                                        &g_u16,
                                        &self.typo.jump_letter_format,
                                        &ico_rc,
                                        lb,
                                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                        DWRITE_MEASURING_MODE_NATURAL,
                                    );
                                }
                            }

                            // Crisp centered label with dark drop shadow for legibility on ANY live wallpaper
                            let lbl_rc = D2D_RECT_F {
                                left: bx + 3.0,
                                top: ico_t + ico_sz + 4.0 * s,
                                right: bx + bw - 3.0,
                                bottom: by + bh - 3.0,
                            };
                            let lbl_shadow_rc = D2D_RECT_F {
                                left: lbl_rc.left + 1.0,
                                top: lbl_rc.top + 1.2,
                                right: lbl_rc.right + 1.0,
                                bottom: lbl_rc.bottom + 1.2,
                            };
                            let lbl_u16: Vec<u16> = it.label.encode_utf16().collect();
                            if let Some(sb) = &shadow_brush {
                                dc.DrawText(&lbl_u16, &self.typo.desktop_label_format, &lbl_shadow_rc, sb, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                            }
                            if let Some(lb) = &label_brush {
                                dc.DrawText(&lbl_u16, &self.typo.desktop_label_format, &lbl_rc, lb, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                            }
                        }
                    }

                    // Win11 translucent marquee selection box
                    if let Some((l, t, r, b)) = marquee_rect {
                        let m_rc = D2D_RECT_F { left: l, top: t, right: r, bottom: b };
                        if let Ok(mf) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.34, g: 0.64, b: 0.98, a: 0.20 }, None) {
                            dc.FillRectangle(&m_rc, &mf);
                        }
                        if let Ok(mb) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.56, g: 0.78, b: 1.0, a: 0.78 }, None) {
                            dc.DrawRectangle(&m_rc, &mb, 1.1, None);
                        }
                    }

                    // Expanded Smartphone-Style Desktop Folder Overlay (single morphing surface — grid card hidden while active)
                    if let Some(ov) = folder_overlay {
                        let t = ov.open_t.clamp(0.0, 1.08);
                        let alpha = ov.open_t.clamp(0.0, 1.0);
                        let (ox, oy, ow, oh) = ov.origin_rect;
                        let cur_x = ox + (ov.x_dip - ox) * t;
                        let cur_y = oy + (ov.y_dip - oy) * t;
                        let cur_w = (ow + (ov.w_dip - ow) * t).max(32.0);
                        let cur_h = (oh + (ov.h_dip - oh) * t).max(32.0);
                        let ov_rr = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: cur_x, top: cur_y, right: cur_x + cur_w, bottom: cur_y + cur_h },
                            radiusX: 16.0 + 6.0 * alpha,
                            radiusY: 16.0 + 6.0 * alpha,
                        };
                        if let Ok(scrim) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.02, g: 0.03, b: 0.06, a: 0.34 * alpha }, None) {
                            dc.FillRectangle(&D2D_RECT_F { left: 0.0, top: 0.0, right: _w, bottom: _h }, &scrim);
                        }
                        // Morph seamlessly from grid glass card (0.12/0.14/0.18 a=0.66) to expanded overlay (0.07/0.09/0.14 a=0.92)
                        let bg_col = D2D1_COLOR_F {
                            r: 0.12 + (0.07 - 0.12) * alpha,
                            g: 0.14 + (0.09 - 0.14) * alpha,
                            b: 0.18 + (0.14 - 0.18) * alpha,
                            a: 0.66 + (0.92 - 0.66) * alpha,
                        };
                        if let Ok(bg) = dc.CreateSolidColorBrush(&bg_col, None) {
                            dc.FillRoundedRectangle(&ov_rr, &bg);
                        }
                        if let Ok(bd) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.22 + 0.04 * alpha }, None) {
                            dc.DrawRoundedRectangle(&ov_rr, &bd, 1.2, None);
                        }
                        dc.PushAxisAlignedClip(&ov_rr.rect, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                        let content_alpha = ((alpha - 0.10) / 0.90).clamp(0.0, 1.0);
                        let sx = (cur_w / ov.w_dip.max(1.0)).clamp(0.25, 1.15);
                        let sy = (cur_h / ov.h_dip.max(1.0)).clamp(0.25, 1.15);
                        let s_icon = sx.min(sy);
                        let ov_label_brush = dc
                            .CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.96, g: 0.97, b: 1.0, a: content_alpha }, None)
                            .ok();
                        if content_alpha > 0.02 {
                            let title_rc = D2D_RECT_F {
                                left: cur_x + 18.0 * sx,
                                top: cur_y + 12.0 * sy,
                                right: cur_x + cur_w - 18.0 * sx,
                                bottom: cur_y + 38.0 * sy,
                            };
                            let t_u16: Vec<u16> = ov.title.encode_utf16().collect();
                            if let Some(lb) = &ov_label_brush {
                                dc.DrawText(&t_u16, &self.typo.title_format, &title_rc, lb, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                            }
                        }
                        let pad = 16.0 * sx;
                        let grid_top = cur_y + 46.0 * sy;
                        let inner_w = (cur_w - pad * 2.0).max(24.0);
                        let cols = 4usize;
                        let cw = inner_w / cols as f32;
                        let ch = 82.0 * sy;
                        for (idx, child) in ov.items.iter().enumerate() {
                            let c = idx % cols;
                            let r = idx / cols;
                            let cx = cur_x + pad + (c as f32 + 0.5) * cw;
                            let iy = grid_top + (r as f32) * ch;
                            let is_ov_hov = ov.hovered_slot == Some(idx) && alpha > 0.85;
                            let half_sz = (if is_ov_hov { 23.0 } else { 20.0 }) * s_icon;
                            let lift = if is_ov_hov { 3.0 } else { 0.0 };
                            let irc = D2D_RECT_F { left: cx - half_sz, top: iy + 6.0 * sy - lift, right: cx + half_sz, bottom: iy + 6.0 * sy - lift + half_sz * 2.0 };
                            if let Some(k) = child.icon_key
                                && let Some(bmp) = self.icon_cache.borrow().get(&k)
                            {
                                dc.DrawBitmap(bmp, Some(&irc), 0.35 + 0.65 * alpha, D2D1_INTERPOLATION_MODE_LINEAR, None, None);
                            } else if let Ok(fb) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.28, g: 0.34, b: 0.46, a: 0.9 * alpha }, None) {
                                dc.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: irc, radiusX: 8.0 * s_icon, radiusY: 8.0 * s_icon }, &fb);
                            }
                            if content_alpha > 0.05 {
                                let lrc = D2D_RECT_F { left: cx - cw * 0.46, top: iy + 50.0 * sy, right: cx + cw * 0.46, bottom: iy + ch - 4.0 * sy };
                                let lu16: Vec<u16> = child.label.encode_utf16().collect();
                                if let Some(lb) = &ov_label_brush {
                                    dc.DrawText(&lu16, &self.typo.dock_format, &lrc, lb, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                                }
                            }
                        }
                        dc.PopAxisAlignedClip();
                    }
                }

                if clip_dip.is_some() {
                    dc.PopAxisAlignedClip();
                }
                dc.EndDraw(None, None)
                    .map_err(|e| self.dev.map_present_error(e.code().0))?;
                dc.SetTarget(None);

                let hr = if let Some((l, t, r, b)) = partial_px {
                    let mut dirty_rect = windows::Win32::Foundation::RECT {
                        left: l,
                        top: t,
                        right: r,
                        bottom: b,
                    };
                    let params = DXGI_PRESENT_PARAMETERS {
                        DirtyRectsCount: 1,
                        pDirtyRects: &mut dirty_rect,
                        pScrollRect: std::ptr::null_mut(),
                        pScrollOffset: std::ptr::null_mut(),
                    };
                    surface.swap_chain.Present1(0, DXGI_PRESENT(0), &params)
                } else {
                    surface.swap_chain.Present(0, DXGI_PRESENT(0))
                };
                if hr.is_err() {
                    return Err(self.dev.map_present_error(hr.0));
                }
                let _ = self.dev.dcomp_device.Commit();
            }
            Ok(())
        }

        /// Stage K r38: Renders the Obsidian Glass File Manager window (180Hz Direct2D/DComp)
        /// backed by real `key-shell-file-engine v0.2.0` directory browsing, live watch & MFT search.
        pub fn render_file_manager(
            &self,
            surface: &WindowSurface,
            st: &FileManagerVisualState,
            hovered: FileManagerAction,
            cursor_dip: Option<(f32, f32)>,
            open_progress: f32,
        ) -> Result<(), GpuError> {
            let scale = 96.0 / surface.dpi.max(96.0);
            let w = surface.width_px as f32 * scale;
            let h = surface.height_px as f32 * scale;
            let p = open_progress.clamp(0.0, 1.0);

            unsafe {
                let dc = &self.dev.d2d_context;
                dc.SetTarget(&surface.target_bitmap);
                dc.SetDpi(surface.dpi, surface.dpi);
                dc.BeginDraw();
                dc.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
                let vis_h = (h * p).max(2.0);
                dc.PushAxisAlignedClip(&D2D_RECT_F { left: 0.0, top: 0.0, right: w, bottom: vis_h }, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);

                let outer = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F { left: 0.5, top: 0.5, right: w - 0.5, bottom: h - 0.5 },
                    radiusX: 14.0,
                    radiusY: 14.0,
                };
                dc.FillRoundedRectangle(&outer, &self.dev.panel_bg_brush);
                dc.DrawRoundedRectangle(&outer, &self.dev.border_brush, 1.1, None);
                self.draw_reveal_highlight(&outer, cursor_dip, 180.0, 0.04, 0.22);

                // Header bar
                let title_u16: Vec<u16> = "LumaShell 文件管理器".encode_utf16().collect();
                dc.DrawText(
                    &title_u16,
                    &self.typo.title_format,
                    &D2D_RECT_F { left: 18.0, top: 12.0, right: 280.0, bottom: 38.0 },
                    &self.dev.text_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
                let close_rc = D2D_RECT_F { left: w - 40.0, top: 10.0, right: w - 12.0, bottom: 36.0 };
                if matches!(hovered, FileManagerAction::Close) {
                    if let Ok(rb) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.85, g: 0.24, b: 0.28, a: 0.85 }, None) {
                        dc.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: close_rc, radiusX: 7.0, radiusY: 7.0 }, &rb);
                    }
                }
                let x_u16: Vec<u16> = "✕".encode_utf16().collect();
                dc.DrawText(&x_u16, &self.typo.title_format, &close_rc, &self.dev.text_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);

                // Toolbar
                let tb_top = FM_HEADER_H_DIP;
                let tb_bot = tb_top + FM_TOOLBAR_H_DIP;
                dc.FillRectangle(&D2D_RECT_F { left: 10.0, top: tb_top, right: w - 10.0, bottom: tb_top + 1.0 }, &self.dev.border_brush);

                for (act, lbl, l, r) in [
                    (FileManagerAction::GoUp, "↑", 12.0f32, 46.0f32),
                    (FileManagerAction::Refresh, "↻", 52.0f32, 86.0f32),
                ] {
                    let brc = D2D_RECT_F { left: l, top: tb_top + 6.0, right: r, bottom: tb_bot - 6.0 };
                    let brr = D2D1_ROUNDED_RECT { rect: brc, radiusX: 7.0, radiusY: 7.0 };
                    dc.FillRoundedRectangle(&brr, if hovered == act { &self.dev.pill_hover_brush } else { &self.dev.pill_bg_brush });
                    let u16s: Vec<u16> = lbl.encode_utf16().collect();
                    dc.DrawText(&u16s, &self.typo.title_format, &brc, &self.dev.text_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                }

                let sort_l = w - 96.0;
                let sort_rc = D2D_RECT_F { left: sort_l, top: tb_top + 6.0, right: w - 12.0, bottom: tb_bot - 6.0 };
                dc.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT { rect: sort_rc, radiusX: 7.0, radiusY: 7.0 },
                    if hovered == FileManagerAction::CycleSort { &self.dev.pill_hover_brush } else { &self.dev.pill_bg_brush },
                );
                let sort_u16: Vec<u16> = st.sort_label.encode_utf16().collect();
                dc.DrawText(&sort_u16, &self.typo.dock_format, &sort_rc, &self.dev.text_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);

                let search_r = sort_l - 8.0;
                let search_l = (search_r - 220.0).max(FM_SIDEBAR_W_DIP + 120.0);
                let search_rc = D2D_RECT_F { left: search_l, top: tb_top + 6.0, right: search_r, bottom: tb_bot - 6.0 };
                let srr = D2D1_ROUNDED_RECT { rect: search_rc, radiusX: 8.0, radiusY: 8.0 };
                dc.FillRoundedRectangle(&srr, &self.dev.pill_bg_brush);
                dc.DrawRoundedRectangle(&srr, if st.search_focused { &self.dev.accent_brush } else { &self.dev.border_brush }, if st.search_focused { 1.3 } else { 0.9 }, None);
                let s_disp = if st.search_query.is_empty() {
                    if st.search_focused { "| 输入 NTFS MFT 搜索…".to_string() } else { "NTFS MFT 极速搜索…".to_string() }
                } else if st.search_focused {
                    format!("{}|", st.search_query)
                } else {
                    st.search_query.clone()
                };
                let s_u16: Vec<u16> = s_disp.encode_utf16().collect();
                dc.DrawText(
                    &s_u16,
                    &self.typo.dock_format,
                    &D2D_RECT_F { left: search_l + 10.0, top: search_rc.top, right: search_r - 24.0, bottom: search_rc.bottom },
                    if st.search_query.is_empty() { &self.dev.muted_brush } else { &self.dev.text_brush },
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
                if !st.search_query.is_empty() {
                    let clr_u16: Vec<u16> = "×".encode_utf16().collect();
                    dc.DrawText(
                        &clr_u16,
                        &self.typo.dock_format,
                        &D2D_RECT_F { left: search_r - 24.0, top: search_rc.top, right: search_r - 4.0, bottom: search_rc.bottom },
                        &self.dev.muted_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }

                // Breadcrumb path bar
                let path_rc = D2D_RECT_F { left: 94.0, top: tb_top + 6.0, right: (search_l - 8.0).max(160.0), bottom: tb_bot - 6.0 };
                dc.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: path_rc, radiusX: 8.0, radiusY: 8.0 }, &self.dev.pill_bg_brush);
                let p_u16: Vec<u16> = st.current_path.encode_utf16().collect();
                dc.DrawText(
                    &p_u16,
                    &self.typo.dock_format,
                    &D2D_RECT_F { left: path_rc.left + 10.0, top: path_rc.top, right: path_rc.right - 8.0, bottom: path_rc.bottom },
                    &self.dev.text_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );

                // Sidebar divider
                let body_top = tb_bot + 6.0;
                let body_bot = h - FM_STATUS_H_DIP - 4.0;
                dc.FillRectangle(&D2D_RECT_F { left: FM_SIDEBAR_W_DIP, top: body_top, right: FM_SIDEBAR_W_DIP + 1.0, bottom: body_bot }, &self.dev.border_brush);

                // Left sidebar places
                let max_places = ((body_bot - body_top) / 34.0).floor().max(1.0) as usize;
                for (i, pl) in st.places.iter().take(max_places).enumerate() {
                    let pt = body_top + (i as f32) * 34.0;
                    let prc = D2D_RECT_F { left: 10.0, top: pt + 2.0, right: FM_SIDEBAR_W_DIP - 8.0, bottom: pt + 32.0 };
                    let prr = D2D1_ROUNDED_RECT { rect: prc, radiusX: 8.0, radiusY: 8.0 };
                    if pl.active {
                        dc.FillRoundedRectangle(&prr, &self.dev.pill_active_brush);
                    } else if hovered == FileManagerAction::SelectPlace(i) {
                        dc.FillRoundedRectangle(&prr, &self.dev.pill_hover_brush);
                    }
                    let u16s: Vec<u16> = pl.label.encode_utf16().collect();
                    dc.DrawText(
                        &u16s,
                        &self.typo.dock_format,
                        &D2D_RECT_F { left: prc.left + 10.0, top: prc.top, right: prc.right - 6.0, bottom: prc.bottom },
                        if pl.active { &self.dev.accent_brush } else { &self.dev.text_brush },
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }

                // Main list column headers
                let list_l = FM_SIDEBAR_W_DIP + 10.0;
                let list_r = w - 14.0;
                let col_hdr_u16: Vec<u16> = "名称".encode_utf16().collect();
                dc.DrawText(
                    &col_hdr_u16,
                    &self.typo.dock_format,
                    &D2D_RECT_F { left: list_l + 10.0, top: body_top, right: list_r - 150.0, bottom: body_top + 22.0 },
                    &self.dev.muted_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
                let meta_hdr_u16: Vec<u16> = "大小 / 类型".encode_utf16().collect();
                dc.DrawText(
                    &meta_hdr_u16,
                    &self.typo.dock_format,
                    &D2D_RECT_F { left: list_r - 145.0, top: body_top, right: list_r - 8.0, bottom: body_top + 22.0 },
                    &self.dev.muted_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );

                // Scrollable entry rows
                let list_top = body_top + 26.0;
                let max_vis = ((body_bot - list_top) / FM_ROW_H_DIP).floor().max(1.0) as usize;
                if st.rows.is_empty() {
                    let empty_msg = if st.loading { "正在读取目录…" } else { "此目录为空（或无匹配结果）" };
                    let eu16: Vec<u16> = empty_msg.encode_utf16().collect();
                    dc.DrawText(
                        &eu16,
                        &self.typo.title_format,
                        &D2D_RECT_F { left: list_l + 20.0, top: list_top + 30.0, right: list_r - 20.0, bottom: list_top + 64.0 },
                        &self.dev.muted_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                } else {
                    for (vis_i, row) in st.rows.iter().skip(st.scroll_offset).take(max_vis).enumerate() {
                        let rt = list_top + (vis_i as f32) * FM_ROW_H_DIP;
                        let rrc = D2D_RECT_F { left: list_l, top: rt + 1.0, right: list_r, bottom: rt + FM_ROW_H_DIP - 2.0 };
                        let rrr = D2D1_ROUNDED_RECT { rect: rrc, radiusX: 7.0, radiusY: 7.0 };
                        if row.selected {
                            dc.FillRoundedRectangle(&rrr, &self.dev.pill_active_brush);
                        } else if hovered == FileManagerAction::SelectRow(vis_i) {
                            dc.FillRoundedRectangle(&rrr, &self.dev.pill_hover_brush);
                        }
                        let prefix = if row.is_dir { "📁  " } else { "📄  " };
                        let name_full = format!("{prefix}{}", row.name);
                        let nu16: Vec<u16> = name_full.encode_utf16().collect();
                        dc.DrawText(
                            &nu16,
                            &self.typo.dock_format,
                            &D2D_RECT_F { left: rrc.left + 10.0, top: rrc.top, right: list_r - 150.0, bottom: rrc.bottom },
                            &self.dev.text_brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                        let mu16: Vec<u16> = row.meta.encode_utf16().collect();
                        dc.DrawText(
                            &mu16,
                            &self.typo.dock_format,
                            &D2D_RECT_F { left: list_r - 145.0, top: rrc.top, right: list_r - 8.0, bottom: rrc.bottom },
                            &self.dev.muted_brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                }

                // Bottom status bar
                let st_top = h - FM_STATUS_H_DIP;
                dc.FillRectangle(&D2D_RECT_F { left: 10.0, top: st_top, right: w - 10.0, bottom: st_top + 1.0 }, &self.dev.border_brush);
                let footer_str = format!("{}   |   {}", st.status_text, st.mft_status_text);
                let fu16: Vec<u16> = footer_str.encode_utf16().collect();
                dc.DrawText(
                    &fu16,
                    &self.typo.dock_format,
                    &D2D_RECT_F { left: 14.0, top: st_top + 2.0, right: w - 114.0, bottom: h - 2.0 },
                    &self.dev.muted_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
                if st.has_next_page {
                    let lm_rc = D2D_RECT_F { left: w - 104.0, top: st_top + 3.0, right: w - 12.0, bottom: h - 3.0 };
                    dc.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT { rect: lm_rc, radiusX: 6.0, radiusY: 6.0 },
                        if hovered == FileManagerAction::LoadMore { &self.dev.pill_hover_brush } else { &self.dev.pill_bg_brush },
                    );
                    let lu16: Vec<u16> = "加载下一页".encode_utf16().collect();
                    dc.DrawText(&lu16, &self.typo.dock_format, &lm_rc, &self.dev.accent_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                }

                dc.PopAxisAlignedClip();
                dc.EndDraw(None, None)
                    .map_err(|e| self.dev.map_present_error(e.code().0))?;
                dc.SetTarget(None);

                let hr = surface.swap_chain.Present(0, DXGI_PRESENT(0));
                if hr.is_err() {
                    return Err(self.dev.map_present_error(hr.0));
                }
                let _ = self.dev.dcomp_device.Commit();
            }
            Ok(())
        }

        pub fn render_drag_icon(
            &self,
            surface: &WindowSurface,
            icon_key: Option<u64>,
            label: &str,
            alpha: f32,
        ) -> Result<(), GpuError> {
            let scale = 96.0 / surface.dpi.max(96.0);
            let w = surface.width_px as f32 * scale;
            let h = surface.height_px as f32 * scale;
            let a = alpha.clamp(0.0, 1.0);
            unsafe {
                let dc = &self.dev.d2d_context;
                dc.SetTarget(&surface.target_bitmap);
                dc.SetDpi(surface.dpi, surface.dpi);
                dc.BeginDraw();
                dc.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
                if a > 0.02 {
                    let icon_sz = 36.0f32.min(w - 8.0).min(h - 8.0).max(16.0);
                    let ix = (w - icon_sz) * 0.5;
                    let iy = (h - icon_sz) * 0.5;
                    let dst = D2D_RECT_F {
                        left: ix,
                        top: iy,
                        right: ix + icon_sz,
                        bottom: iy + icon_sz,
                    };
                    if !self.draw_cached_icon(icon_key, &dst, a) {
                        let badge = D2D1_ROUNDED_RECT { rect: dst, radiusX: 8.0, radiusY: 8.0 };
                        dc.FillRoundedRectangle(&badge, &self.dev.pill_active_brush);
                        let glyph: String = label
                            .trim()
                            .chars()
                            .next()
                            .map(|c| c.to_uppercase().collect())
                            .unwrap_or_else(|| "W".to_string());
                        let glyph_u16: Vec<u16> = glyph.encode_utf16().collect();
                        dc.DrawText(
                            &glyph_u16,
                            &self.typo.dock_format,
                            &dst,
                            &self.dev.text_brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                }
                dc.EndDraw(None, None).map_err(|e| GpuError::HResult(e.code().0 as u32))?;
                dc.SetTarget(None);
                let _ = surface.swap_chain.Present(0, DXGI_PRESENT(0));
                let _ = self.dev.dcomp_device.Commit();
                Ok(())
            }
        }

        /// Renders Stage F r6 MonitorPicker (Scheme A: proportional mini monitor topology + clickable list).
        pub fn render_monitor_picker(
            &self,
            surface: &WindowSurface,
            items: &[MonitorPickerItem],
            hovered_idx: Option<usize>,
            open_progress: f32,
            anchor_from_left: bool,
        ) -> Result<(), GpuError> {
            let scale = 96.0 / surface.dpi.max(96.0);
            let w = surface.width_px as f32 * scale;
            let h = surface.height_px as f32 * scale;
            let p = open_progress.clamp(0.0, 1.0);

            unsafe {
                let dc = &self.dev.d2d_context;
                dc.SetTarget(&surface.target_bitmap);
                dc.SetDpi(surface.dpi, surface.dpi);
                dc.BeginDraw();
                dc.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));

                if p <= 0.02 || items.is_empty() {
                    dc.EndDraw(None, None).map_err(|e| GpuError::HResult(e.code().0 as u32))?;
                    dc.SetTarget(None);
                    let _ = surface.swap_chain.Present(0, DXGI_PRESENT(0));
                    let _ = self.dev.dcomp_device.Commit();
                    return Ok(());
                }

                // Stage F r9 (#2): Arrow-origin ball-to-menu Morph / Bloom animation!
                // Spawns as a 16x16 luminous orb beside the parent `▸` arrow and smoothly
                // glides & expands its bounds + corner radius into the full glass menu card.
                let ease = 1.0 - (1.0 - p).powi(3);
                let anchor_x = if anchor_from_left { 10.0 } else { (w - 10.0).max(10.0) };
                let anchor_y = (CTX_MENU_PAD_DIP + CTX_MENU_ROW_H_DIP * 1.5 + CTX_MENU_ROW_GAP_DIP).min(h * 0.5);
                let ball_d = 16.0f32;
                let b_left = (anchor_x - ball_d * 0.5).clamp(0.5, (w - ball_d - 0.5).max(0.5));
                let b_top = (anchor_y - ball_d * 0.5).clamp(0.5, (h - ball_d - 0.5).max(0.5));
                let b_right = b_left + ball_d;
                let b_bottom = b_top + ball_d;

                let cur_l = b_left + (0.5 - b_left) * ease;
                let cur_t = b_top + (0.5 - b_top) * ease;
                let cur_r = b_right + ((w - 0.5) - b_right) * ease;
                let cur_b = b_bottom + ((h - 0.5) - b_bottom) * ease;
                let cur_w = (cur_r - cur_l).max(ball_d);
                let cur_h = (cur_b - cur_t).max(ball_d);
                let circle_r = (cur_w.min(cur_h)) * 0.5;
                let rad = circle_r + (11.0 - circle_r) * ease;

                let panel = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cur_l,
                        top: cur_t,
                        right: cur_r,
                        bottom: cur_b,
                    },
                    radiusX: rad,
                    radiusY: rad,
                };
                self.draw_glass_panel(&panel, p.clamp(0.0, 1.0));
                if p < 0.45 {
                    dc.DrawRoundedRectangle(&panel, &self.dev.accent_brush, 1.6, None);
                } else {
                    dc.DrawRoundedRectangle(&panel, &self.dev.border_brush, 1.0, None);
                }

                if p >= 0.42 {
                    dc.PushAxisAlignedClip(
                        &D2D_RECT_F {
                            left: cur_l + 1.0,
                            top: cur_t + 1.0,
                            right: (cur_r - 1.0).max(cur_l + 2.0),
                            bottom: (cur_b - 1.0).max(cur_t + 2.0),
                        },
                        D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    );

                    // Header title
                    let title: Vec<u16> = "移动到屏幕".encode_utf16().collect();
                    dc.DrawText(
                        &title,
                        &self.typo.title_format,
                        &D2D_RECT_F {
                            left: MONITOR_PICKER_PAD_DIP,
                            top: MONITOR_PICKER_PAD_DIP - 2.0,
                            right: w - MONITOR_PICKER_PAD_DIP,
                            bottom: MONITOR_PICKER_PAD_DIP + MONITOR_PICKER_HEADER_H_DIP,
                        },
                        &self.dev.text_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );

                    // Mini monitor topology tray
                    let tray_top = MONITOR_PICKER_PAD_DIP + MONITOR_PICKER_HEADER_H_DIP;
                    let tray_rc = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: MONITOR_PICKER_PAD_DIP,
                            top: tray_top,
                            right: w - MONITOR_PICKER_PAD_DIP,
                            bottom: tray_top + MONITOR_PICKER_TOPO_H_DIP,
                        },
                        radiusX: 8.0,
                        radiusY: 8.0,
                    };
                    dc.FillRoundedRectangle(&tray_rc, &self.dev.pill_bg_brush);
                    dc.DrawRoundedRectangle(&tray_rc, &self.dev.border_brush, 0.8, None);

                    let boxes = compute_monitor_topology_boxes_dip(items);
                    for (i, (item, &(bl, bt, br, bb))) in items.iter().zip(boxes.iter()).enumerate() {
                        let hovered = hovered_idx == Some(i) && !item.is_current;
                        let mbox = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: bl, top: bt, right: br, bottom: bb },
                            radiusX: 5.0,
                            radiusY: 5.0,
                        };
                        let fill = if hovered {
                            &self.dev.pill_active_brush
                        } else if item.is_current {
                            &self.dev.pill_hover_brush
                        } else {
                            &self.dev.panel_bg_brush
                        };
                        dc.FillRoundedRectangle(&mbox, fill);
                        let (stroke, sw) = if hovered || item.is_current {
                            (&self.dev.accent_brush, 1.8)
                        } else {
                            (&self.dev.border_brush, 1.0)
                        };
                        dc.DrawRoundedRectangle(&mbox, stroke, sw, None);

                        let num_txt = if item.is_current {
                            format!("{} · 当前", item.index)
                        } else {
                            format!("{}", item.index)
                        };
                        let num_u16: Vec<u16> = num_txt.encode_utf16().collect();
                        dc.DrawText(
                            &num_u16,
                            &self.typo.dock_format,
                            &mbox.rect,
                            if item.is_current || hovered {
                                &self.dev.text_brush
                            } else {
                                &self.dev.muted_brush
                            },
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }

                    // Bottom clickable monitor list rows
                    let list_top = tray_top + MONITOR_PICKER_TOPO_H_DIP + 10.0;
                    for (i, item) in items.iter().enumerate() {
                        let ry = list_top + (i as f32) * MONITOR_PICKER_ROW_H_DIP;
                        let hovered = hovered_idx == Some(i) && !item.is_current;
                        let row_rc = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: MONITOR_PICKER_PAD_DIP,
                                top: ry + 2.0,
                                right: w - MONITOR_PICKER_PAD_DIP,
                                bottom: ry + MONITOR_PICKER_ROW_H_DIP - 2.0,
                            },
                            radiusX: 7.0,
                            radiusY: 7.0,
                        };
                        if hovered {
                            dc.FillRoundedRectangle(&row_rc, &self.dev.pill_active_brush);
                            let bar = D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F {
                                    left: MONITOR_PICKER_PAD_DIP + 2.0,
                                    top: ry + 7.0,
                                    right: MONITOR_PICKER_PAD_DIP + 5.0,
                                    bottom: ry + MONITOR_PICKER_ROW_H_DIP - 7.0,
                                },
                                radiusX: 1.5,
                                radiusY: 1.5,
                            };
                            dc.FillRoundedRectangle(&bar, &self.dev.accent_brush);
                        }
                        let left_txt: Vec<u16> = item.label.encode_utf16().collect();
                        let right_str = if item.is_current {
                            "当前".to_string()
                        } else {
                            item.resolution.clone()
                        };
                        let right_txt: Vec<u16> = right_str.encode_utf16().collect();
                        let brush = if item.is_current {
                            &self.dev.muted_brush
                        } else {
                            &self.dev.text_brush
                        };
                        dc.DrawText(
                            &left_txt,
                            &self.typo.title_format,
                            &D2D_RECT_F {
                                left: MONITOR_PICKER_PAD_DIP + 10.0,
                                top: ry + 2.0,
                                right: w - MONITOR_PICKER_PAD_DIP - 74.0,
                                bottom: ry + MONITOR_PICKER_ROW_H_DIP - 2.0,
                            },
                            brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                        dc.DrawText(
                            &right_txt,
                            &self.typo.meta_format,
                            &D2D_RECT_F {
                                left: w - MONITOR_PICKER_PAD_DIP - 76.0,
                                top: ry + 2.0,
                                right: w - MONITOR_PICKER_PAD_DIP - 8.0,
                                bottom: ry + MONITOR_PICKER_ROW_H_DIP - 2.0,
                            },
                            if item.is_current { &self.dev.accent_brush } else { &self.dev.muted_brush },
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }

                    dc.PopAxisAlignedClip();
                }

                dc.EndDraw(None, None).map_err(|e| GpuError::HResult(e.code().0 as u32))?;
                dc.SetTarget(None);
                let _ = surface.swap_chain.Present(0, DXGI_PRESENT(0));
                let _ = self.dev.dcomp_device.Commit();
                Ok(())
            }
        }

        /// r123: Draws a continuous clockwise rounded-rectangle progress ring inset 2 DIP inside `outer_rect`.
        /// Zero pixels drawn when `progress` is `None` or `state == 0` (Idle).
        #[allow(clippy::too_many_arguments)]
        unsafe fn draw_square_progress_ring(
            &self,
            dc: &ID2D1DeviceContext,
            outer_left: f32,
            outer_top: f32,
            outer_right: f32,
            outer_bottom: f32,
            outer_radius: f32,
            progress: Option<f32>,
            state: u8,
            alpha: f32,
        ) {
            let Some(prog) = progress else {
                return;
            };
            if state == 0 || alpha <= 0.005 {
                return;
            }
            let inset = 2.0f32;
            let l = outer_left + inset;
            let t = outer_top + inset;
            let r = outer_right - inset;
            let b = outer_bottom - inset;
            let rad = (outer_radius - inset).max(2.0);
            let pts = super::sample_rounded_rect_progress_points(l, t, r, b, rad, prog);
            if pts.len() < 2 {
                return;
            }
            let col = match state {
                2 => D2D1_COLOR_F { r: 0.22, g: 0.84, b: 0.48, a: 0.96 * alpha }, // Done: emerald green
                3 => D2D1_COLOR_F { r: 0.96, g: 0.32, b: 0.35, a: 0.96 * alpha }, // Failed: crimson red
                4 => D2D1_COLOR_F { r: 0.98, g: 0.75, b: 0.14, a: 0.96 * alpha }, // Paused: amber
                _ => D2D1_COLOR_F { r: 0.36, g: 0.71, b: 0.99, a: 0.96 * alpha }, // Running: accent blue
            };
            unsafe {
                if let Ok(geom) = self.dev.d2d_factory.CreatePathGeometry()
                    && let Ok(sink) = geom.Open()
                {
                    let mut p0 = D2D1_ELLIPSE::default().point;
                    p0.X = pts[0].0;
                    p0.Y = pts[0].1;
                    sink.BeginFigure(p0, D2D1_FIGURE_BEGIN_HOLLOW);
                    for &(px, py) in &pts[1..] {
                        let mut pt = D2D1_ELLIPSE::default().point;
                        pt.X = px;
                        pt.Y = py;
                        sink.AddLine(pt);
                    }
                    sink.EndFigure(if prog >= 0.999 {
                        D2D1_FIGURE_END_CLOSED
                    } else {
                        D2D1_FIGURE_END_OPEN
                    });
                    let _ = sink.Close();
                    let glow_col = D2D1_COLOR_F { a: col.a * 0.28, ..col };
                    if let Ok(glow_br) = dc.CreateSolidColorBrush(&glow_col, None) {
                        dc.DrawGeometry(&geom, &glow_br, 4.2, &self.dev.round_stroke);
                    }
                    if let Ok(br) = dc.CreateSolidColorBrush(&col, None) {
                        dc.DrawGeometry(&geom, &br, 1.9, &self.dev.round_stroke);
                    }
                    // Bright leading-tip spark while Running (state == 1) and not yet closed
                    if state == 1 && prog < 0.995
                        && let Some(&(tx, ty)) = pts.last()
                    {
                        let tip_col = D2D1_COLOR_F { r: 0.85, g: 0.96, b: 1.0, a: 0.95 * alpha };
                        if let Ok(tip_br) = dc.CreateSolidColorBrush(&tip_col, None) {
                            let mut tip = D2D1_ELLIPSE::default();
                            tip.point.X = tx;
                            tip.point.Y = ty;
                            tip.radiusX = 1.6;
                            tip.radiusY = 1.6;
                            dc.FillEllipse(&tip, &tip_br);
                        }
                    }
                }
            }
        }

        #[allow(clippy::too_many_arguments)]
        pub fn render_dock_preview(
            &self,
            surface: &WindowSurface,
            titles: &[String],
            hovered_idx: Option<usize>,
            highlight_x_dip: Option<f32>,
            highlight_alpha: f32,
            open_progress: f32,
            progress_ring: Option<(f32, u8, f32)>,
        ) -> Result<(), GpuError> {
            let scale = 96.0 / surface.dpi.max(96.0);
            let w = surface.width_px as f32 * scale;
            let full_h = surface.height_px as f32 * scale;
            let p = open_progress.clamp(0.0, 1.0);

            unsafe {
                let dc = &self.dev.d2d_context;
                dc.SetTarget(&surface.target_bitmap);
                dc.SetDpi(surface.dpi, surface.dpi);
                dc.BeginDraw();
                dc.Clear(Some(&D2D1_COLOR_F {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 0.0,
                }));

                if p > 0.05 && !titles.is_empty() {
                    let vis_h = (full_h * p).max(4.0);
                    let top_y = (full_h - vis_h).max(0.0);
                    let clip_rc = D2D_RECT_F {
                        left: 0.0,
                        top: top_y,
                        right: w,
                        bottom: full_h,
                    };
                    dc.PushAxisAlignedClip(&clip_rc, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);

                    let rad = (vis_h * 0.45).min(11.0);
                    let outer = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: 0.5,
                            top: top_y + 0.5,
                            right: (w - 0.5).max(1.0),
                            bottom: (full_h - 0.5).max(top_y + 1.5),
                        },
                        radiusX: rad,
                        radiusY: rad,
                    };
                    dc.FillRoundedRectangle(&outer, &self.dev.panel_bg_brush);
                    dc.DrawRoundedRectangle(&outer, &self.dev.border_brush, 1.0, None);

                    let card_w = super::dock_preview_card_w_dip(titles.len());
                    for (idx, title) in titles.iter().take(DOCK_PREVIEW_MAX_CARDS).enumerate() {
                        let card_l = DOCK_PREVIEW_PAD_DIP
                            + (idx as f32) * (card_w + DOCK_PREVIEW_GAP_DIP);
                        let card_t = DOCK_PREVIEW_PAD_DIP;
                        let card_rc = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: card_l,
                                top: card_t,
                                right: card_l + card_w,
                                bottom: card_t + DOCK_PREVIEW_CARD_H_DIP,
                            },
                            radiusX: 8.0,
                            radiusY: 8.0,
                        };
                        let hov = hovered_idx == Some(idx);
                        dc.FillRoundedRectangle(
                            &card_rc,
                            if hov {
                                &self.dev.pill_hover_brush
                            } else {
                                &self.dev.pill_bg_brush
                            },
                        );
                        dc.DrawRoundedRectangle(&card_rc, &self.dev.border_brush, 0.7, None);
                        if let Some((pr, ps, pa)) = progress_ring {
                            self.draw_square_progress_ring(
                                dc,
                                card_l,
                                card_t,
                                card_l + card_w,
                                card_t + DOCK_PREVIEW_CARD_H_DIP,
                                8.0,
                                Some(pr),
                                ps,
                                pa * p,
                            );
                        }

                        let title_rc = D2D_RECT_F {
                            left: card_l + 8.0,
                            top: card_t + 2.0,
                            right: card_l + card_w - 26.0,
                            bottom: card_t + DOCK_PREVIEW_TITLE_H_DIP,
                        };
                        let close_rc = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: card_l + card_w - 23.0,
                                top: card_t + 4.0,
                                right: card_l + card_w - 5.0,
                                bottom: card_t + 22.0,
                            },
                            radiusX: 4.5,
                            radiusY: 4.5,
                        };
                        if hov {
                            dc.FillRoundedRectangle(&close_rc, &self.dev.pill_active_brush);
                        }
                        let x_u16: Vec<u16> = "×".encode_utf16().collect();
                        dc.DrawText(
                            &x_u16,
                            &self.typo.dock_format,
                            &close_rc.rect,
                            if hov {
                                &self.dev.text_brush
                            } else {
                                &self.dev.muted_brush
                            },
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                        let t_u16: Vec<u16> = title.encode_utf16().collect();
                        dc.DrawText(
                            &t_u16,
                            &self.typo.title_format,
                            &title_rc,
                            &self.dev.text_brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }

                    // Smooth spring-gliding white highlight ring (invisible when unexpanded / highlight_alpha <= 0.02)
                    if let Some(hx) = highlight_x_dip
                        && highlight_alpha > 0.02
                    {
                        let hl_rc = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: hx,
                                top: DOCK_PREVIEW_PAD_DIP,
                                right: hx + card_w,
                                bottom: DOCK_PREVIEW_PAD_DIP + DOCK_PREVIEW_CARD_H_DIP,
                            },
                            radiusX: 8.5,
                            radiusY: 8.5,
                        };
                        let a = (highlight_alpha.clamp(0.0, 1.0) * 0.84).clamp(0.0, 0.9);
                        if let Ok(wb) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a }, None) {
                            dc.DrawRoundedRectangle(&hl_rc, &wb, 2.0, None);
                        }
                    }

                    dc.PopAxisAlignedClip();
                }

                dc.EndDraw(None, None)
                    .map_err(|e| self.dev.map_present_error(e.code().0))?;
                dc.SetTarget(None);

                let hr = surface.swap_chain.Present(0, DXGI_PRESENT(0));
                if hr.is_err() {
                    return Err(self.dev.map_present_error(hr.0));
                }
                let _ = self.dev.dcomp_device.Commit();
            }
            Ok(())
        }

        pub fn render_dock_styled(
            &self,
            surface: &WindowSurface,
            items: &[DockItemVisual],
            drop_highlight: bool,
            dragging_idx: Option<usize>,
            compact_mac: bool,
            anim_width_dip: Option<f32>,
        ) -> Result<(), GpuError> {
            if !compact_mac {
                return self.render_dock(surface, items, drop_highlight, dragging_idx, anim_width_dip);
            }
            let scale = 96.0 / surface.dpi.max(96.0);
            let canvas_w = surface.width_px as f32 * scale;
            let w = anim_width_dip.unwrap_or(canvas_w).clamp(80.0, canvas_w);
            let ox = (canvas_w - w) * 0.5;
            let h = surface.height_px as f32 * scale;

            unsafe {
                let dc = &self.dev.d2d_context;
                dc.SetTarget(&surface.target_bitmap);
                dc.SetDpi(surface.dpi, surface.dpi);
                dc.BeginDraw();
                dc.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));

                let outer = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: ox + 0.5,
                        top: 0.5,
                        right: (ox + w - 0.5).max(ox + 1.0),
                        bottom: (h - 0.5).max(1.0),
                    },
                    radiusX: 16.0,
                    radiusY: 16.0,
                };
                self.draw_glass_panel(&outer, 1.0);
                if drop_highlight {
                    dc.DrawRoundedRectangle(&outer, &self.dev.accent_brush, 2.0, None);
                } else {
                    dc.DrawRoundedRectangle(&outer, &self.dev.border_brush, 1.0, None);
                }

                let presences: Vec<f32> = items.iter().map(|it| it.presence.clamp(0.0, 1.0)).collect();
                let slot_rects = compute_dock_slot_rects_dip(&presences, canvas_w, w, true);

                for (i, item) in items.iter().enumerate() {
                    let p = item.presence.clamp(0.0, 1.0);
                    let (slot_left, slot_w) = slot_rects[i];
                    if p < 0.04 || slot_w < 4.0 {
                        continue;
                    }
                    let ht = item.hover_lift.clamp(0.0, 1.2) * p;
                    let lift = ht * 6.0;
                    let vis_scale = 0.65 + 0.35 * p;
                    let grow = slot_w * 0.12 * ht;
                    let vis_w = (slot_w + grow) * vis_scale;
                    let cx = slot_left + slot_w * 0.5 + item.offset_x_dip;
                    let left = cx - vis_w * 0.5;
                    let right = cx + vis_w * 0.5;
                    let full_top = (7.0 - lift).max(0.5);
                    let full_bot = (h - 7.0 - lift * 0.30).max(full_top + 28.0);
                    let cy = (full_top + full_bot) * 0.5;
                    let half_h = (full_bot - full_top) * 0.5 * vis_scale;
                    let card_top = cy - half_h;
                    let card_bottom = cy + half_h;

                    // Stage F r10: When an icon is being dragged, leave its slot clean (no duplicate icon split!);
                    // the real icon floats topmost under the cursor in LumaShellDragIcon.
                    let is_dragged = dragging_idx == Some(i);
                    if is_dragged {
                        continue;
                    }
                    if item.is_hovered || item.is_active {
                        let hover_glow = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: left + 2.0, top: card_top + 1.0, right: right - 2.0, bottom: card_bottom - 1.0 },
                            radiusX: 10.0,
                            radiusY: 10.0,
                        };
                        self.draw_control_feedback(
                            &hover_glow,
                            super::ControlFeedbackState {
                                hovered: item.is_hovered,
                                pressed: super::shell_pointer_pressed(),
                                disabled: false,
                                focused: false,
                            },
                        );
                    }

                    // Stage F r4: Pure centered 32x32 real icon in compact Dock cards (zero chopped text!)
                    let icon_sz = (32.0f32 * vis_scale).min((vis_w - 6.0).max(12.0));
                    let bx = cx - icon_sz * 0.5;
                    let by = card_top + ((card_bottom - card_top) - icon_sz) * 0.5;
                    let icon_dst = D2D_RECT_F {
                        left: bx,
                        top: by,
                        right: bx + icon_sz,
                        bottom: by + icon_sz,
                    };
                    let icon_alpha = (if item.is_minimized { 0.62 } else { 1.0 }) * p;
                    if !self.draw_cached_icon(item.icon_key, &icon_dst, icon_alpha) {
                        let badge_rc = D2D1_ROUNDED_RECT {
                            rect: icon_dst,
                            radiusX: 7.5,
                            radiusY: 7.5,
                        };
                        dc.FillRoundedRectangle(&badge_rc, &self.dev.pill_active_brush);
                        let glyph: String = item
                            .label
                            .trim()
                            .chars()
                            .next()
                            .map(|c| c.to_uppercase().collect())
                            .unwrap_or_else(|| "W".to_string());
                        let glyph_u16: Vec<u16> = glyph.encode_utf16().collect();
                        dc.DrawText(
                            &glyph_u16,
                            &self.typo.dock_format,
                            &badge_rc.rect,
                            &self.dev.text_brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }

                    // r123: Outer square progress ring inset 2 DIP inside Dock icon card (zero pixels when idle)
                    self.draw_square_progress_ring(
                        dc,
                        left,
                        card_top,
                        right,
                        card_bottom,
                        9.0,
                        item.progress_ring,
                        item.progress_ring_state,
                        item.progress_ring_alpha * p,
                    );

                    // Stage F r3: Native Win11-style stacked depth edge + segmented indicators (no ugly `×2`)
                    if item.window_count > 1 {
                        let stack_rim = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: left + 3.0,
                                top: (card_top - 2.5).max(1.0),
                                right: right - 3.0,
                                bottom: card_top + 1.5,
                            },
                            radiusX: 2.0,
                            radiusY: 2.0,
                        };
                        dc.FillRoundedRectangle(&stack_rim, &self.dev.border_brush);
                    }

                    let cx = (left + right) * 0.5;
                    let ind_brush = if item.is_active {
                        &self.dev.accent_brush
                    } else {
                        &self.dev.muted_brush
                    };
                    if item.window_count > 1 {
                        let cnt_str = if item.window_count > 99 { "99+".to_string() } else { item.window_count.to_string() };
                        let bw = if cnt_str.len() >= 2 { 19.0 } else { 15.0 };
                        let badge_rc = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: (right - bw - 1.0).max(left + 2.0),
                                top: (card_bottom - 14.5).max(card_top + 2.0),
                                right: right - 1.0,
                                bottom: card_bottom - 0.5,
                            },
                            radiusX: super::DesignTokens::RADIUS_SM,
                            radiusY: super::DesignTokens::RADIUS_SM,
                        };
                        dc.FillRoundedRectangle(&badge_rc, &self.dev.panel_bg_brush);
                        dc.DrawRoundedRectangle(&badge_rc, &self.dev.border_brush, 0.9, None);
                        let cu16: Vec<u16> = cnt_str.encode_utf16().collect();
                        dc.DrawText(
                            &cu16,
                            &self.typo.dock_format,
                            &badge_rc.rect,
                            &self.dev.text_brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                        let bar = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: cx - 5.5, top: h - 4.5, right: cx + 5.5, bottom: h - 2.0 },
                            radiusX: 1.2,
                            radiusY: 1.2,
                        };
                        dc.FillRoundedRectangle(&bar, ind_brush);
                    } else if item.is_active {
                        let dot = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: cx - 6.0,
                                top: h - 4.8,
                                right: cx + 6.0,
                                bottom: h - 2.0,
                            },
                            radiusX: 1.4,
                            radiusY: 1.4,
                        };
                        dc.FillRoundedRectangle(&dot, &self.dev.accent_brush);
                    } else if !item.is_minimized {
                        let dot = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: cx - 2.5,
                                top: h - 4.5,
                                right: cx + 2.5,
                                bottom: h - 2.0,
                            },
                            radiusX: 1.25,
                            radiusY: 1.25,
                        };
                        dc.FillRoundedRectangle(&dot, &self.dev.muted_brush);
                    }
                }

                dc.EndDraw(None, None)
                    .map_err(|e| self.dev.map_present_error(e.code().0))?;
                dc.SetTarget(None);

                let hr = surface.swap_chain.Present(0, DXGI_PRESENT(0));
                if hr.is_err() {
                    return Err(self.dev.map_present_error(hr.0));
                }
                self.dev
                    .dcomp_device
                    .Commit()
                    .map_err(|e| self.dev.map_present_error(e.code().0))?;
                Ok(())
            }
        }

        pub fn render_dock(
            &self,
            surface: &WindowSurface,
            items: &[DockItemVisual],
            drop_highlight: bool,
            dragging_idx: Option<usize>,
            anim_width_dip: Option<f32>,
        ) -> Result<(), GpuError> {
            let scale = 96.0 / surface.dpi.max(96.0);
            let canvas_w = surface.width_px as f32 * scale;
            let w = anim_width_dip.unwrap_or(canvas_w).clamp(100.0, canvas_w);
            let ox = (canvas_w - w) * 0.5;
            let h = surface.height_px as f32 * scale;

            unsafe {
                let dc = &self.dev.d2d_context;
                dc.SetTarget(&surface.target_bitmap);
                dc.SetDpi(surface.dpi, surface.dpi);
                dc.BeginDraw();
                dc.Clear(Some(&D2D1_COLOR_F {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 0.0,
                }));

                // Outer glass highlight border.
                let outer = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: ox + 0.5,
                        top: 0.5,
                        right: (ox + w - 0.5).max(ox + 1.0),
                        bottom: (h - 0.5).max(1.0),
                    },
                    radiusX: 10.0,
                    radiusY: 10.0,
                };
                self.draw_glass_panel(&outer, 1.0);
                let outer_brush = if drop_highlight {
                    &self.dev.accent_brush
                } else {
                    &self.dev.border_brush
                };
                let outer_w = if drop_highlight { 2.0 } else { 1.0 };
                dc.DrawRoundedRectangle(&outer, outer_brush, outer_w, None);

                if !items.is_empty() {
                    let sum_p: f32 = items
                        .iter()
                        .map(|it| it.presence.clamp(0.0, 1.0))
                        .sum::<f32>()
                        .max(0.05);
                    let gap_weight: f32 = items
                        .iter()
                        .enumerate()
                        .skip(1)
                        .map(|(_, it)| it.presence.clamp(0.0, 1.0))
                        .sum();
                    let inner_w = (w - DOCK_PAD_X_DIP * 2.0).max(1.0);
                    let total_gaps = gap_weight * DOCK_ITEM_GAP_DIP;
                    let unit_slot_w = ((inner_w - total_gaps) / sum_p).max(24.0);
                    let mut cursor_x = ox + DOCK_PAD_X_DIP;

                    for (idx, item) in items.iter().enumerate() {
                        let p = item.presence.clamp(0.0, 1.0);
                        if idx > 0 {
                            cursor_x += DOCK_ITEM_GAP_DIP * p;
                        }
                        let slot_w = unit_slot_w * p;
                        let left = cursor_x;
                        let right = left + slot_w;
                        cursor_x += slot_w;
                        if p < 0.05 || slot_w < 8.0 {
                            continue;
                        }
                        let lift = (item.hover_lift.clamp(0.0, 1.2) * 8.0 * p).max(0.0);
                        let pill_rect = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left,
                                top: 6.0 - lift,
                                right,
                                bottom: (h - 6.0 - lift * 0.4).max(14.0),
                            },
                            radiusX: 7.0,
                            radiusY: 7.0,
                        };
                        let bg = if dragging_idx == Some(idx) {
                            &self.dev.accent_brush
                        } else if item.is_active {
                            &self.dev.pill_active_brush
                        } else if item.is_hovered {
                            &self.dev.pill_hover_brush
                        } else {
                            &self.dev.pill_bg_brush
                        };
                        dc.FillRoundedRectangle(&pill_rect, bg);
                        if item.is_hovered {
                            self.draw_control_feedback(
                                &pill_rect,
                                super::ControlFeedbackState {
                                    hovered: true,
                                    pressed: super::shell_pointer_pressed(),
                                    disabled: false,
                                    focused: item.is_active,
                                },
                            );
                        }

                        // Active/running bottom indicator bar.
                        if item.is_active || !item.is_minimized {
                            let ind_w = if item.is_active { 18.0 } else { 6.0 };
                            let cx = (left + right) * 0.5;
                            let indicator = D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F {
                                    left: cx - ind_w * 0.5,
                                    top: (h - 4.5).max(10.0),
                                    right: cx + ind_w * 0.5,
                                    bottom: (h - 2.0).max(12.0),
                                },
                                radiusX: 1.25,
                                radiusY: 1.25,
                            };
                            let ind_brush = if item.is_active {
                                &self.dev.accent_brush
                            } else {
                                &self.dev.muted_brush
                            };
                            dc.FillRoundedRectangle(&indicator, ind_brush);
                        }

                        // Draw leading app icon inside DetailedPill capsule, followed by left-aligned title
                        let pill_cy = (pill_rect.rect.top + pill_rect.rect.bottom) * 0.5;
                        let icon_sz = 18.0f32;
                        let icon_rect = D2D_RECT_F {
                            left: left + 9.0,
                            top: pill_cy - icon_sz * 0.5,
                            right: left + 9.0 + icon_sz,
                            bottom: pill_cy + icon_sz * 0.5,
                        };
                        let has_icon = (right - left) >= 44.0
                            && self.draw_cached_icon(item.icon_key, &icon_rect, 1.0);
                        let label_utf16: Vec<u16> = item.label.encode_utf16().collect();
                        let text_left = if has_icon { left + 33.0 } else { left + 8.0 };
                        let text_rect = D2D_RECT_F {
                            left: text_left,
                            top: pill_rect.rect.top + 1.0,
                            right: (right - 8.0).max(text_left + 8.0),
                            bottom: (pill_rect.rect.bottom - 1.0).max(pill_rect.rect.top + 12.0),
                        };
                        let brush = if item.is_active {
                            &self.dev.text_brush
                        } else {
                            &self.dev.muted_brush
                        };
                        let fmt = if has_icon {
                            &self.typo.title_format
                        } else {
                            &self.typo.dock_format
                        };
                        dc.DrawText(
                            &label_utf16,
                            fmt,
                            &text_rect,
                            brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                }

                dc.EndDraw(None, None)
                    .map_err(|e| self.dev.map_present_error(e.code().0))?;
                dc.SetTarget(None);

                let hr = surface.swap_chain.Present(0, DXGI_PRESENT(0));
                if hr.is_err() {
                    return Err(self.dev.map_present_error(hr.0));
                }
                self.dev
                    .dcomp_device
                    .Commit()
                    .map_err(|e| self.dev.map_present_error(e.code().0))?;
                Ok(())
            }
        }


        /// Renders the M3 `Alt+Space` floating fuzzy launcher onto `surface`.
        pub fn render_launcher(
            &self,
            surface: &WindowSurface,
            query: &str,
            rows: &[LauncherRowVisual],
            total_indexed: usize,
        ) -> Result<(), GpuError> {
            let scale = 96.0 / surface.dpi.max(96.0);
            let w = surface.width_px as f32 * scale;
            let h = surface.height_px as f32 * scale;

            let prompt = if query.is_empty() {
                format!("Search apps ({total_indexed} indexed)...")
            } else {
                query.to_string()
            };
            let prompt_utf16: Vec<u16> = prompt.encode_utf16().collect();

            unsafe {
                let dc = &self.dev.d2d_context;
                dc.SetTarget(&surface.target_bitmap);
                dc.SetDpi(surface.dpi, surface.dpi);
                dc.BeginDraw();
                dc.Clear(Some(&D2D1_COLOR_F {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 0.0,
                }));

                let outer = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: 0.5,
                        top: 0.5,
                        right: (w - 0.5).max(1.0),
                        bottom: (h - 0.5).max(1.0),
                    },
                    radiusX: 11.0,
                    radiusY: 11.0,
                };
                dc.DrawRoundedRectangle(&outer, &self.dev.border_brush, 1.0, None);

                // Search input box
                let input_box = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: 16.0,
                        top: 16.0,
                        right: (w - 16.0).max(100.0),
                        bottom: 56.0,
                    },
                    radiusX: 8.0,
                    radiusY: 8.0,
                };
                dc.FillRoundedRectangle(&input_box, &self.dev.pill_active_brush);
                dc.DrawRoundedRectangle(&input_box, &self.dev.border_brush, 1.0, None);

                let input_text_rect = D2D_RECT_F {
                    left: 28.0,
                    top: 16.0,
                    right: (w - 28.0).max(100.0),
                    bottom: 56.0,
                };
                let prompt_brush = if query.is_empty() {
                    &self.dev.muted_brush
                } else {
                    &self.dev.text_brush
                };
                dc.DrawText(
                    &prompt_utf16,
                    &self.typo.title_format,
                    &input_text_rect,
                    prompt_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );

                // Result rows (up to 6 rows)
                let row_h = 40.0;
                let row_gap = 6.0;
                for (i, row) in rows.iter().take(6).enumerate() {
                    let top = 68.0 + (i as f32) * (row_h + row_gap);
                    let bottom = top + row_h;
                    if bottom > h - 10.0 {
                        break;
                    }
                    let r = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: 16.0,
                            top,
                            right: (w - 16.0).max(100.0),
                            bottom,
                        },
                        radiusX: 7.0,
                        radiusY: 7.0,
                    };
                    if row.selected {
                        dc.FillRoundedRectangle(&r, &self.dev.pill_active_brush);
                        let accent = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: 20.0,
                                top: top + 9.0,
                                right: 23.5,
                                bottom: bottom - 9.0,
                            },
                            radiusX: 1.75,
                            radiusY: 1.75,
                        };
                        dc.FillRoundedRectangle(&accent, &self.dev.accent_brush);
                    } else {
                        dc.FillRoundedRectangle(&r, &self.dev.pill_bg_brush);
                    }

                    let row_utf16: Vec<u16> = row.name.encode_utf16().collect();
                    let text_rc = D2D_RECT_F {
                        left: 34.0,
                        top,
                        right: (w - 28.0).max(100.0),
                        bottom,
                    };
                    let brush = if row.selected {
                        &self.dev.text_brush
                    } else {
                        &self.dev.muted_brush
                    };
                    dc.DrawText(
                        &row_utf16,
                        &self.typo.title_format,
                        &text_rc,
                        brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }

                dc.EndDraw(None, None)
                    .map_err(|e| self.dev.map_present_error(e.code().0))?;
                dc.SetTarget(None);

                let hr = surface.swap_chain.Present(0, DXGI_PRESENT(0));
                if hr.is_err() {
                    return Err(self.dev.map_present_error(hr.0));
                }
                self.dev
                    .dcomp_device
                    .Commit()
                    .map_err(|e| self.dev.map_present_error(e.code().0))?;
                Ok(())
            }
        }

        /// Renders the Stage A cursor-anchored zero-prefix dual-mode Start Menu onto `surface`.
        #[allow(clippy::too_many_arguments)]
        /// Stage H1: Modern dual-column Start Menu v2 renderer with 180Hz semantic-zoom
        /// A–Z jump matrix, smart clipboard action strip, and customizable `1×1`/`2×1` pinned tiles.
        #[allow(clippy::too_many_arguments)]
        pub fn render_start_menu_v2(
            &self,
            surface: &WindowSurface,
            query: &str,
            autocomplete_hint: Option<&str>,
            clip: Option<&StartMenu2ClipVisual>,
            alpha_rows: &[StartMenu2AlphaRowVisual],
            alpha_prefix_y: &[f32],
            alpha_mask: &[bool; 30],
            alpha_slots: &[&str; 30],
            scroll_y_dip: f32,
            letter_grid_t: f32,
            hovered_hit: StartMenu2Hit,
            search_rows: &[StartMenu2SearchRowVisual],
            right_tab: usize,
            tiles: &[StartMenu2TileVisual],
            file_shortcuts: &[StartMenu2FileShortcutVisual],
            power_menu_t: f32,
            pending_power_confirm: Option<usize>,
            user_name: &str,
            user_avatar_icon_key: Option<u64>,
            tab_t: f32,
            open_progress: f32,
            slide_origin: StartMenuSlideOrigin,
            cursor_dip: Option<(f32, f32)>,
        ) -> Result<(), GpuError> {
            let scale = 96.0 / surface.dpi.max(96.0);
            let w = surface.width_px as f32 * scale;
            let h = surface.height_px as f32 * scale;
            let p = open_progress.clamp(0.0, 1.0);

            unsafe {
                let dc = &self.dev.d2d_context;
                dc.SetTarget(&surface.target_bitmap);
                dc.SetDpi(surface.dpi, surface.dpi);
                dc.BeginDraw();
                dc.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));

                if p <= 0.02 {
                    dc.EndDraw(None, None).map_err(|e| GpuError::HResult(e.code().0 as u32))?;
                    dc.SetTarget(None);
                    let _ = surface.swap_chain.Present(0, DXGI_PRESENT(0));
                    let _ = self.dev.dcomp_device.Commit();
                    return Ok(());
                }

                // 180Hz screen-edge slide-in / slide-out (clipped at window edge, zero shrink-scale)
                let ease = 1.0 - (1.0 - p).powi(3);
                let sc = 1.0f32;
                let pw = w;
                let ph = h;
                let ox = 0.0f32;
                let slide_dist = h + 18.0;
                let oy = match slide_origin {
                    StartMenuSlideOrigin::BottomDock => (1.0 - ease) * slide_dist,
                    StartMenuSlideOrigin::TopStartButton => -(1.0 - ease) * slide_dist,
                };
                let panel_alpha = (p * 1.45).clamp(0.0, 1.0);
                dc.PushAxisAlignedClip(
                    &D2D_RECT_F { left: 0.0, top: 0.0, right: w, bottom: h },
                    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                );

                let panel = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: ox + 0.5,
                        top: oy + 0.5,
                        right: (ox + pw - 0.5).max(ox + 2.0),
                        bottom: (oy + ph - 0.5).max(oy + 2.0),
                    },
                    radiusX: 16.0,
                    radiusY: 16.0,
                };
                self.draw_obsidian_panel(&panel, panel_alpha, 0.91);

                if p >= 0.05 {
                    dc.PushAxisAlignedClip(
                        &D2D_RECT_F { left: ox + 1.0, top: oy + 1.0, right: ox + pw - 1.0, bottom: oy + ph - 1.0 },
                        D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    );

                    // 0. Far-Left Windows Classic Rail (User, Luma Files, Settings, Power, Safe Exit)
                    let rail_bg = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: ox + 1.0,
                            top: oy + 1.0,
                            right: ox + SM2_RAIL_W_DIP,
                            bottom: oy + ph - 1.0,
                        },
                        radiusX: 14.0,
                        radiusY: 14.0,
                    };
                    dc.FillRoundedRectangle(&rail_bg, &self.dev.pill_bg_brush);
                    dc.FillRectangle(
                        &D2D_RECT_F {
                            left: ox + SM2_RAIL_W_DIP,
                            top: oy + 10.0,
                            right: ox + SM2_RAIL_W_DIP + 1.0,
                            bottom: oy + ph - 10.0,
                        },
                        &self.dev.border_brush,
                    );
                    let user_initial: String = user_name
                        .chars()
                        .next()
                        .map(|c| c.to_uppercase().to_string())
                        .unwrap_or_else(|| "U".to_string());
                    let rail_rects = compute_sm2_rail_rects_dip();
                    for (ri, &(rl, rt, rr, rb)) in rail_rects.iter().enumerate() {
                        let rrc = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: ox + rl, top: oy + rt, right: ox + rr, bottom: oy + rb },
                            radiusX: if ri == 0 { 18.0 } else { 9.0 },
                            radiusY: if ri == 0 { 18.0 } else { 9.0 },
                        };
                        let rhov = hovered_hit == StartMenu2Hit::RailAction(ri);
                        let ract = ri == 4 && power_menu_t > 0.05;
                        let rprs = rhov && super::shell_pointer_pressed();
                        if ri == 0 {
                            dc.FillRoundedRectangle(&rrc, &self.dev.pill_active_brush);
                            let av_dst = D2D_RECT_F {
                                left: rrc.rect.left + 2.0,
                                top: rrc.rect.top + 2.0,
                                right: rrc.rect.right - 2.0,
                                bottom: rrc.rect.bottom - 2.0,
                            };
                            let _ = &user_initial;
                            if !self.draw_cached_icon(user_avatar_icon_key, &av_dst, 1.0) {
                                let acx = (rrc.rect.left + rrc.rect.right) * 0.5;
                                let acy = (rrc.rect.top + rrc.rect.bottom) * 0.5;
                                let mk_p = |x: f32, y: f32| { let mut p = D2D1_ELLIPSE::default().point; p.X = x; p.Y = y; p };
                                let head = D2D1_ELLIPSE { point: mk_p(acx, acy - 4.0), radiusX: 4.2, radiusY: 4.2 };
                                let body = D2D1_ELLIPSE { point: mk_p(acx, acy + 7.0), radiusX: 7.5, radiusY: 5.5 };
                                dc.DrawEllipse(&head, &self.dev.text_brush, 1.4, None);
                                dc.DrawEllipse(&body, &self.dev.text_brush, 1.4, None);
                            }
                            dc.DrawRoundedRectangle(&rrc, &self.dev.accent_brush, 1.15, None);
                        } else {
                            if ract || rhov {
                                dc.FillRoundedRectangle(&rrc, &self.dev.pill_active_brush);
                            }
                            if rprs {
                                self.draw_control_feedback(
                                    &rrc,
                                    super::ControlFeedbackState { hovered: true, pressed: true, disabled: false, focused: ract },
                                );
                            }
                            // r151 #10: Crisp Direct2D vector icons (Folder, TaskMgr, Settings, Power)
                            let mk_pt = |x: f32, y: f32| { let mut p = D2D1_ELLIPSE::default().point; p.X = x; p.Y = y; p };
                            let icx = (rrc.rect.left + rrc.rect.right) * 0.5;
                            let icy = (rrc.rect.top + rrc.rect.bottom) * 0.5;
                            let br = if ract || rhov { &self.dev.text_brush } else { &self.dev.muted_brush };
                            match ri {
                                1 => {
                                    // Crisp vector Folder icon
                                    let body = D2D1_ROUNDED_RECT {
                                        rect: D2D_RECT_F { left: icx - 7.5, top: icy - 4.0, right: icx + 7.5, bottom: icy + 6.0 },
                                        radiusX: 2.0,
                                        radiusY: 2.0,
                                    };
                                    dc.DrawRoundedRectangle(&body, br, 1.4, None);
                                    dc.DrawLine(
                                        mk_pt(icx - 7.0, icy - 4.0  ),
                                        mk_pt(icx - 5.0, icy - 6.5  ),
                                        br, 1.4, None,
                                    );
                                    dc.DrawLine(
                                        mk_pt(icx - 5.0, icy - 6.5  ),
                                        mk_pt(icx - 0.5, icy - 6.5  ),
                                        br, 1.4, None,
                                    );
                                    dc.DrawLine(
                                        mk_pt(icx - 0.5, icy - 6.5  ),
                                        mk_pt(icx + 1.5, icy - 4.0  ),
                                        br, 1.4, None,
                                    );
                                }
                                2 => {
                                    // Crisp vector Task Manager activity pulse icon
                                    let frame = D2D1_ROUNDED_RECT {
                                        rect: D2D_RECT_F { left: icx - 7.5, top: icy - 6.0, right: icx + 7.5, bottom: icy + 6.0 },
                                        radiusX: 2.0,
                                        radiusY: 2.0,
                                    };
                                    dc.DrawRoundedRectangle(&frame, br, 1.35, None);
                                    let pts = [
                                        (icx - 5.5, icy + 1.0),
                                        (icx - 2.5, icy + 1.0),
                                        (icx - 0.8, icy - 3.5),
                                        (icx + 1.4, icy + 3.2),
                                        (icx + 3.0, icy + 0.5),
                                        (icx + 5.5, icy + 0.5),
                                    ];
                                    for seg in pts.windows(2) {
                                        dc.DrawLine(
                                            mk_pt(seg[0].0, seg[0].1  ),
                                            mk_pt(seg[1].0, seg[1].1  ),
                                            br, 1.35, None,
                                        );
                                    }
                                }
                                3 => {
                                    // Crisp vector Settings Gear icon (outer ring + center hub + 6 ticks)
                                    let outer_e = D2D1_ELLIPSE {
                                        point: mk_pt(icx, icy  ),
                                        radiusX: 5.5,
                                        radiusY: 5.5,
                                    };
                                    let inner_e = D2D1_ELLIPSE {
                                        point: mk_pt(icx, icy  ),
                                        radiusX: 2.2,
                                        radiusY: 2.2,
                                    };
                                    dc.DrawEllipse(&outer_e, br, 1.4, None);
                                    dc.DrawEllipse(&inner_e, br, 1.3, None);
                                    for k in 0..6 {
                                        let ang = (k as f32) * std::f32::consts::FRAC_PI_3;
                                        let (ca, sa) = (ang.cos(), ang.sin());
                                        dc.DrawLine(
                                            mk_pt(icx + ca * 5.6, icy + sa * 5.6  ),
                                            mk_pt(icx + ca * 7.8, icy + sa * 7.8  ),
                                            br, 1.6, None,
                                        );
                                    }
                                }
                                _ => {
                                    // Crisp vector Power icon (ring + top vertical stem)
                                    let ring = D2D1_ELLIPSE {
                                        point: mk_pt(icx, icy + 0.8  ),
                                        radiusX: 5.8,
                                        radiusY: 5.8,
                                    };
                                    dc.DrawEllipse(&ring, br, 1.45, None);
                                    dc.DrawLine(
                                        mk_pt(icx, icy - 7.5  ),
                                        mk_pt(icx, icy - 0.5  ),
                                        br, 1.7, None,
                                    );
                                }
                            }
                        }
                        self.draw_reveal_highlight(&rrc, cursor_dip, 96.0, 0.14, 0.56);
                    }

                    // 1. Top Search Box
                    let sr = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: ox + SM2_LEFT_X_DIP,
                            top: oy + SM2_PAD_DIP,
                            right: ox + pw - SM2_PAD_DIP,
                            bottom: oy + SM2_PAD_DIP + SM2_SEARCH_H_DIP,
                        },
                        radiusX: 10.0,
                        radiusY: 10.0,
                    };
                    dc.FillRoundedRectangle(&sr, &self.dev.pill_bg_brush);
                    dc.DrawRoundedRectangle(
                        &sr,
                        if !query.is_empty() { &self.dev.accent_brush } else { &self.dev.border_brush },
                        if !query.is_empty() { 1.4 } else { 1.0 },
                        None,
                    );
                    let search_display = if query.is_empty() {
                        "搜索应用、全拼 / 首字母（如 shezhi、rwglq）...".to_string()
                    } else if let Some(hint) = autocomplete_hint {
                        format!("{query}    →  {hint}")
                    } else {
                        query.to_string()
                    };
                    let search_u16: Vec<u16> = search_display.encode_utf16().collect();
                    dc.DrawText(
                        &search_u16,
                        &self.typo.title_format,
                        &D2D_RECT_F {
                            left: sr.rect.left + 14.0,
                            top: sr.rect.top + 8.0,
                            right: sr.rect.right - 14.0,
                            bottom: sr.rect.bottom - 6.0,
                        },
                        if query.is_empty() { &self.dev.muted_brush } else { &self.dev.text_brush },
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );

                    // 2. Smart Clipboard Quick-Execute Bar (compact 1-line strip with staggered slide-down reveal)
                    let clip_top_base = oy + SM2_PAD_DIP + SM2_SEARCH_H_DIP + 8.0;
                    let clip_t = ((p - 0.16) / 0.84).clamp(0.0, 1.0);
                    let clip_ease = 1.0 - (1.0 - clip_t).powi(3);
                    let clip_top = clip_top_base - (1.0 - clip_ease) * 10.0;
                    let has_clip = clip.is_some();
                    if let Some(c) = clip {
                        dc.PushAxisAlignedClip(
                            &D2D_RECT_F {
                                left: ox + SM2_LEFT_X_DIP - 1.0,
                                top: sr.rect.bottom + 2.0,
                                right: ox + pw - SM2_PAD_DIP + 1.0,
                                bottom: clip_top_base + SM2_CLIP_H_DIP + 2.0,
                            },
                            D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                        );
                        let cr = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: ox + SM2_LEFT_X_DIP,
                                top: clip_top,
                                right: ox + pw - SM2_PAD_DIP,
                                bottom: clip_top + SM2_CLIP_H_DIP,
                            },
                            radiusX: 8.0,
                            radiusY: 8.0,
                        };
                        dc.FillRoundedRectangle(&cr, &self.dev.pill_bg_brush);
                        let badge_u16: Vec<u16> = format!("📋 {}", c.badge).encode_utf16().collect();
                        dc.DrawText(
                            &badge_u16,
                            &self.typo.meta_format,
                            &D2D_RECT_F {
                                left: cr.rect.left + 10.0,
                                top: clip_top + 7.0,
                                right: cr.rect.left + 94.0,
                                bottom: clip_top + SM2_CLIP_H_DIP - 4.0,
                            },
                            &self.dev.accent_brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                        let btn_w = 72.0f32;
                        let gap = 6.0f32;
                        let actions_w = (c.actions.len() as f32) * (btn_w + gap);
                        let prev_u16: Vec<u16> = c.preview.encode_utf16().collect();
                        dc.DrawText(
                            &prev_u16,
                            &self.typo.title_format,
                            &D2D_RECT_F {
                                left: cr.rect.left + 96.0,
                                top: clip_top + 7.0,
                                right: (cr.rect.right - actions_w - 12.0).max(cr.rect.left + 120.0),
                                bottom: clip_top + SM2_CLIP_H_DIP - 4.0,
                            },
                            &self.dev.text_brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                        let mut rx = cr.rect.right - 6.0;
                        for (i, act_lbl) in c.actions.iter().enumerate().rev() {
                            let bl = rx - btn_w;
                            let br = D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F { left: bl, top: clip_top + 4.0, right: rx, bottom: clip_top + SM2_CLIP_H_DIP - 4.0 },
                                radiusX: 6.0,
                                radiusY: 6.0,
                            };
                            let hov = hovered_hit == StartMenu2Hit::ClipboardAction(i);
                            let prs = hov && super::shell_pointer_pressed();
                            let dy = if prs { 1.0 } else { 0.0 };
                            dc.FillRoundedRectangle(&br, if hov { &self.dev.accent_brush } else { &self.dev.pill_active_brush });
                            if prs {
                                self.draw_control_feedback(
                                    &br,
                                    super::ControlFeedbackState { hovered: true, pressed: true, disabled: false, focused: false },
                                );
                            }
                            let au16: Vec<u16> = act_lbl.encode_utf16().collect();
                            let a_rc = D2D_RECT_F { left: br.rect.left, top: br.rect.top + dy, right: br.rect.right, bottom: br.rect.bottom + dy };
                            dc.DrawText(
                                &au16,
                                &self.typo.dock_format,
                                &a_rc,
                                &self.dev.text_brush,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                            rx = bl - gap;
                        }
                        dc.PopAxisAlignedClip();
                    }

                    let body_top = if has_clip {
                        clip_top_base + SM2_CLIP_H_DIP + 10.0
                    } else {
                        oy + SM2_PAD_DIP + SM2_SEARCH_H_DIP + 10.0
                    };
                    let footer_top = oy + ph - 14.0;
                    let body_h = (footer_top - body_top).max(60.0);

                    if !query.is_empty() {
                        // 3a. Unified Typing Search Results
                        let row_h = 44.0f32;
                        for (i, row) in search_rows.iter().take(9).enumerate() {
                            let ry = body_top + (i as f32) * row_h;
                            if ry + row_h > body_top + body_h {
                                break;
                            }
                            let rr = D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F {
                                    left: ox + SM2_LEFT_X_DIP,
                                    top: ry + 2.0,
                                    right: ox + pw - SM2_PAD_DIP,
                                    bottom: ry + row_h - 2.0,
                                },
                                radiusX: 8.0,
                                radiusY: 8.0,
                            };
                            self.draw_reveal_highlight(&rr, cursor_dip, 130.0, 0.12, 0.48);
                            let sr_hov = hovered_hit == StartMenu2Hit::SearchResult(i);
                            if row.is_selected || sr_hov {
                                dc.FillRoundedRectangle(&rr, &self.dev.pill_active_brush);
                                if sr_hov && super::shell_pointer_pressed() {
                                    self.draw_control_feedback(
                                        &rr,
                                        super::ControlFeedbackState { hovered: true, pressed: true, disabled: false, focused: row.is_selected },
                                    );
                                } else {
                                    dc.DrawRoundedRectangle(&rr, &self.dev.accent_brush, 1.0, None);
                                }
                            }
                            let bu16: Vec<u16> = row.badge.encode_utf16().collect();
                            dc.DrawText(
                                &bu16,
                                &self.typo.meta_format,
                                &D2D_RECT_F { left: rr.rect.left + 12.0, top: ry + 11.0, right: rr.rect.left + 68.0, bottom: ry + row_h - 6.0 },
                                &self.dev.accent_brush,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                            let tu16: Vec<u16> = row.title.encode_utf16().collect();
                            dc.DrawText(
                                &tu16,
                                &self.typo.title_format,
                                &D2D_RECT_F { left: rr.rect.left + 72.0, top: ry + 10.0, right: rr.rect.right - 140.0, bottom: ry + row_h - 6.0 },
                                &self.dev.text_brush,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                            let su16: Vec<u16> = row.subtitle.encode_utf16().collect();
                            dc.DrawText(
                                &su16,
                                &self.typo.meta_format,
                                &D2D_RECT_F { left: rr.rect.right - 136.0, top: ry + 11.0, right: rr.rect.right - 10.0, bottom: ry + row_h - 6.0 },
                                &self.dev.muted_brush,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                    } else {
                        // 3b. Dual-Column Silent Mode: Left (A-Z List <-> 4-Col Jump Matrix) | Right (Pinned Tiles / Luma Files)
                        let left_x = ox + SM2_LEFT_X_DIP;
                        let left_w = SM2_LEFT_W_DIP * sc;
                        let left_clip = D2D_RECT_F {
                            left: left_x,
                            top: body_top,
                            right: left_x + left_w,
                            bottom: body_top + body_h,
                        };
                        dc.PushAxisAlignedClip(&left_clip, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);

                        let gt = letter_grid_t.clamp(0.0, 1.0);
                        let list_alpha = (1.0 - gt * 1.35).clamp(0.0, 1.0);
                        let allow_list_reveal = cursor_dip.is_some() && list_alpha > 0.5;
                        // Left Mode A: Virtualized O(log N) Scrollable Win10/11 A-Z App List (zero per-row heap/brush allocs)
                        if list_alpha > 0.02 && !alpha_rows.is_empty() {
                            self.dev.text_brush.SetOpacity(list_alpha);
                            self.dev.accent_brush.SetOpacity(list_alpha);
                            self.dev.muted_brush.SetOpacity(list_alpha);
                            let fallback_prefix;
                            let prefix: &[f32] = if alpha_prefix_y.len() == alpha_rows.len() + 1 {
                                alpha_prefix_y
                            } else {
                                fallback_prefix = compute_sm2_alpha_prefix_heights(alpha_rows);
                                &fallback_prefix
                            };
                            let first_idx = prefix.partition_point(|&off| off < scroll_y_dip).saturating_sub(1);
                            let mut u16_stack = [0u16; 128];
                            let f_glyph: [u16; 2] = [0xD83D, 0xDCC1]; // "📁"
                            let chev_open: [u16; 1] = ['▾' as u16];
                            let chev_closed: [u16; 1] = ['▸' as u16];
                            for i in first_idx..alpha_rows.len() {
                                let row = &alpha_rows[i];
                                let cy = body_top + prefix[i] - scroll_y_dip;
                                if cy > body_top + body_h {
                                    break;
                                }
                                let row_t = if row.indented { row.expand_t.clamp(0.0, 1.0) } else { 1.0 };
                                let rh = sm2_alpha_row_height_dip(row);
                                if rh <= 0.5 || cy + rh < body_top {
                                    continue;
                                }
                                let mut n_u16 = 0usize;
                                for u in row.label.encode_utf16() {
                                    if n_u16 < u16_stack.len() {
                                        u16_stack[n_u16] = u;
                                        n_u16 += 1;
                                    } else {
                                        break;
                                    }
                                }
                                if row.is_header {
                                    let hr = D2D1_ROUNDED_RECT {
                                        rect: D2D_RECT_F { left: left_x + 2.0, top: cy + 2.0, right: left_x + left_w - 6.0, bottom: cy + rh - 2.0 },
                                        radiusX: 6.0,
                                        radiusY: 6.0,
                                    };
                                    if hovered_hit == StartMenu2Hit::AlphaHeader(i) && list_alpha > 0.5 {
                                        self.draw_control_feedback(
                                            &hr,
                                            super::ControlFeedbackState {
                                                hovered: true,
                                                pressed: super::shell_pointer_pressed(),
                                                disabled: false,
                                                focused: false,
                                            },
                                        );
                                    }
                                    if allow_list_reveal && cursor_dip.is_some_and(|(_, my)| (my - (cy + rh * 0.5)).abs() < 96.0) {
                                        self.draw_reveal_highlight(&hr, cursor_dip, 92.0, 0.06 * list_alpha, 0.28 * list_alpha);
                                    }
                                    dc.DrawText(
                                        &u16_stack[..n_u16],
                                        &self.typo.title_format,
                                        &D2D_RECT_F { left: left_x + 10.0, top: cy + 3.0, right: left_x + left_w - 6.0, bottom: cy + rh - 1.0 },
                                        &self.dev.accent_brush,
                                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                        DWRITE_MEASURING_MODE_NATURAL,
                                    );
                                } else if row.is_folder {
                                    let rr = D2D1_ROUNDED_RECT {
                                        rect: D2D_RECT_F { left: left_x + 2.0, top: cy + 1.5, right: left_x + left_w - 6.0, bottom: cy + rh - 1.5 },
                                        radiusX: 7.0,
                                        radiusY: 7.0,
                                    };
                                    let f_hov = list_alpha > 0.5 && hovered_hit == StartMenu2Hit::AlphaFolder(i);
                                    let f_prs = f_hov && super::shell_pointer_pressed();
                                    let f_dy = if f_prs { 1.0 } else { 0.0 };
                                    if list_alpha > 0.5 {
                                        if f_hov {
                                            self.draw_control_feedback(
                                                &rr,
                                                super::ControlFeedbackState {
                                                    hovered: true,
                                                    pressed: f_prs,
                                                    disabled: false,
                                                    focused: false,
                                                },
                                            );
                                        } else if row.folder_expanded {
                                            dc.FillRoundedRectangle(&rr, &self.dev.pill_bg_brush);
                                        }
                                    }
                                    if allow_list_reveal && cursor_dip.is_some_and(|(_, my)| (my - (cy + rh * 0.5)).abs() < 96.0) {
                                        self.draw_reveal_highlight(&rr, cursor_dip, 96.0, 0.08 * list_alpha, 0.36 * list_alpha);
                                    }
                                    dc.DrawText(
                                        &f_glyph,
                                        &self.typo.dock_format,
                                        &D2D_RECT_F { left: left_x + 8.0, top: cy + 5.0 + f_dy, right: left_x + 30.0, bottom: cy + rh - 3.0 + f_dy },
                                        &self.dev.text_brush,
                                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                        DWRITE_MEASURING_MODE_NATURAL,
                                    );
                                    dc.DrawText(
                                        &u16_stack[..n_u16],
                                        &self.typo.title_format,
                                        &D2D_RECT_F { left: left_x + 36.0, top: cy + 6.0 + f_dy, right: left_x + left_w - 28.0, bottom: cy + rh - 4.0 + f_dy },
                                        &self.dev.text_brush,
                                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                        DWRITE_MEASURING_MODE_NATURAL,
                                    );
                                    let chev = if row.folder_expanded { &chev_open[..] } else { &chev_closed[..] };
                                    dc.DrawText(
                                        chev,
                                        &self.typo.dock_format,
                                        &D2D_RECT_F { left: left_x + left_w - 26.0, top: cy + 5.0, right: left_x + left_w - 8.0, bottom: cy + rh - 4.0 },
                                        &self.dev.muted_brush,
                                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                        DWRITE_MEASURING_MODE_NATURAL,
                                    );
                                } else {
                                    let indent = if row.indented { 16.0f32 } else { 0.0f32 };
                                    let rr = D2D1_ROUNDED_RECT {
                                        rect: D2D_RECT_F { left: left_x + 2.0 + indent, top: cy + 1.5, right: left_x + left_w - 6.0, bottom: cy + rh - 1.5 },
                                        radiusX: 7.0,
                                        radiusY: 7.0,
                                    };
                                    if hovered_hit == StartMenu2Hit::AlphaApp(i) && list_alpha > 0.5 {
                                        self.draw_control_feedback(
                                            &rr,
                                            super::ControlFeedbackState {
                                                hovered: true,
                                                pressed: super::shell_pointer_pressed(),
                                                disabled: false,
                                                focused: false,
                                            },
                                        );
                                    }
                                    if allow_list_reveal && cursor_dip.is_some_and(|(_, my)| (my - (cy + rh * 0.5)).abs() < 96.0) {
                                        self.draw_reveal_highlight(&rr, cursor_dip, 96.0, 0.075 * list_alpha, 0.34 * list_alpha);
                                    }
                                    if row.indented {
                                        dc.FillRectangle(
                                            &D2D_RECT_F { left: left_x + 12.0, top: cy + 2.0, right: left_x + 13.0, bottom: cy + rh - 2.0 },
                                            &self.dev.border_brush,
                                        );
                                    }
                                    let icon_dst = D2D_RECT_F {
                                        left: left_x + 10.0 + indent,
                                        top: cy + 6.0,
                                        right: left_x + 30.0 + indent,
                                        bottom: cy + 26.0,
                                    };
                                    let eff_alpha = list_alpha * row_t;
                                    if !self.draw_cached_icon(row.icon_key, &icon_dst, eff_alpha) {
                                        let b = D2D1_ROUNDED_RECT { rect: icon_dst, radiusX: 5.0, radiusY: 5.0 };
                                        dc.FillRoundedRectangle(&b, &self.dev.pill_bg_brush);
                                    }
                                    if row_t < 0.99 {
                                        self.dev.text_brush.SetOpacity(eff_alpha);
                                    }
                                    dc.DrawText(
                                        &u16_stack[..n_u16],
                                        &self.typo.title_format,
                                        &D2D_RECT_F { left: left_x + 38.0 + indent, top: cy + 6.0, right: left_x + left_w - 10.0, bottom: cy + rh - 4.0 },
                                        &self.dev.text_brush,
                                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                        DWRITE_MEASURING_MODE_NATURAL,
                                    );
                                    if row_t < 0.99 {
                                        self.dev.text_brush.SetOpacity(list_alpha);
                                    }
                                }
                            }
                            self.dev.text_brush.SetOpacity(1.0);
                            self.dev.accent_brush.SetOpacity(1.0);
                            self.dev.muted_brush.SetOpacity(1.0);
                        }
                        // Left Mode B: Win10/11-Style Large Semantic-Zoom Overlay (zero per-frame brush allocs, 1:1 hit parity)
                        if gt > 0.02 {
                            let overlay_ease = 1.0 - (1.0 - gt).powi(3);
                            self.dev.panel_bg_brush.SetOpacity(0.84 * overlay_ease);
                            let scrim_rr = D2D1_ROUNDED_RECT {
                                rect: left_clip,
                                radiusX: 10.0,
                                radiusY: 10.0,
                            };
                            dc.FillRoundedRectangle(&scrim_rr, &self.dev.panel_bg_brush);
                            self.dev.panel_bg_brush.SetOpacity(1.0);

                            let cells = compute_sm2_jump_grid_scaled_rects_dip(left_x, body_top, left_w, body_h, gt);
                            let allow_grid_reveal = matches!(hovered_hit, StartMenu2Hit::AlphaJumpCell(_));
                            for (i, &(sl, st, sr, sb)) in cells.iter().enumerate() {
                                let active = alpha_mask[i];
                                let hov = active && hovered_hit == StartMenu2Hit::AlphaJumpCell(i);
                                let cr = D2D1_ROUNDED_RECT {
                                    rect: D2D_RECT_F { left: sl + 3.0, top: st + 2.5, right: sr - 3.0, bottom: sb - 2.5 },
                                    radiusX: 8.0,
                                    radiusY: 8.0,
                                };
                                if active {
                                    if hov {
                                        dc.FillRoundedRectangle(&cr, &self.dev.pill_active_brush);
                                        if super::shell_pointer_pressed() {
                                            self.draw_control_feedback(
                                                &cr,
                                                super::ControlFeedbackState { hovered: true, pressed: true, disabled: false, focused: false },
                                            );
                                        } else {
                                            dc.DrawRoundedRectangle(&cr, &self.dev.accent_brush, 1.25, None);
                                        }
                                    }
                                    if allow_grid_reveal && cursor_dip.is_some_and(|(mx, my)| (mx - (sl + sr) * 0.5).abs() < 110.0 && (my - (st + sb) * 0.5).abs() < 110.0) {
                                        self.draw_reveal_highlight(&cr, cursor_dip, 108.0, 0.11 * overlay_ease, 0.45 * overlay_ease);
                                    }
                                }
                                let mut u16_buf = [0u16; 4];
                                let mut n_u16 = 0usize;
                                for ch in alpha_slots[i].encode_utf16() {
                                    if n_u16 < u16_buf.len() {
                                        u16_buf[n_u16] = ch;
                                        n_u16 += 1;
                                    }
                                }
                                if hov {
                                    self.dev.accent_brush.SetOpacity(0.98 * overlay_ease);
                                    dc.DrawText(
                                        &u16_buf[..n_u16],
                                        &self.typo.jump_letter_format,
                                        &D2D_RECT_F { left: sl, top: st, right: sr, bottom: sb },
                                        &self.dev.accent_brush,
                                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                        DWRITE_MEASURING_MODE_NATURAL,
                                    );
                                    self.dev.accent_brush.SetOpacity(1.0);
                                } else {
                                    self.dev.text_brush.SetOpacity((if active { 0.98 } else { 0.20 }) * overlay_ease);
                                    dc.DrawText(
                                        &u16_buf[..n_u16],
                                        &self.typo.jump_letter_format,
                                        &D2D_RECT_F { left: sl, top: st, right: sr, bottom: sb },
                                        &self.dev.text_brush,
                                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                        DWRITE_MEASURING_MODE_NATURAL,
                                    );
                                }
                            }
                            self.dev.text_brush.SetOpacity(1.0);
                        }
                        dc.PopAxisAlignedClip();

                        // Subtle vertical divider between Left A-Z column and Right Tiles pane
                        let div_x = left_x + left_w + SM2_COL_GAP_DIP * 0.5;
                        dc.FillRectangle(
                            &D2D_RECT_F { left: div_x, top: body_top + 4.0, right: div_x + 1.0, bottom: body_top + body_h - 4.0 },
                            &self.dev.border_brush,
                        );

                        // Right Column: Header Tabs + Pinned Tiles (or Reserved Files Hook)
                        let right_x = left_x + left_w + SM2_COL_GAP_DIP;
                        let right_w = (ox + pw - SM2_PAD_DIP - right_x).max(120.0);
                        let tt_clamped = tab_t.clamp(0.0, 1.0);
                        let tabs = [("常用磁贴", 96.0f32), ("📁 文件", 112.0f32)];
                        let pill_l = right_x + tt_clamped * (96.0 + 8.0);
                        let pill_w = 96.0 + (112.0 - 96.0) * tt_clamped;
                        let active_pill = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: pill_l, top: body_top + 2.0, right: pill_l + pill_w, bottom: body_top + SM2_RIGHT_HDR_H_DIP - 2.0 },
                            radiusX: 8.0,
                            radiusY: 8.0,
                        };
                        dc.FillRoundedRectangle(&active_pill, &self.dev.pill_active_brush);
                        dc.DrawRoundedRectangle(&active_pill, &self.dev.accent_brush, 1.0, None);
                        let mut tx = right_x;
                        for (ti, (tlbl, tw)) in tabs.iter().enumerate() {
                            let tr = D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F { left: tx, top: body_top + 2.0, right: tx + tw, bottom: body_top + SM2_RIGHT_HDR_H_DIP - 2.0 },
                                radiusX: 8.0,
                                radiusY: 8.0,
                            };
                            let active = right_tab == ti;
                            let rt_hov = hovered_hit == StartMenu2Hit::RightTab(ti);
                            if rt_hov {
                                self.draw_control_feedback(
                                    &tr,
                                    super::ControlFeedbackState {
                                        hovered: true,
                                        pressed: super::shell_pointer_pressed(),
                                        disabled: false,
                                        focused: active,
                                    },
                                );
                            }
                            self.draw_reveal_highlight(&tr, cursor_dip, 96.0, 0.12, 0.48);
                            let tu16: Vec<u16> = tlbl.encode_utf16().collect();
                            dc.DrawText(
                                &tu16,
                                &self.typo.dock_format,
                                &tr.rect,
                                if active { &self.dev.text_brush } else { &self.dev.muted_brush },
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                            tx += tw + 8.0;
                        }

                        let tile_top = body_top + SM2_RIGHT_HDR_H_DIP + 8.0;
                        dc.PushAxisAlignedClip(
                            &D2D_RECT_F { left: right_x - 2.0, top: tile_top - 4.0, right: right_x + right_w + 2.0, bottom: body_top + body_h + 2.0 },
                            D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                        );
                        if tt_clamped < 0.99 {
                            let tab_slide_x = -tt_clamped * (right_w + 18.0);
                            let rects = compute_sm2_tile_rects_dip(tiles, right_x + tab_slide_x, tile_top, right_w);
                            for (i, (tile, &(tl0, tt0, tr0, tb0))) in tiles.iter().zip(rects.iter()).enumerate() {
                                if tb0 > body_top + body_h {
                                    break;
                                }
                                // Staggered spring unfold for Pinned Tiles (scale 0.86 -> 1.0 + 10 DIP glide)
                                let delay = ((i as f32) * 0.045).min(0.28);
                                let tp = ((p - delay) / (1.0 - delay).max(0.2)).clamp(0.0, 1.0);
                                let te = 1.0 - (1.0 - tp).powi(3);
                                let tile_sc = 0.86 + 0.14 * te;
                                let glide_y = (1.0 - te) * 10.0;
                                let mcx = (tl0 + tr0) * 0.5;
                                let mcy = (tt0 + tb0) * 0.5 + glide_y;
                                let hw = (tr0 - tl0) * 0.5 * tile_sc;
                                let hh = (tb0 - tt0) * 0.5 * tile_sc;
                                let tl = mcx - hw;
                                let tr = mcx + hw;
                                let tt = mcy - hh;
                                let tb = mcy + hh;

                                let hov = tile.is_hovered || hovered_hit == StartMenu2Hit::PinnedTile(i);
                                let prs = hov && super::shell_pointer_pressed();
                                let lift = if prs { -1.0 } else if hov { 2.0 } else { 0.0 };
                                let card = D2D1_ROUNDED_RECT {
                                    rect: D2D_RECT_F { left: tl, top: tt - lift, right: tr, bottom: tb - lift },
                                    radiusX: 12.0,
                                    radiusY: 12.0,
                                };
                                dc.FillRoundedRectangle(
                                    &card,
                                    if hov { &self.dev.pill_active_brush } else { &self.dev.pill_bg_brush },
                                );
                                if prs {
                                    self.draw_control_feedback(
                                        &card,
                                        super::ControlFeedbackState { hovered: true, pressed: true, disabled: false, focused: false },
                                    );
                                } else {
                                    dc.DrawRoundedRectangle(
                                        &card,
                                        if hov { &self.dev.accent_brush } else { &self.dev.border_brush },
                                        if hov { 1.3 } else { 0.9 },
                                        None,
                                    );
                                }
                                // Full Fluent Reveal glow across ALL Pinned Tiles
                                self.draw_reveal_highlight(&card, cursor_dip, 150.0, 0.14, 0.62);
                                if tile.is_wide {
                                    let icon_dst = D2D_RECT_F {
                                        left: tl + 14.0,
                                        top: tt - lift + 26.0,
                                        right: tl + 46.0,
                                        bottom: tt - lift + 58.0,
                                    };
                                    if !self.draw_cached_icon(tile.icon_key, &icon_dst, te) {
                                        let b = D2D1_ROUNDED_RECT { rect: icon_dst, radiusX: 7.0, radiusY: 7.0 };
                                        dc.FillRoundedRectangle(&b, &self.dev.pill_hover_brush);
                                    }
                                    let tu16: Vec<u16> = tile.title.encode_utf16().collect();
                                    dc.DrawText(
                                        &tu16,
                                        &self.typo.title_format,
                                        &D2D_RECT_F { left: tl + 56.0, top: tt - lift + 20.0, right: tr - 10.0, bottom: tt - lift + 44.0 },
                                        &self.dev.text_brush,
                                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                        DWRITE_MEASURING_MODE_NATURAL,
                                    );
                                    let su16: Vec<u16> = tile.subtitle.encode_utf16().collect();
                                    dc.DrawText(
                                        &su16,
                                        &self.typo.title_format,
                                        &D2D_RECT_F { left: tl + 56.0, top: tt - lift + 46.0, right: tr - 10.0, bottom: tb - lift - 8.0 },
                                        &self.dev.muted_brush,
                                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                        DWRITE_MEASURING_MODE_NATURAL,
                                    );
                                } else {
                                    let cx = (tl + tr) * 0.5;
                                    let icon_dst = D2D_RECT_F {
                                        left: cx - 16.0,
                                        top: tt - lift + 14.0,
                                        right: cx + 16.0,
                                        bottom: tt - lift + 46.0,
                                    };
                                    if !self.draw_cached_icon(tile.icon_key, &icon_dst, te) {
                                        let b = D2D1_ROUNDED_RECT { rect: icon_dst, radiusX: 7.0, radiusY: 7.0 };
                                        dc.FillRoundedRectangle(&b, &self.dev.pill_hover_brush);
                                    }
                                    let tu16: Vec<u16> = tile.title.encode_utf16().collect();
                                    dc.DrawText(
                                        &tu16,
                                        &self.typo.dock_format,
                                        &D2D_RECT_F { left: tl + 4.0, top: tt - lift + 52.0, right: tr - 4.0, bottom: tb - lift - 6.0 },
                                        &self.dev.text_brush,
                                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                        DWRITE_MEASURING_MODE_NATURAL,
                                    );
                                }
                            }
                        }
                        if tt_clamped > 0.01 {
                            // Stage K r152: Embedded Luma Files quick-access & local-drive grid sliding smoothly side-by-side
                            let tab_slide_x = (1.0 - tt_clamped) * (right_w + 18.0);
                            let f_rects = compute_sm2_file_shortcut_rects_dip(file_shortcuts.len(), right_x + tab_slide_x, tile_top, right_w);
                            for (i, (sc_item, &(fl, ft, fr, fb))) in file_shortcuts.iter().zip(f_rects.iter()).enumerate() {
                                if fb > body_top + body_h {
                                    break;
                                }
                                let fhov = hovered_hit == StartMenu2Hit::FileShortcut(i);
                                let fprs = fhov && super::shell_pointer_pressed();
                                let card = D2D1_ROUNDED_RECT {
                                    rect: D2D_RECT_F { left: fl, top: ft, right: fr, bottom: fb },
                                    radiusX: 10.0,
                                    radiusY: 10.0,
                                };
                                dc.FillRoundedRectangle(
                                    &card,
                                    if fhov { &self.dev.pill_active_brush } else { &self.dev.pill_bg_brush },
                                );
                                if fprs {
                                    self.draw_control_feedback(
                                        &card,
                                        super::ControlFeedbackState { hovered: true, pressed: true, disabled: false, focused: false },
                                    );
                                } else {
                                    dc.DrawRoundedRectangle(
                                        &card,
                                        if fhov { &self.dev.accent_brush } else { &self.dev.border_brush },
                                        if fhov { 1.2 } else { 0.85 },
                                        None,
                                    );
                                }
                                self.draw_reveal_highlight(&card, cursor_dip, 136.0, 0.14, 0.58);
                                let gu16: Vec<u16> = sc_item.glyph.encode_utf16().collect();
                                dc.DrawText(
                                    &gu16,
                                    &self.typo.title_format,
                                    &D2D_RECT_F { left: fl + 10.0, top: ft + 11.0, right: fl + 38.0, bottom: fb - 11.0 },
                                    &self.dev.accent_brush,
                                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                    DWRITE_MEASURING_MODE_NATURAL,
                                );
                                let tu16: Vec<u16> = sc_item.title.encode_utf16().collect();
                                dc.DrawText(
                                    &tu16,
                                    &self.typo.title_format,
                                    &D2D_RECT_F { left: fl + 40.0, top: ft + 7.0, right: fr - 8.0, bottom: ft + 28.0 },
                                    &self.dev.text_brush,
                                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                    DWRITE_MEASURING_MODE_NATURAL,
                                );
                                let su16: Vec<u16> = sc_item.subtitle.encode_utf16().collect();
                                dc.DrawText(
                                    &su16,
                                    &self.typo.meta_format,
                                    &D2D_RECT_F { left: fl + 40.0, top: ft + 28.0, right: fr - 8.0, bottom: fb - 6.0 },
                                    &self.dev.muted_brush,
                                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                    DWRITE_MEASURING_MODE_NATURAL,
                                );
                            }
                        }
                        dc.PopAxisAlignedClip();
                    }

                    // 4. Centered Animated Power & Session Dialog with dimmed scrim & solid opaque backdrop
                    let pt = power_menu_t.clamp(0.0, 1.0);
                    if pt > 0.02 {
                        let pe = 1.0 - (1.0 - pt).powi(3);
                        if let Ok(scrim) = dc.CreateSolidColorBrush(
                            &D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.44 * pe },
                            None,
                        ) {
                            dc.FillRoundedRectangle(&panel, &scrim);
                        }
                        let ((ml, mt, mr, mb), prows) = compute_sm2_power_menu_dip();
                        let dcx = ox + (ml + mr) * 0.5;
                        let dcy = oy + (mt + mb) * 0.5 + (1.0 - pe) * 14.0;
                        let sc_p = 0.90 + 0.10 * pe;
                        let hw = (mr - ml) * 0.5 * sc_p;
                        let hh = (mb - mt) * 0.5 * sc_p;
                        let pop = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left: dcx - hw, top: dcy - hh, right: dcx + hw, bottom: dcy + hh },
                            radiusX: 13.0,
                            radiusY: 13.0,
                        };
                        if let Ok(solid_bg) = dc.CreateSolidColorBrush(
                            &if self.light_theme.get() {
                                D2D1_COLOR_F { r: 0.96, g: 0.97, b: 0.99, a: 0.985 * pe }
                            } else {
                                D2D1_COLOR_F { r: 0.10, g: 0.115, b: 0.15, a: 0.985 * pe }
                            },
                            None,
                        ) {
                            dc.FillRoundedRectangle(&pop, &solid_bg);
                        }
                        dc.DrawRoundedRectangle(&pop, &self.dev.border_brush, 1.1, None);
                        if pe > 0.35 {
                            let dy_p = (1.0 - pe) * 14.0;
                            let hdr_u16: Vec<u16> = "电源与会话选项".encode_utf16().collect();
                            dc.DrawText(
                                &hdr_u16,
                                &self.typo.dock_format,
                                &D2D_RECT_F { left: ox + ml + 10.0, top: oy + mt + 8.0 + dy_p, right: ox + mr - 10.0, bottom: oy + mt + 30.0 + dy_p },
                                &self.dev.muted_brush,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                            let plabels = [
                                "睡眠",
                                "锁定",
                                if pending_power_confirm == Some(2) { "再次点击确认重启" } else { "重启" },
                                if pending_power_confirm == Some(3) { "再次点击确认关机" } else { "关机" },
                                "重启资源管理器",
                                if pending_power_confirm == Some(5) { "再次点击安全退出" } else { "安全退出壳层" },
                            ];
                            for (pi, &(rl, rt, rr, rb)) in prows.iter().enumerate() {
                                let rrc = D2D1_ROUNDED_RECT {
                                    rect: D2D_RECT_F { left: ox + rl, top: oy + rt + dy_p, right: ox + rr, bottom: oy + rb + dy_p },
                                    radiusX: 8.0,
                                    radiusY: 8.0,
                                };
                                let phov = hovered_hit == StartMenu2Hit::PowerAction(pi);
                                let armed = pending_power_confirm == Some(pi);
                                if armed {
                                    dc.FillRoundedRectangle(&rrc, &self.dev.pill_active_brush);
                                    dc.DrawRoundedRectangle(&rrc, &self.dev.accent_brush, 1.15, None);
                                } else if phov {
                                    dc.FillRoundedRectangle(&rrc, &self.dev.pill_active_brush);
                                }
                                self.draw_reveal_highlight(&rrc, cursor_dip, 110.0, 0.14, 0.56);
                                let pu16: Vec<u16> = plabels[pi].encode_utf16().collect();
                                dc.DrawText(
                                    &pu16,
                                    &self.typo.dock_format,
                                    &rrc.rect,
                                    if armed { &self.dev.accent_brush } else { &self.dev.text_brush },
                                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                    DWRITE_MEASURING_MODE_NATURAL,
                                );
                            }
                        }
                    }

                    dc.PopAxisAlignedClip();
                }
                dc.PopAxisAlignedClip();

                dc.EndDraw(None, None).map_err(|e| GpuError::HResult(e.code().0 as u32))?;
                dc.SetTarget(None);
                let hr = surface.swap_chain.Present(0, DXGI_PRESENT(0));
                if hr.is_err() {
                    return Err(self.dev.map_present_error(hr.0));
                }
                self.dev
                    .dcomp_device
                    .Commit()
                    .map_err(|e| self.dev.map_present_error(e.code().0))?;
                Ok(())
            }
        }

        pub fn render_start_menu(
            &self,
            surface: &WindowSurface,
            query: &str,
            active_tab: usize,
            tab_pos_f: f32,
            sel_y_dip: Option<f32>,
            open_progress: f32,
            tab_labels: &[&str; 4],
            rows: &[StartMenuRowVisual],
            total_matches: usize,
            total_apps: usize,
            total_projects: usize,
        ) -> Result<(), GpuError> {
            let scale = 96.0 / surface.dpi.max(96.0);
            let w = surface.width_px as f32 * scale;
            let h = surface.height_px as f32 * scale;
            let is_typing = !query.trim().is_empty();
            let slide_y = (1.0 - open_progress.clamp(0.0, 1.0)) * 10.0;

            let prompt = if query.is_empty() {
                format!(
                    "搜索应用 / 项目 / 系统动作，或直接算术 ({} 应用 · {} 项目)...",
                    total_apps, total_projects
                )
            } else {
                format!("{query}|")
            };
            let prompt_utf16: Vec<u16> = prompt.encode_utf16().collect();

            unsafe {
                let dc = &self.dev.d2d_context;
                dc.SetTarget(&surface.target_bitmap);
                dc.SetDpi(surface.dpi, surface.dpi);
                dc.BeginDraw();
                dc.Clear(Some(&D2D1_COLOR_F {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 0.0,
                }));

                let fold_t = open_progress.clamp(0.0, 1.0);
                let vis_h = (h * fold_t).max(2.0);
                let from_bot = self.open_from_bottom.get();
                let clip_top = if from_bot { (h - vis_h).max(0.0) } else { 0.0 };
                let clip_bot = if from_bot { h } else { vis_h };
                let clip_rc = D2D_RECT_F { left: 0.0, top: clip_top, right: w, bottom: clip_bot };
                dc.PushAxisAlignedClip(&clip_rc, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                // Translucent obsidian dark glass container unfolding from anchor edge
                let outer = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: 0.5,
                        top: if from_bot { (clip_top + 0.5).min((h - 1.5).max(0.5)) } else { 0.5 },
                        right: (w - 0.5).max(1.0),
                        bottom: (clip_bot - 0.5).max(1.5),
                    },
                    radiusX: 12.0,
                    radiusY: 12.0,
                };
                self.draw_glass_panel(&outer, 1.0);

                // Search input box
                let input_box = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: MENU_PAD_X_DIP,
                        top: MENU_SEARCH_TOP_DIP,
                        right: (w - MENU_PAD_X_DIP).max(120.0),
                        bottom: MENU_SEARCH_BOTTOM_DIP,
                    },
                    radiusX: 8.0,
                    radiusY: 8.0,
                };
                dc.FillRoundedRectangle(&input_box, &self.dev.pill_active_brush);
                dc.DrawRoundedRectangle(&input_box, &self.dev.border_brush, 1.0, None);

                let input_text_rc = D2D_RECT_F {
                    left: MENU_PAD_X_DIP + 12.0,
                    top: MENU_SEARCH_TOP_DIP,
                    right: (w - MENU_PAD_X_DIP - 12.0).max(120.0),
                    bottom: MENU_SEARCH_BOTTOM_DIP,
                };
                let prompt_brush = if query.is_empty() {
                    &self.dev.muted_brush
                } else {
                    &self.dev.text_brush
                };
                dc.DrawText(
                    &prompt_utf16,
                    &self.typo.title_format,
                    &input_text_rc,
                    prompt_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );

                // Section Tab Strip (silent mode) OR live search status strip (typing mode)
                let inner_w = (w - MENU_PAD_X_DIP * 2.0).max(1.0);
                if !is_typing {
                    let tab_gap = 8.0;
                    let tab_w = (inner_w - tab_gap * 3.0) / 4.0;
                    for i in 0..4 {
                        let left = MENU_PAD_X_DIP + (i as f32) * (tab_w + tab_gap);
                        let tab_rc = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left,
                                top: MENU_TABS_TOP_DIP + slide_y,
                                right: left + tab_w,
                                bottom: MENU_TABS_BOTTOM_DIP + slide_y,
                            },
                            radiusX: 6.0,
                            radiusY: 6.0,
                        };
                        dc.FillRoundedRectangle(&tab_rc, &self.dev.pill_bg_brush);
                    }
                    let glide_left = MENU_PAD_X_DIP + tab_pos_f.clamp(0.0, 3.0) * (tab_w + tab_gap);
                    let glide_rc = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: glide_left,
                            top: MENU_TABS_TOP_DIP + slide_y,
                            right: glide_left + tab_w,
                            bottom: MENU_TABS_BOTTOM_DIP + slide_y,
                        },
                        radiusX: 6.0,
                        radiusY: 6.0,
                    };
                    dc.FillRoundedRectangle(&glide_rc, &self.dev.pill_active_brush);
                    dc.DrawRoundedRectangle(&glide_rc, &self.dev.accent_brush, 1.2, None);

                    for (i, label) in tab_labels.iter().enumerate() {
                        let left = MENU_PAD_X_DIP + (i as f32) * (tab_w + tab_gap);
                        let right = left + tab_w;
                        let is_act = i == active_tab;
                        let txt: Vec<u16> = label.encode_utf16().collect();
                        let text_rect = D2D_RECT_F {
                            left,
                            top: MENU_TABS_TOP_DIP + slide_y,
                            right,
                            bottom: MENU_TABS_BOTTOM_DIP + slide_y,
                        };
                        dc.DrawText(
                            &txt,
                            &self.typo.dock_format,
                            &text_rect,
                            if is_act {
                                &self.dev.text_brush
                            } else {
                                &self.dev.muted_brush
                            },
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                } else {
                    let status = format!("实时搜索命中 {total_matches} 项 · 回车执行 · Esc 关闭");
                    let status_utf16: Vec<u16> = status.encode_utf16().collect();
                    let status_rc = D2D_RECT_F {
                        left: MENU_PAD_X_DIP + 4.0,
                        top: MENU_TABS_TOP_DIP,
                        right: (w - MENU_PAD_X_DIP).max(120.0),
                        bottom: MENU_TABS_BOTTOM_DIP,
                    };
                    dc.DrawText(
                        &status_utf16,
                        &self.typo.title_format,
                        &status_rc,
                        &self.dev.accent_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }

                for (i, _) in rows.iter().take(MENU_MAX_VISIBLE_ROWS).enumerate() {
                    let top = MENU_ROWS_TOP_DIP + (i as f32) * (MENU_ROW_H_DIP + MENU_ROW_GAP_DIP) + slide_y;
                    let bottom = top + MENU_ROW_H_DIP;
                    if bottom > h - 22.0 {
                        break;
                    }
                    let r = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: MENU_PAD_X_DIP,
                            top,
                            right: (w - MENU_PAD_X_DIP).max(120.0),
                            bottom,
                        },
                        radiusX: 7.0,
                        radiusY: 7.0,
                    };
                    dc.FillRoundedRectangle(&r, &self.dev.pill_bg_brush);
                }

                if let Some(sy_dip) = sel_y_dip {
                    let top = sy_dip + slide_y;
                    let bottom = top + MENU_ROW_H_DIP;
                    if bottom <= h - 18.0 {
                        let sel_r = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: MENU_PAD_X_DIP,
                                top,
                                right: (w - MENU_PAD_X_DIP).max(120.0),
                                bottom,
                            },
                            radiusX: 7.0,
                            radiusY: 7.0,
                        };
                        dc.FillRoundedRectangle(&sel_r, &self.dev.pill_active_brush);
                        let accent = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: MENU_PAD_X_DIP + 4.0,
                                top: top + 9.0,
                                right: MENU_PAD_X_DIP + 7.5,
                                bottom: bottom - 9.0,
                            },
                            radiusX: 1.75,
                            radiusY: 1.75,
                        };
                        dc.FillRoundedRectangle(&accent, &self.dev.accent_brush);
                    }
                }

                for (i, row) in rows.iter().take(MENU_MAX_VISIBLE_ROWS).enumerate() {
                    let top = MENU_ROWS_TOP_DIP + (i as f32) * (MENU_ROW_H_DIP + MENU_ROW_GAP_DIP) + slide_y;
                    let bottom = top + MENU_ROW_H_DIP;
                    if bottom > h - 22.0 {
                        break;
                    }

                    // Category badge pill on left
                    let badge_left = MENU_PAD_X_DIP + 14.0;
                    let badge_right = badge_left + 48.0;
                    let badge_rc = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: badge_left,
                            top: top + 11.0,
                            right: badge_right,
                            bottom: bottom - 11.0,
                        },
                        radiusX: 5.0,
                        radiusY: 5.0,
                    };
                    dc.DrawRoundedRectangle(&badge_rc, &self.dev.accent_brush, 1.0, None);
                    let badge_utf16: Vec<u16> = row.badge.encode_utf16().collect();
                    dc.DrawText(
                        &badge_utf16,
                        &self.typo.dock_format,
                        &badge_rc.rect,
                        &self.dev.accent_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );

                    // Compute right boundary reserved for quick action buttons
                    let action_count = row.action_labels.len();
                    let right_edge = w - MENU_PAD_X_DIP - 8.0;
                    let actions_total_w = if action_count > 0 {
                        (action_count as f32) * MENU_ACTION_BTN_W_DIP
                            + (action_count.saturating_sub(1) as f32) * MENU_ACTION_BTN_GAP_DIP
                            + 10.0
                    } else {
                        0.0
                    };
                    let text_right = (right_edge - actions_total_w).max(badge_right + 40.0);

                    // Title + Subtitle
                    let title_utf16: Vec<u16> = row.title.encode_utf16().collect();
                    let title_rc = D2D_RECT_F {
                        left: badge_right + 10.0,
                        top: top + 2.0,
                        right: text_right,
                        bottom: top + 26.0,
                    };
                    dc.DrawText(
                        &title_utf16,
                        &self.typo.title_format,
                        &title_rc,
                        if row.selected {
                            &self.dev.text_brush
                        } else {
                            &self.dev.muted_brush
                        },
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );

                    let sub_utf16: Vec<u16> = row.subtitle.encode_utf16().collect();
                    let sub_rc = D2D_RECT_F {
                        left: badge_right + 10.0,
                        top: top + 24.0,
                        right: text_right,
                        bottom: bottom - 2.0,
                    };
                    dc.DrawText(
                        &sub_utf16,
                        &self.typo.title_format,
                        &sub_rc,
                        &self.dev.muted_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );

                    // Right-aligned quick action buttons ([终端] [Code] [目录])
                    if action_count > 0 {
                        let btn_top = top + (MENU_ROW_H_DIP - MENU_ACTION_BTN_H_DIP) * 0.5;
                        let btn_bottom = btn_top + MENU_ACTION_BTN_H_DIP;
                        let total_btns_w = (action_count as f32) * MENU_ACTION_BTN_W_DIP
                            + (action_count.saturating_sub(1) as f32) * MENU_ACTION_BTN_GAP_DIP;
                        let start_x = right_edge - total_btns_w;
                        for (a_idx, a_label) in row.action_labels.iter().enumerate() {
                            let bl = start_x
                                + (a_idx as f32)
                                    * (MENU_ACTION_BTN_W_DIP + MENU_ACTION_BTN_GAP_DIP);
                            let br = bl + MENU_ACTION_BTN_W_DIP;
                            let btn_rc = D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F {
                                    left: bl,
                                    top: btn_top,
                                    right: br,
                                    bottom: btn_bottom,
                                },
                                radiusX: 5.0,
                                radiusY: 5.0,
                            };
                            dc.FillRoundedRectangle(&btn_rc, &self.dev.pill_bg_brush);
                            dc.DrawRoundedRectangle(&btn_rc, &self.dev.border_brush, 1.0, None);
                            let lbl_utf16: Vec<u16> = a_label.encode_utf16().collect();
                            dc.DrawText(
                                &lbl_utf16,
                                &self.typo.dock_format,
                                &btn_rc.rect,
                                &self.dev.text_brush,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                    }
                }

                // Footer hint
                let footer = "Win / 侧键 光标呼出 · Tab 切分区 · 滚轮翻页 · 零前缀直搜";
                let footer_utf16: Vec<u16> = footer.encode_utf16().collect();
                let footer_rc = D2D_RECT_F {
                    left: MENU_PAD_X_DIP,
                    top: (h - 22.0).max(0.0),
                    right: (w - MENU_PAD_X_DIP).max(120.0),
                    bottom: h - 2.0,
                };
                dc.DrawText(
                    &footer_utf16,
                    &self.typo.dock_format,
                    &footer_rc,
                    &self.dev.muted_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
                dc.PopAxisAlignedClip();

                dc.EndDraw(None, None)
                    .map_err(|e| self.dev.map_present_error(e.code().0))?;
                dc.SetTarget(None);

                let hr = surface.swap_chain.Present(0, DXGI_PRESENT(0));
                if hr.is_err() {
                    return Err(self.dev.map_present_error(hr.0));
                }
                self.dev
                    .dcomp_device
                    .Commit()
                    .map_err(|e| self.dev.map_present_error(e.code().0))?;
                Ok(())
            }
        }


        /// Renders the custom translucent acrylic right-click context menu with smooth spring hover highlight.
        pub fn render_context_menu(
            &self,
            surface: &WindowSurface,
            labels: &[String],
            hovered_idx: Option<usize>,
            highlight_y_dip: Option<f32>,
            open_progress: f32,
            fold_from_top: bool,
            fold_from_left: bool,
        ) -> Result<(), GpuError> {
            let scale = 96.0 / surface.dpi.max(96.0);
            let w = surface.width_px as f32 * scale;
            let h = surface.height_px as f32 * scale;
            let slide_y = 0.0f32;

            unsafe {
                let dc = &self.dev.d2d_context;
                dc.SetTarget(&surface.target_bitmap);
                dc.SetDpi(surface.dpi, surface.dpi);
                dc.BeginDraw();
                dc.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
                let fold_t = open_progress.clamp(0.0, 1.0);
                if fold_t <= 0.05 {
                    dc.EndDraw(None, None)
                        .map_err(|e| self.dev.map_present_error(e.code().0))?;
                    dc.SetTarget(None);
                    let hr = surface.swap_chain.Present(0, DXGI_PRESENT(0));
                    if hr.is_err() {
                        return Err(self.dev.map_present_error(hr.0));
                    }
                    let _ = self.dev.dcomp_device.Commit();
                    return Ok(());
                }
                // 2D corner-origin bloom directly out of the exact mouse cursor point!
                let vis_w = (w * (0.24 + 0.76 * fold_t)).max(8.0).min(w);
                let vis_h = (h * fold_t).max(6.0).min(h);
                let (clip_left, clip_right) = if fold_from_left {
                    (0.0f32, vis_w)
                } else {
                    ((w - vis_w).max(0.0), w)
                };
                let (clip_top, clip_bottom) = if fold_from_top {
                    (0.0f32, vis_h)
                } else {
                    ((h - vis_h).max(0.0), h)
                };
                let clip_rc = D2D_RECT_F {
                    left: clip_left,
                    top: clip_top,
                    right: clip_right,
                    bottom: clip_bottom,
                };
                dc.PushAxisAlignedClip(&clip_rc, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);

                let outer = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: clip_left + 0.5,
                        top: clip_top + 0.5,
                        right: (clip_right - 0.5).max(clip_left + 1.5),
                        bottom: (clip_bottom - 0.5).max(clip_top + 1.5),
                    },
                    radiusX: 11.0,
                    radiusY: 11.0,
                };
                self.draw_obsidian_panel(&outer, fold_t.clamp(0.0, 1.0), 0.975);

                // Smooth gliding hover highlight pill
                if let Some(hy) = highlight_y_dip {
                    let hl = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: CTX_MENU_PAD_DIP,
                            top: hy + slide_y,
                            right: (w - CTX_MENU_PAD_DIP).max(40.0),
                            bottom: hy + CTX_MENU_ROW_H_DIP + slide_y,
                        },
                        radiusX: 7.0,
                        radiusY: 7.0,
                    };
                    dc.FillRoundedRectangle(&hl, &self.dev.pill_active_brush);
                    let bar = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: CTX_MENU_PAD_DIP + 3.0,
                            top: hy + 8.0 + slide_y,
                            right: CTX_MENU_PAD_DIP + 6.0,
                            bottom: hy + CTX_MENU_ROW_H_DIP - 8.0 + slide_y,
                        },
                        radiusX: 1.5,
                        radiusY: 1.5,
                    };
                    dc.FillRoundedRectangle(&bar, &self.dev.accent_brush);
                }

                let stride = CTX_MENU_ROW_H_DIP + CTX_MENU_ROW_GAP_DIP;
                for (i, raw_label) in labels.iter().enumerate() {
                    let top = CTX_MENU_PAD_DIP + (i as f32) * stride + slide_y;
                    let (sep_before, label) = if let Some(rest) = raw_label.strip_prefix('') {
                        (true, rest)
                    } else {
                        (false, raw_label.as_str())
                    };
                    if sep_before && i > 0 {
                        dc.FillRectangle(
                            &D2D_RECT_F {
                                left: CTX_MENU_PAD_DIP + 8.0,
                                top: top - 1.5,
                                right: (w - CTX_MENU_PAD_DIP - 8.0).max(40.0),
                                bottom: top - 0.5,
                            },
                            &self.dev.border_brush,
                        );
                    }
                    let text_rc = D2D_RECT_F {
                        left: CTX_MENU_PAD_DIP + 14.0,
                        top,
                        right: (w - CTX_MENU_PAD_DIP - 10.0).max(40.0),
                        bottom: top + CTX_MENU_ROW_H_DIP,
                    };
                    let txt: Vec<u16> = label.encode_utf16().collect();
                    let brush = if hovered_idx == Some(i) {
                        &self.dev.text_brush
                    } else {
                        &self.dev.muted_brush
                    };
                    dc.DrawText(
                        &txt,
                        &self.typo.title_format,
                        &text_rc,
                        brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
                dc.PopAxisAlignedClip();

                dc.EndDraw(None, None)
                    .map_err(|e| self.dev.map_present_error(e.code().0))?;
                dc.SetTarget(None);

                let hr = surface.swap_chain.Present(0, DXGI_PRESENT(0));
                if hr.is_err() {
                    return Err(self.dev.map_present_error(hr.0));
                }
                self.dev
                    .dcomp_device
                    .Commit()
                    .map_err(|e| self.dev.map_present_error(e.code().0))?;
                Ok(())
            }
        }


        /// Renders the Stage B 180Hz rotatable Radial Taskbar onto `surface`.
        pub fn render_radial_taskbar(
            &self,
            surface: &WindowSurface,
            items: &[RadialItemVisual],
            rotation_steps: f32,
            open_progress: f32,
        ) -> Result<(), GpuError> {
            let scale = 96.0 / surface.dpi.max(96.0);
            let w = surface.width_px as f32 * scale;
            let h = surface.height_px as f32 * scale;
            let cx = w * 0.5;
            let cy = h * 0.5;
            let t = open_progress.clamp(0.0, 1.0);
            // Smooth ease-out progress-ring sweep angle (0 -> TAU clockwise from 12 o'clock)
            let sweep_t = 1.0 - (1.0 - t).powi(3);
            let orbit_r = 122.0f32.min(w.min(h) * 0.5 - 32.0);
            let track_w = 54.0f32;
            let inner_r = (orbit_r - track_w * 0.5 - 5.0).max(66.0);
            let outer_r = orbit_r + track_w * 0.5;
            let selected = radial_selected_index(rotation_steps, items.len());

            unsafe {
                let dc = &self.dev.d2d_context;
                dc.SetTarget(&surface.target_bitmap);
                dc.SetDpi(surface.dpi, surface.dpi);
                dc.BeginDraw();
                dc.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));

                if sweep_t > 0.01 {
                    let start_ang = -std::f32::consts::FRAC_PI_2;
                    let sweep = (std::f32::consts::TAU * sweep_t).min(std::f32::consts::TAU - 0.004);

                    // 1. Frosted obsidian glass circular progress-ring track sweeping 0° -> 360°
                    if sweep_t >= 0.995 {
                        let mut track_el = D2D1_ELLIPSE::default();
                        track_el.point.X = cx;
                        track_el.point.Y = cy;
                        track_el.radiusX = orbit_r;
                        track_el.radiusY = orbit_r;
                        dc.DrawEllipse(&track_el, &self.dev.panel_bg_brush, track_w, None);

                        let mut outer_edge = D2D1_ELLIPSE::default();
                        outer_edge.point.X = cx;
                        outer_edge.point.Y = cy;
                        outer_edge.radiusX = outer_r;
                        outer_edge.radiusY = outer_r;
                        dc.DrawEllipse(&outer_edge, &self.dev.border_brush, 1.1, None);

                        let mut inner_edge = D2D1_ELLIPSE::default();
                        inner_edge.point.X = cx;
                        inner_edge.point.Y = cy;
                        inner_edge.radiusX = orbit_r - track_w * 0.5;
                        inner_edge.radiusY = orbit_r - track_w * 0.5;
                        dc.DrawEllipse(&inner_edge, &self.dev.border_brush, 1.0, None);
                    } else if let Ok(path) = self.dev.d2d_factory.CreatePathGeometry()
                        && let Ok(sink) = path.Open()
                    {
                        let end_ang = start_ang + sweep;
                        let mut p0 = D2D1_ELLIPSE::default().point;
                        p0.X = cx + orbit_r * start_ang.cos();
                        p0.Y = cy + orbit_r * start_ang.sin();
                        let mut p1 = D2D1_ELLIPSE::default().point;
                        p1.X = cx + orbit_r * end_ang.cos();
                        p1.Y = cy + orbit_r * end_ang.sin();
                        let mut arc = D2D1_ARC_SEGMENT::default();
                        arc.point = p1;
                        arc.size.width = orbit_r;
                        arc.size.height = orbit_r;
                        arc.sweepDirection = D2D1_SWEEP_DIRECTION_CLOCKWISE;
                        arc.arcSize = if sweep > std::f32::consts::PI {
                            D2D1_ARC_SIZE_LARGE
                        } else {
                            D2D1_ARC_SIZE_SMALL
                        };
                        sink.BeginFigure(p0, D2D1_FIGURE_BEGIN_HOLLOW);
                        sink.AddArc(&arc);
                        sink.EndFigure(D2D1_FIGURE_END_OPEN);
                        let _ = sink.Close();
                        dc.DrawGeometry(&path, &self.dev.panel_bg_brush, track_w, &self.dev.round_stroke);

                        // Glowing progress-ring outer accent rim sweeping along the unfolding edge
                        if let Ok(rim_path) = self.dev.d2d_factory.CreatePathGeometry()
                            && let Ok(rsink) = rim_path.Open()
                        {
                            let mut rp0 = D2D1_ELLIPSE::default().point;
                            rp0.X = cx + outer_r * start_ang.cos();
                            rp0.Y = cy + outer_r * start_ang.sin();
                            let mut rp1 = D2D1_ELLIPSE::default().point;
                            rp1.X = cx + outer_r * end_ang.cos();
                            rp1.Y = cy + outer_r * end_ang.sin();
                            let mut rarc = D2D1_ARC_SEGMENT::default();
                            rarc.point = rp1;
                            rarc.size.width = outer_r;
                            rarc.size.height = outer_r;
                            rarc.sweepDirection = D2D1_SWEEP_DIRECTION_CLOCKWISE;
                            rarc.arcSize = arc.arcSize;
                            rsink.BeginFigure(rp0, D2D1_FIGURE_BEGIN_HOLLOW);
                            rsink.AddArc(&rarc);
                            rsink.EndFigure(D2D1_FIGURE_END_OPEN);
                            let _ = rsink.Close();
                            dc.DrawGeometry(&rim_path, &self.dev.accent_brush, 2.0, &self.dev.round_stroke);
                        }
                    }

                    // 2. Active selection arc indicator gliding smoothly to the selected icon's slot
                    if !items.is_empty() {
                        let count = items.len();
                        let step_rad = std::f32::consts::TAU / (count as f32);
                        let sel_center = start_ang - rotation_steps * step_rad;
                        let half_arc = (step_rad * 0.36).clamp(0.16, 0.42);
                        let a0 = sel_center - half_arc;
                        let a1 = sel_center + half_arc;
                        if let Ok(sel_path) = self.dev.d2d_factory.CreatePathGeometry()
                            && let Ok(ssink) = sel_path.Open()
                        {
                            let mut sp0 = D2D1_ELLIPSE::default().point;
                            sp0.X = cx + (outer_r - 1.5) * a0.cos();
                            sp0.Y = cy + (outer_r - 1.5) * a0.sin();
                            let mut sp1 = D2D1_ELLIPSE::default().point;
                            sp1.X = cx + (outer_r - 1.5) * a1.cos();
                            sp1.Y = cy + (outer_r - 1.5) * a1.sin();
                            let mut sarc = D2D1_ARC_SEGMENT::default();
                            sarc.point = sp1;
                            sarc.size.width = outer_r - 1.5;
                            sarc.size.height = outer_r - 1.5;
                            sarc.sweepDirection = D2D1_SWEEP_DIRECTION_CLOCKWISE;
                            sarc.arcSize = D2D1_ARC_SIZE_SMALL;
                            ssink.BeginFigure(sp0, D2D1_FIGURE_BEGIN_HOLLOW);
                            ssink.AddArc(&sarc);
                            ssink.EndFigure(D2D1_FIGURE_END_OPEN);
                            let _ = ssink.Close();
                            dc.DrawGeometry(&sel_path, &self.dev.accent_brush, 3.0, &self.dev.round_stroke);
                        }
                    }

                    // 3. Frameless icons seated in their FIXED orbit positions, unveiled via pie-wedge progress clip mask!
                    if !items.is_empty() {
                        let mut pushed_mask = false;
                        if sweep_t < 0.995
                            && let Ok(wedge) = self.dev.d2d_factory.CreatePathGeometry()
                            && let Ok(wsink) = wedge.Open()
                        {
                            let clip_r = outer_r + 18.0;
                            let end_ang = start_ang + sweep;
                            let mut c_pt = D2D1_ELLIPSE::default().point;
                            c_pt.X = cx;
                            c_pt.Y = cy;
                            let mut p0 = D2D1_ELLIPSE::default().point;
                            p0.X = cx + clip_r * start_ang.cos();
                            p0.Y = cy + clip_r * start_ang.sin();
                            let mut p1 = D2D1_ELLIPSE::default().point;
                            p1.X = cx + clip_r * end_ang.cos();
                            p1.Y = cy + clip_r * end_ang.sin();
                            let mut warc = D2D1_ARC_SEGMENT::default();
                            warc.point = p1;
                            warc.size.width = clip_r;
                            warc.size.height = clip_r;
                            warc.sweepDirection = D2D1_SWEEP_DIRECTION_CLOCKWISE;
                            warc.arcSize = if sweep > std::f32::consts::PI {
                                D2D1_ARC_SIZE_LARGE
                            } else {
                                D2D1_ARC_SIZE_SMALL
                            };
                            wsink.BeginFigure(c_pt, D2D1_FIGURE_BEGIN_FILLED);
                            wsink.AddLine(p0);
                            wsink.AddArc(&warc);
                            wsink.EndFigure(D2D1_FIGURE_END_CLOSED);
                            let _ = wsink.Close();
                            let geom: ID2D1Geometry = wedge.into();
                            let layer_params = D2D1_LAYER_PARAMETERS1 {
                                contentBounds: D2D_RECT_F { left: 0.0, top: 0.0, right: w, bottom: h },
                                geometricMask: std::mem::ManuallyDrop::new(Some(geom)),
                                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                                maskTransform: { let mut mt = D2D1_LAYER_PARAMETERS1::default().maskTransform; mt.M11 = 1.0; mt.M22 = 1.0; mt },
                                opacity: 1.0,
                                opacityBrush: std::mem::ManuallyDrop::new(None),
                                layerOptions: D2D1_LAYER_OPTIONS1_NONE,
                            };
                            dc.PushLayer(&layer_params, None);
                            pushed_mask = true;
                        }

                        let count = items.len();
                        let step_rad = std::f32::consts::TAU / (count as f32);
                        for (i, item) in items.iter().enumerate() {
                            // Icons ALWAYS remain at their fixed final orbit slot — zero bunching!
                            let theta = start_ang + (i as f32) * step_rad;
                            let nx = cx + orbit_r * theta.cos();
                            let ny = cy + orbit_r * theta.sin();
                            let is_sel = i == selected;
                            let icon_sz = if is_sel { 40.0f32 } else { 32.0f32 };

                            // Soft radial ambient glow behind the selected icon ONLY (zero card/box frame!)
                            if is_sel {
                                let mut gcenter = D2D1_ELLIPSE::default().point;
                                gcenter.X = nx;
                                gcenter.Y = ny;
                                let zero = D2D1_ELLIPSE::default().point;
                                let gstops = [
                                    D2D1_GRADIENT_STOP {
                                        position: 0.0,
                                        color: D2D1_COLOR_F { r: 0.25, g: 0.76, b: 0.98, a: 0.34 },
                                    },
                                    D2D1_GRADIENT_STOP {
                                        position: 1.0,
                                        color: D2D1_COLOR_F { r: 0.25, g: 0.76, b: 0.98, a: 0.0 },
                                    },
                                ];
                                if let Ok(sc) = ID2D1RenderTarget::CreateGradientStopCollection(
                                    &dc,
                                    &gstops,
                                    D2D1_GAMMA_2_2,
                                    D2D1_EXTEND_MODE_CLAMP,
                                ) && let Ok(rb) = dc.CreateRadialGradientBrush(
                                    &D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                                        center: gcenter,
                                        gradientOriginOffset: zero,
                                        radiusX: 28.0,
                                        radiusY: 28.0,
                                    },
                                    None,
                                    &sc,
                                ) {
                                    let mut halo = D2D1_ELLIPSE::default();
                                    halo.point = gcenter;
                                    halo.radiusX = 28.0;
                                    halo.radiusY = 28.0;
                                    dc.FillEllipse(&halo, &rb);
                                }
                            }

                            let icon_rc = D2D_RECT_F {
                                left: nx - icon_sz * 0.5,
                                top: ny - icon_sz * 0.5,
                                right: nx + icon_sz * 0.5,
                                bottom: ny + icon_sz * 0.5,
                            };
                            if !self.draw_cached_icon(item.icon_key, &icon_rc, if is_sel { 1.0 } else { 0.88 }) {
                                let glyph: String = item
                                    .label
                                    .trim()
                                    .chars()
                                    .next()
                                    .map(|c| c.to_uppercase().collect())
                                    .unwrap_or_else(|| "W".to_string());
                                let glyph_u16: Vec<u16> = glyph.encode_utf16().collect();
                                dc.DrawText(
                                    &glyph_u16,
                                    &self.typo.jump_letter_format,
                                    &icon_rc,
                                    if is_sel { &self.dev.accent_brush } else { &self.dev.text_brush },
                                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                    DWRITE_MEASURING_MODE_NATURAL,
                                );
                            }
                        }

                        if pushed_mask {
                            dc.PopLayer();
                        }
                    }

                    // 4. Frosted glass center hub displaying FULL untruncated selected window title
                    let hub_alpha = ((sweep_t - 0.12) / 0.88).clamp(0.0, 1.0);
                    if hub_alpha > 0.02 {
                        let hub_r = inner_r * (0.90 + 0.10 * hub_alpha);
                        let mut inner_el = D2D1_ELLIPSE::default();
                        inner_el.point.X = cx;
                        inner_el.point.Y = cy;
                        inner_el.radiusX = hub_r;
                        inner_el.radiusY = hub_r;
                        dc.FillEllipse(&inner_el, &self.dev.panel_bg_brush);
                        dc.DrawEllipse(&inner_el, &self.dev.border_brush, 1.0, None);

                        if let Some(sel) = items.get(selected) {
                            let full_u16: Vec<u16> = sel.full_title.trim().encode_utf16().collect();
                            let t_rc = D2D_RECT_F {
                                left: cx - hub_r + 12.0,
                                top: cy - hub_r * 0.62,
                                right: cx + hub_r - 12.0,
                                bottom: cy + hub_r * 0.28,
                            };
                            dc.DrawText(
                                &full_u16,
                                &self.typo.radial_title_format,
                                &t_rc,
                                &self.dev.text_brush,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );

                            let sub = format!("{} · 松开切窗", sel.monitor_tag);
                            let s_u16: Vec<u16> = sub.encode_utf16().collect();
                            let s_rc = D2D_RECT_F {
                                left: cx - hub_r + 12.0,
                                top: cy + hub_r * 0.30,
                                right: cx + hub_r - 12.0,
                                bottom: cy + hub_r * 0.68,
                            };
                            dc.DrawText(
                                &s_u16,
                                &self.typo.dock_format,
                                &s_rc,
                                &self.dev.accent_brush,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        } else {
                            let empty_u16: Vec<u16> = "暂无窗口".encode_utf16().collect();
                            dc.DrawText(
                                &empty_u16,
                                &self.typo.dock_format,
                                &D2D_RECT_F {
                                    left: cx - hub_r + 8.0,
                                    top: cy - 12.0,
                                    right: cx + hub_r - 8.0,
                                    bottom: cy + 12.0,
                                },
                                &self.dev.muted_brush,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                    }
                }

                dc.EndDraw(None, None)
                    .map_err(|e| GpuError::HResult(e.code().0 as u32))?;
                dc.SetTarget(None);
                let hr = surface.swap_chain.Present(0, DXGI_PRESENT(0));
                if hr.is_err() {
                    return Err(self.dev.map_present_error(hr.0));
                }
                let _ = self.dev.dcomp_device.Commit();
            }
            Ok(())
        }

        pub fn render_alttab(
            &self,
            surface: &WindowSurface,
            groups: &[AltTabGroupVisual],
            rows: &[AltTabItemVisual],
            selected_idx: usize,
            prev_selected_idx: Option<usize>,
            fly_progress: f32,
            ret_progress: f32,
            open_progress: f32,
            selected_subtitle: &str,
        ) -> Result<(), GpuError> {
            let scale = 96.0 / surface.dpi.max(96.0);
            let w = surface.width_px as f32 * scale;
            let h = surface.height_px as f32 * scale;

            unsafe {
                let dc = &self.dev.d2d_context;
                dc.SetTarget(&surface.target_bitmap);
                dc.SetDpi(surface.dpi, surface.dpi);
                dc.BeginDraw();
                dc.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));

                // Clean atmospheric fade-in (replaces circular ripple mask)
                let fade_t = open_progress.clamp(0.0, 1.0);
                if fade_t <= 0.01 {
                    dc.EndDraw(None, None).map_err(|e| self.dev.map_present_error(e.code().0))?;
                    dc.SetTarget(None);
                    let _ = surface.swap_chain.Present(0, DXGI_PRESENT(0));
                    let _ = self.dev.dcomp_device.Commit();
                    return Ok(());
                }
                let fade_params = D2D1_LAYER_PARAMETERS1 {
                    contentBounds: D2D_RECT_F { left: 0.0, top: 0.0, right: w, bottom: h },
                    geometricMask: std::mem::ManuallyDrop::new(None),
                    maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    maskTransform: { let mut mt = D2D1_LAYER_PARAMETERS1::default().maskTransform; mt.M11 = 1.0; mt.M22 = 1.0; mt },
                    opacity: fade_t,
                    opacityBrush: std::mem::ManuallyDrop::new(None),
                    layerOptions: D2D1_LAYER_OPTIONS1_NONE,
                };
                dc.PushLayer(&fade_params, None);

                // 1. Pre-blurred frosted desktop backdrop drawn directly via DrawBitmap (100% GPU-agnostic, zero black-screen!)
                let mut drew_blur = false;
                if let Some(ref bg_bmp) = *self.backdrop_bitmap.borrow() {
                    let full_rc = D2D_RECT_F { left: 0.0, top: 0.0, right: w, bottom: h };
                    dc.DrawBitmap(
                        bg_bmp,
                        Some(&full_rc),
                        1.0,
                        D2D1_INTERPOLATION_MODE_LINEAR,
                        None,
                        None,
                    );
                    drew_blur = true;
                }
                // Light neutral obsidian veil (0.36) so blurred desktop bright contours remain clearly visible!
                if let Ok(scrim) = dc.CreateSolidColorBrush(
                    &D2D1_COLOR_F { r: 0.05, g: 0.05, b: 0.055, a: if drew_blur { 0.24 } else { 0.60 } },
                    None,
                ) {
                    dc.FillRectangle(&D2D_RECT_F { left: 0.0, top: 0.0, right: w, bottom: h }, &scrim);
                }

                // 2. Top centered floating App-Group filter bar
                let visible_groups = groups.len().min(8);
                if visible_groups > 0 {
                    let chip_w = 124.0f32;
                    let chip_gap = 8.0f32;
                    let total_w = (visible_groups as f32) * chip_w + (visible_groups.saturating_sub(1) as f32) * chip_gap;
                    let start_x = (w - total_w) * 0.5;
                    for (gi, g) in groups.iter().take(visible_groups).enumerate() {
                        let left = start_x + (gi as f32) * (chip_w + chip_gap);
                        let chip = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F { left, top: 28.0, right: left + chip_w, bottom: 64.0 },
                            radiusX: 10.0,
                            radiusY: 10.0,
                        };
                        self.draw_glass_panel(&chip, if g.hovered { 1.0 } else { 0.85 });
                        if g.hovered {
                            if let Ok(wb) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.28 }, None) {
                                dc.DrawRoundedRectangle(&chip, &wb, 1.0, None);
                            }
                        }
                        let ic_rc = D2D_RECT_F { left: left + 9.0, top: 37.0, right: left + 27.0, bottom: 55.0 };
                        let has_ic = self.draw_cached_icon(g.icon_key, &ic_rc, 1.0);
                        let lbl = format!("{} ({})", g.app_name, g.count);
                        let lu16: Vec<u16> = lbl.encode_utf16().collect();
                        dc.DrawText(
                            &lu16,
                            &self.typo.title_format,
                            &D2D_RECT_F { left: if has_ic { left + 32.0 } else { left + 10.0 }, top: 29.0, right: left + chip_w - 8.0, bottom: 63.0 },
                            if g.hovered { &self.dev.text_brush } else { &self.dev.muted_brush },
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                }

                let build_3d_quad = |rect: &D2D_RECT_F, angle_rad: f32, off_x: f32, off_y: f32| {
                    let pivot_x = rect.right;
                    let cy = (rect.top + rect.bottom) * 0.5;
                    let mat = super::build_d2d_perspective_y_matrix(pivot_x, cy, angle_rad, 960.0);
                    let pt = |x: f32, y: f32| {
                        let (px, py) = super::project_point_4x4(&mat, x, y);
                        let mut p = D2D1_ELLIPSE::default().point;
                        p.X = px + off_x;
                        p.Y = py + off_y;
                        p
                    };
                    (
                        pt(rect.left, rect.top),
                        pt(rect.right, rect.top),
                        pt(rect.right, rect.bottom),
                        pt(rect.left, rect.bottom),
                    )
                };

                // Helper closure: draws the window ITSELF in true hardware 3D perspective (`DrawBitmap` 4x4 matrix)
                // preserving exact original aspect ratio (ZERO stretching!), with soft 3D depth shadow and
                // zero redundant title bar on the Hero Stage!
                let draw_window_card = |slot: &AltTabCardSlot, item: &AltTabItemVisual, is_hero: bool| {
                    let tilt = slot.perspective_tilt.clamp(0.0, 1.0);
                    // Mirrored -56 deg strong inward 3D perspective: RIGHT edge taller/closer pivot, LEFT edge recedes!
                    let angle_rad = -0.98 * tilt;
                    let outer_rc = D2D_RECT_F {
                        left: slot.left,
                        top: slot.top,
                        right: slot.right,
                        bottom: slot.bottom,
                    };
                    let inner_rc = D2D_RECT_F {
                        left: outer_rc.left + 1.0,
                        top: outer_rc.top + 1.0,
                        right: (outer_rc.right - 1.0).max(outer_rc.left + 8.0),
                        bottom: (outer_rc.bottom - 1.0).max(outer_rc.top + 8.0),
                    };
                    let rect = self.cached_bitmap_fit_rect(item.tex_key, &inner_rc).unwrap_or(outer_rc);
                    let cx = (rect.left + rect.right) * 0.5;
                    let cy = (rect.top + rect.bottom) * 0.5;

                    // 0) Soft two-pass translucent shadow (replaces harsh solid black slab)
                    for &(ox_s, oy_s, alpha_s) in &[(6.0 * tilt, 12.0f32, 0.16f32), (3.0 * tilt, 6.0f32, 0.14f32)] {
                        let (s_tl, s_tr, s_br, s_bl) = build_3d_quad(&rect, angle_rad, ox_s, oy_s);
                        if let Ok(squad) = self.dev.d2d_factory.CreatePathGeometry()
                            && let Ok(ssink) = squad.Open()
                            && let Ok(sbrush) = dc.CreateSolidColorBrush(
                                &D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: alpha_s },
                                None,
                            )
                        {
                            ssink.BeginFigure(s_tl, D2D1_FIGURE_BEGIN_FILLED);
                            ssink.AddLine(s_tr);
                            ssink.AddLine(s_br);
                            ssink.AddLine(s_bl);
                            ssink.EndFigure(D2D1_FIGURE_END_CLOSED);
                            let _ = ssink.Close();
                            dc.FillGeometry(&squad, &sbrush, None);
                        }
                    }

                    // 1) Projected 3D window frame & subtle neutral graphite backing
                    let (p_tl, p_tr, p_br, p_bl) = build_3d_quad(&rect, angle_rad, 0.0, 0.0);
                    if let Ok(quad) = self.dev.d2d_factory.CreatePathGeometry()
                        && let Ok(qsink) = quad.Open()
                    {
                        qsink.BeginFigure(p_tl, D2D1_FIGURE_BEGIN_FILLED);
                        qsink.AddLine(p_tr);
                        qsink.AddLine(p_br);
                        qsink.AddLine(p_bl);
                        qsink.EndFigure(D2D1_FIGURE_END_CLOSED);
                        let _ = qsink.Close();
                        dc.FillGeometry(&quad, &self.dev.panel_bg_brush, None);

                        // 2) Real GPU-textured window content rotated around near-left edge (unselected dimmed to 0.78!)
                        let drew_tex = self.draw_cached_bitmap_3d(
                            item.tex_key,
                            &rect,
                            if is_hero { 1.0 } else { 0.78 },
                            angle_rad,
                        );
                        if !drew_tex {
                            let ic_rc = D2D_RECT_F {
                                left: cx - 24.0,
                                top: cy - 34.0,
                                right: cx + 24.0,
                                bottom: cy + 14.0,
                            };
                            let _ = self.draw_cached_icon(item.icon_key, &ic_rc, 0.95);
                            let tu16: Vec<u16> = item.title.encode_utf16().collect();
                            dc.DrawText(
                                &tu16,
                                &self.typo.title_format,
                                &D2D_RECT_F {
                                    left: (p_tl.X.max(p_bl.X) + 12.0),
                                    top: cy + 22.0,
                                    right: (p_tr.X.min(p_br.X) - 12.0).max(p_tl.X.max(p_bl.X) + 40.0),
                                    bottom: cy + 46.0,
                                },
                                &self.dev.muted_brush,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }

                        // 3) Subtle 1px neutral white hairline rim (8px rounded on flat Hero Stage, ZERO blue!)
                        if let Ok(rim) = dc.CreateSolidColorBrush(
                            &D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: if is_hero { 0.24 } else { 0.10 } },
                            None,
                        ) {
                            if is_hero && tilt < 0.05 {
                                let hr = D2D1_ROUNDED_RECT { rect, radiusX: 8.0, radiusY: 8.0 };
                                dc.DrawRoundedRectangle(&hr, &rim, 1.0, None);
                            } else {
                                dc.DrawGeometry(&quad, &rim, 1.0, None);
                            }
                        }

                    }


                };

                let (slots, hero) = compute_alttab_fullscreen_slots(w, h, rows.len());

                // 3. Draw mirrored horizontal row of -56 deg tilted cards RIGHT-TO-LEFT (`(0..rows.len()).rev()`):
                //    each card's tall near-right face stays unobstructed while the receding left tail of the
                //    card to its right tucks cleanly behind it!
                for i in (0..rows.len()).rev() {
                    let item = &rows[i];
                    let slot = &slots[i];
                    let is_flying_out = i == selected_idx;
                    let is_flying_back = prev_selected_idx == Some(i) && ret_progress > 0.02;
                    if is_flying_out || is_flying_back {
                        // True 3D perspective-projected ghost selection outline (-56 deg matching shelf!)
                        let outer_rc = D2D_RECT_F {
                            left: slot.left,
                            top: slot.top,
                            right: slot.right,
                            bottom: slot.bottom,
                        };
                        let ghost_rc = self.cached_bitmap_fit_rect(item.tex_key, &outer_rc).unwrap_or(outer_rc);
                        let g_angle = -0.98 * slot.perspective_tilt.clamp(0.0, 1.0);
                        let (g_tl, g_tr, g_br, g_bl) = build_3d_quad(&ghost_rc, g_angle, 0.0, 0.0);
                        if let Ok(gquad) = self.dev.d2d_factory.CreatePathGeometry()
                            && let Ok(gsink) = gquad.Open()
                        {
                            gsink.BeginFigure(g_tl, D2D1_FIGURE_BEGIN_FILLED);
                            gsink.AddLine(g_tr);
                            gsink.AddLine(g_br);
                            gsink.AddLine(g_bl);
                            gsink.EndFigure(D2D1_FIGURE_END_CLOSED);
                            let _ = gsink.Close();
                            if let Ok(gfill) = dc.CreateSolidColorBrush(
                                &D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: if is_flying_out { 0.05 } else { 0.02 } },
                                None,
                            ) {
                                dc.FillGeometry(&gquad, &gfill, None);
                            }
                            if let Ok(gb) = dc.CreateSolidColorBrush(
                                &D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: if is_flying_out { 0.22 } else { 0.10 } },
                                None,
                            ) {
                                dc.DrawGeometry(&gquad, &gb, 1.0, None);
                            }
                        }
                        continue;
                    }
                    draw_window_card(slot, item, false);
                }

                // 4. Returning previous window gliding smoothly back into its shelf slot
                if let Some(pi) = prev_selected_idx
                    && pi != selected_idx
                    && ret_progress > 0.02
                    && let (Some(pitem), Some(pslot)) = (rows.get(pi), slots.get(pi))
                {
                    let cur_slot = interpolate_alttab_flight(pslot, &hero, ret_progress);
                    draw_window_card(&cur_slot, pitem, false);
                }

                // 5. Active selected window pulling out of shelf & flying smoothly to right Hero Stage
                if let (Some(sitem), Some(sslot)) = (rows.get(selected_idx), slots.get(selected_idx)) {
                    let cur_slot = interpolate_alttab_flight(sslot, &hero, fly_progress);
                    draw_window_card(&cur_slot, sitem, true);
                }

                // 6. Bottom centered floating frosted glass status pill with FULL untruncated title
                let pill_w = (w * 0.68).clamp(480.0, 1100.0);
                let pill_l = (w - pill_w) * 0.5;
                let pill = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F { left: pill_l, top: h - 68.0, right: pill_l + pill_w, bottom: h - 26.0 },
                    radiusX: 12.0,
                    radiusY: 12.0,
                };
                self.draw_glass_panel(&pill, 0.94);
                let sub_u16: Vec<u16> = selected_subtitle.encode_utf16().collect();
                dc.DrawText(
                    &sub_u16,
                    &self.typo.dock_format,
                    &D2D_RECT_F { left: pill_l + 16.0, top: h - 66.0, right: pill_l + pill_w - 16.0, bottom: h - 28.0 },
                    &self.dev.text_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );

                dc.PopLayer();

                dc.EndDraw(None, None)
                    .map_err(|e| self.dev.map_present_error(e.code().0))?;
                dc.SetTarget(None);

                let hr = surface.swap_chain.Present(0, DXGI_PRESENT(0));
                if hr.is_err() {
                    return Err(self.dev.map_present_error(hr.0));
                }
                self.dev
                    .dcomp_device
                    .Commit()
                    .map_err(|e| self.dev.map_present_error(e.code().0))?;
                Ok(())
            }
        }
    }

    pub fn boost_compositor_clock(enable: bool) -> Result<(), GpuError> {
        unsafe {
            DCompositionBoostCompositorClock(enable)
                .map_err(|e| GpuError::HResult(e.code().0 as u32))
        }
    }

    pub fn wait_compositor_clock_raw(
        cancel_handles: &[HANDLE],
        timeout_ms: u32,
    ) -> (u32, CompositorClockResult) {
        unsafe {
            let raw = DCompositionWaitForCompositorClock(Some(cancel_handles), timeout_ms);
            (raw, classify_compositor_wait(raw, cancel_handles.len() as u32))
        }
    }

    pub fn wait_compositor_clock(
        cancel_handles: &[HANDLE],
        timeout_ms: u32,
    ) -> CompositorClockResult {
        wait_compositor_clock_raw(cancel_handles, timeout_ms).1
    }
}

#[cfg(windows)]
pub use win_impl::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compositor_clock_return_classification() {
        assert_eq!(
            classify_compositor_wait(STATUS_GRAPHICS_PRESENT_OCCLUDED, 1),
            CompositorClockResult::Occluded
        );
        assert_eq!(
            classify_compositor_wait(0, 0),
            CompositorClockResult::Signaled
        );
        assert_eq!(
            classify_compositor_wait(1, 1),
            CompositorClockResult::Signaled
        );
        assert_eq!(
            classify_compositor_wait(0, 1),
            CompositorClockResult::EventSignaled(0)
        );
        assert_eq!(
            classify_compositor_wait(0x0000_0102, 1),
            CompositorClockResult::Timeout
        );
    }

    #[test]
    fn dock_layout_and_hit_testing() {
        let w = compute_dock_width_dip(3, 1200.0);
        // 12*2 + 3*136 + 2*8 = 24 + 408 + 16 = 448
        assert!((w - 448.0).abs() < 1e-3);
        assert_eq!(hit_test_dock_item(5.0, 3, w), None);
        assert_eq!(hit_test_dock_item(20.0, 3, w), Some(0));
        assert_eq!(hit_test_dock_item(160.0, 3, w), Some(1));
        assert_eq!(hit_test_dock_item(310.0, 3, w), Some(2));
        assert_eq!(hit_test_dock_item(445.0, 3, w), None);
    }

    #[test]
    fn spatial_side_and_teleport_clamping() {
        assert_eq!(relative_monitor_side(0, 2560, 2560, 4480), RelativeSide::Right);
        assert_eq!(relative_monitor_side(0, 2560, -1920, 0), RelativeSide::Left);

        // Teleporting a 2200x1200 window from 2K primary to 1920x1080 secondary clamps safely
        let (x, y, w, h) = compute_teleported_bounds(2200, 1200, 2560, 52, 4480, 1080);
        assert!(w <= 1920 - 48 && h <= (1080 - 52) - 48);
        assert!(x >= 2560 && x + w <= 4480);
        assert!(y >= 52 && y + h <= 1080);
    }

    #[test]
    fn cursor_menu_clamping_and_hit_testing() {
        // Near bottom-right corner of secondary 1920x1080 monitor at (2560..4480, 190..1270)
        let (x, y) = compute_cursor_menu_rect(4450, 1250, 560, 472, 2560, 242, 4480, 1270);
        assert!(x >= 2572 && x + 560 <= 4468);
        assert!(y >= 254 && y + 472 <= 1258);

        // Silent-mode tab hit-test
        assert_eq!(
            hit_test_start_menu(40.0, 72.0, MENU_WIDTH_DIP, false, &[3, 0]),
            MenuHitTarget::Tab(0)
        );
        // Typing mode suppresses tab hit-test
        assert_eq!(
            hit_test_start_menu(40.0, 72.0, MENU_WIDTH_DIP, true, &[3, 0]),
            MenuHitTarget::None
        );
        // Row 0 primary click vs right-aligned action button 2 ("目录")
        assert_eq!(
            hit_test_start_menu(120.0, MENU_ROWS_TOP_DIP + 20.0, MENU_WIDTH_DIP, false, &[3, 0]),
            MenuHitTarget::RowPrimary(0)
        );
        assert_eq!(
            hit_test_start_menu(MENU_WIDTH_DIP - MENU_PAD_X_DIP - 20.0, MENU_ROWS_TOP_DIP + 23.0, MENU_WIDTH_DIP, false, &[3, 0]),
            MenuHitTarget::RowAction { row: 0, action_idx: 2 }
        );
    }

    #[test]
    fn compact_mac_dock_and_free_drop_geometry() {
        let w = compute_dock_width_dip_styled(4, 1200.0, true);
        // 12*2 + 4*58 + 3*6 = 24 + 232 + 18 = 274
        assert!((w - 274.0).abs() < 1e-3);
        assert_eq!(hit_test_dock_item_styled(20.0, 4, w, true), Some(0));
        assert_eq!(hit_test_dock_item_styled(90.0, 4, w, true), Some(1));

        // Free drop keeps size unchanged
        let (dx, dy, dw, dh) = compute_free_drop_rect(1200, 600, 900, 700, 0, 52, 2560, 1440);
        assert_eq!((dw, dh), (900, 700));
        assert_eq!(dx, 750);
        assert_eq!(dy, 250);

        // Secondary on right -> primary dock emerges from left edge of secondary
        let (ex, ey) = compute_edge_emerged_dock_pos(0, 2560, 2560, 190, 4480, 1270, 500, 56);
        assert_eq!(ex, 2572);
        assert!(ey > 190 && ey < 1270);
    }

    #[test]
    fn desktop_context_menu_prefers_below_and_flips_at_edges() {
        // Plenty of space below & right -> opens below-right, blooms from top-left
        let (x, y, top, left) = compute_desktop_context_menu_rect(500, 300, 240, 300, 0, 0, 2560, 1440);
        assert_eq!((x, y, top, left), (500, 300, true, true));
        // Near bottom edge -> flips ABOVE cursor, blooms UPWARD from bottom!
        let (_, y2, top2, left2) = compute_desktop_context_menu_rect(500, 1300, 240, 300, 0, 0, 2560, 1440);
        assert_eq!((y2, top2, left2), (1000, false, true));
        // Near right edge -> flips LEFT of cursor, blooms from right!
        let (x3, _, top3, left3) = compute_desktop_context_menu_rect(2450, 300, 240, 300, 0, 0, 2560, 1440);
        assert_eq!((x3, top3, left3), (2210, true, false));
    }

    #[test]
    fn context_menu_layout_and_hit_testing() {
        let h = compute_context_menu_height_dip(4);
        assert!((h - 164.0).abs() < 1e-3);
        let (x, y) = compute_context_menu_rect(2500, 1400, 264, 164, 0, 52, 2560, 1440);
        assert!(x + 264 <= 2550);
        assert!(y < 1400 && y >= 62);
        assert_eq!(hit_test_context_menu(40.0, 20.0, CTX_MENU_WIDTH_DIP, 4), Some(0));
        assert_eq!(hit_test_context_menu(40.0, 60.0, CTX_MENU_WIDTH_DIP, 4), Some(1));
        assert_eq!(hit_test_context_menu(40.0, 155.0, CTX_MENU_WIDTH_DIP, 4), Some(3));
        assert_eq!(hit_test_context_menu(2.0, 20.0, CTX_MENU_WIDTH_DIP, 4), None);
    }

    #[test]
    fn radial_clamping_and_rotation_index() {
        // Primary monitor top-left corner (0, 52) -> clamped inside work area
        let (x1, y1) = compute_radial_rect(2, 55, 340, 0, 52, 2560, 1440);
        assert!(x1 >= 12 && y1 >= 64 && x1 + 340 <= 2548 && y1 + 340 <= 1428);

        // Secondary monitor (1920x1080@+190, work_top=242) bottom-right corner
        let (x2, y2) = compute_radial_rect(4475, 1265, 340, 2560, 242, 4480, 1270);
        assert!(x2 >= 2572 && y2 >= 254 && x2 + 340 <= 4468 && y2 + 340 <= 1258);

        // Rotation selection wrap-around
        assert_eq!(radial_selected_index(0.0, 6), 0);
        assert_eq!(radial_selected_index(-1.0, 6), 1);
        assert_eq!(radial_selected_index(1.0, 6), 5);
        assert_eq!(radial_selected_index(-6.0, 6), 0);
    }

    #[test]
    fn alttab_hit_testing() {
        assert_eq!(hit_test_alttab(30.0, 25.0, 3, 5), AltTabHitTarget::GroupChip(0));
        assert_eq!(hit_test_alttab(150.0, 25.0, 3, 5), AltTabHitTarget::GroupChip(1));
        assert_eq!(hit_test_alttab(80.0, ALTTAB_LIST_TOP_DIP + 15.0, 3, 5), AltTabHitTarget::WindowRow(0));
        assert_eq!(hit_test_alttab(80.0, ALTTAB_LIST_TOP_DIP + 60.0, 3, 5), AltTabHitTarget::WindowRow(1));
    }

    #[test]
    fn topbar_tray_layout_and_hit_testing() {
        let slots = compute_topbar_tray_slots(2560.0, 36.0, 3);
        assert_eq!(slots.len(), 3);
        let (l0, t0, r0, b0) = slots[0];
        let (l2, _, r2, _) = slots[2];
        assert!(r2 <= 2560.0 - 155.0);
        assert!(l0 < l2);
        assert_eq!(
            hit_test_topbar_tray((l0 + r0) * 0.5, (t0 + b0) * 0.5, 2560.0, 36.0, 3),
            Some(0)
        );
        assert_eq!(
            hit_test_topbar_tray((l2 + r2) * 0.5, (t0 + b0) * 0.5, 2560.0, 36.0, 3),
            Some(2)
        );
        assert_eq!(hit_test_topbar_tray(40.0, 18.0, 2560.0, 36.0, 3), None);
    }

    #[test]
    fn tray_overflow_layout_and_hit_testing() {
        let (ov_none, slots8) = compute_topbar_tray_layout(2560.0, 36.0, 8);
        assert!(ov_none.is_none());
        assert_eq!(slots8.len(), 8);

        let (ov_some, slots13) = compute_topbar_tray_layout(2560.0, 36.0, 13);
        let (ol, ot, or, ob) = ov_some.expect("overflow button expected for 13 items");
        assert_eq!(slots13.len(), 8);
        assert!(or < slots13[0].0);
        assert_eq!(
            hit_test_topbar_tray_ex((ol + or) * 0.5, (ot + ob) * 0.5, 2560.0, 36.0, 13),
            TopbarTrayHit::OverflowButton
        );
        assert_eq!(
            hit_test_topbar_tray_ex((slots13[0].0 + slots13[0].2) * 0.5, 18.0, 2560.0, 36.0, 13),
            TopbarTrayHit::TrayIcon(0)
        );

        let h = compute_tray_overflow_height_dip(7);
        assert!((h - 130.0).abs() < 1e-3);
        let (dx, dy) = compute_tray_overflow_rect(2100, 44, 244, 130, 0, 52, 2560, 1440);
        assert!(dx >= 8 && dx + 244 <= 2552);
        assert!(dy >= 50);
        assert_eq!(hit_test_tray_overflow(20.0, 20.0, TRAY_OVERFLOW_WIDTH_DIP, 7), Some(0));
        assert_eq!(hit_test_tray_overflow(66.0, 20.0, TRAY_OVERFLOW_WIDTH_DIP, 7), Some(1));
        assert_eq!(hit_test_tray_overflow(20.0, 66.0, TRAY_OVERFLOW_WIDTH_DIP, 7), Some(5));
        assert_eq!(hit_test_tray_overflow(66.0, 66.0, TRAY_OVERFLOW_WIDTH_DIP, 7), Some(6));
        assert_eq!(hit_test_tray_overflow(120.0, 66.0, TRAY_OVERFLOW_WIDTH_DIP, 7), None);
        assert_eq!(hit_test_tray_overflow(2.0, 20.0, TRAY_OVERFLOW_WIDTH_DIP, 7), None);
    }

    #[test]
    fn topbar_right_pinned_controls_and_volume_cc_separation() {
        let (ov, tray, pinned, vol, cc, clk) = compute_topbar_right_layout(2560.0, 32.0, 12, 3);
        assert!(ov.is_some());
        assert_eq!(tray.len(), TOPBAR_TRAY_MAX_VISIBLE);
        assert_eq!(pinned.len(), 3);
        // Pinned controls sit strictly to the right of the tray and to the left of volume
        assert!(pinned[0].0 > tray.last().unwrap().2);
        assert!(pinned.last().unwrap().2 < vol.0);
        assert!(vol.2 < cc.0 && cc.2 < clk.0);

        let p0_mid = (pinned[0].0 + pinned[0].2) * 0.5;
        assert_eq!(
            hit_test_topbar_controls_v2(p0_mid, 16.0, 2560.0, 32.0, 12, 3),
            TopbarControlHit::PinnedControl(0)
        );
        let cc_mid = (cc.0 + cc.2) * 0.5;
        assert_eq!(
            hit_test_topbar_controls_v2(cc_mid, 16.0, 2560.0, 32.0, 12, 3),
            TopbarControlHit::ControlCenterPill
        );
        let vol_mid = (vol.0 + vol.2) * 0.5;
        assert_eq!(
            hit_test_topbar_controls_v2(vol_mid, 16.0, 2560.0, 32.0, 12, 3),
            TopbarControlHit::MetaPill
        );
    }

    #[test]
    fn r158_topbar_tray_order_and_cc_desktop_layout() {
        let mk = |id: &str, w: f32| TopbarModuleVisual {
            id: id.into(),
            label: String::new(),
            width_dip: w,
            active: false,
            badge_count: 0,
        };
        // Codex Bug #1: when "tray" is omitted, no tray slots or overflow rect are produced
        let no_tray_mods = vec![mk("control_center", 32.0)];
        let l0 = compute_topbar_right_layout_v4(1920.0, 44.0, 2, 3, 0.0, &no_tray_mods);
        assert!(l0.tray_slots.is_empty());
        assert!(l0.overflow.is_none());

        // Codex Bug #2: when "tray" is placed between "screenshot" and "control_center",
        // geometry strictly follows screenshot < tray_slots < overflow < control_center
        let ordered_mods = vec![
            mk("screenshot", 30.0),
            mk("tray", 0.0),
            mk("control_center", 32.0),
        ];
        let l1 = compute_topbar_right_layout_v4(1920.0, 44.0, 1, 2, 0.0, &ordered_mods);
        assert_eq!(l1.tray_slots.len(), 1);
        let ov = l1.overflow.expect("overflow rect present");
        let shot = l1.module_slots[0];
        let cc = l1.module_slots[2];
        assert!(shot.0 < l1.tray_slots[0].0);
        assert!(l1.tray_slots[0].0 < ov.0);
        assert!(ov.0 < cc.0);

        // Desktop Control Center layout: 0 DDC monitors vs 2 DDC monitors + detached media card
        let (main0, total0) = compute_cc_desktop_layout_dip(9, 0, false);
        let (main2, total2) = compute_cc_desktop_layout_dip(9, 2, true);
        assert!(main2 > main0 + 60.0);
        assert_eq!(total0, main0);
        assert!(total2 > main2 + 60.0);
    }

    #[test]
    fn volume_popup_and_control_center_hit_testing() {
        let vh = compute_volume_popup_height_dip(3);
        assert_eq!(
            hit_test_volume_popup(32.0, 74.0, VOLUME_POPUP_WIDTH_DIP, vh, 3),
            VolumePopupAction::ToggleMute
        );
        assert_eq!(
            hit_test_volume_popup(100.0, 134.0, VOLUME_POPUP_WIDTH_DIP, vh, 3),
            VolumePopupAction::SelectDevice(0)
        );
        // ControlMonitor 2-tab hit testing:
        assert_eq!(
            hit_test_control_center_tab(36.0, 26.0, CONTROL_CENTER_WIDTH_DIP, CONTROL_CENTER_HEIGHT_DIP, 0),
            ControlCenterAction::SelectTab(0)
        );
        assert_eq!(
            hit_test_control_center_tab(92.0, 26.0, CONTROL_CENTER_WIDTH_DIP, CONTROL_CENTER_HEIGHT_DIP, 0),
            ControlCenterAction::SelectTab(1)
        );
        assert_eq!(
            hit_test_control_center_tab(120.0, 100.0, CONTROL_CENTER_WIDTH_DIP, CONTROL_CENTER_HEIGHT_DIP, 0),
            ControlCenterAction::OpenNetworkSettings
        );
        assert_eq!(
            hit_test_control_center_tab(120.0, 240.0, CONTROL_CENTER_WIDTH_DIP, CONTROL_CENTER_HEIGHT_DIP, 0),
            ControlCenterAction::OpenBluetoothSettings
        );
        assert_eq!(
            hit_test_control_center_tab(180.0, 330.0, CONTROL_CENTER_WIDTH_DIP, CONTROL_CENTER_HEIGHT_DIP, 0),
            ControlCenterAction::SelectTab(1)
        );
        assert_eq!(
            hit_test_control_center_tab(80.0, 518.0, CONTROL_CENTER_WIDTH_DIP, CONTROL_CENTER_HEIGHT_DIP, 1),
            ControlCenterAction::OpenTaskManager
        );
        // Volume & Brightness sliders (Tab 0: y = 375 and y = 409)
        match hit_test_control_center_tab(186.0, 375.0, CONTROL_CENTER_WIDTH_DIP, CONTROL_CENTER_HEIGHT_DIP, 0) {
            ControlCenterAction::VolumeSlider(v) => assert!((v - 0.5).abs() < 0.08),
            other => panic!("expected VolumeSlider(~0.5), got {other:?}"),
        }
        match hit_test_control_center_tab(186.0, 409.0, CONTROL_CENTER_WIDTH_DIP, CONTROL_CENTER_HEIGHT_DIP, 0) {
            ControlCenterAction::BrightnessSlider(v) => assert!((v - 0.5).abs() < 0.08),
            other => panic!("expected BrightnessSlider(~0.5), got {other:?}"),
        }
        // 6-button Quick Action row (Tab 0: y = 452)
        assert_eq!(
            hit_test_control_center_tab(36.0, 452.0, CONTROL_CENTER_WIDTH_DIP, CONTROL_CENTER_HEIGHT_DIP, 0),
            ControlCenterAction::ToggleAirplaneMode
        );
        assert_eq!(
            hit_test_control_center_tab(260.0, 452.0, CONTROL_CENTER_WIDTH_DIP, CONTROL_CENTER_HEIGHT_DIP, 0),
            ControlCenterAction::CycleTheme
        );
        // Tab 1 Monitor toggles (y = 384..468)
        assert_eq!(
            hit_test_control_center_tab(120.0, 320.0, CONTROL_CENTER_WIDTH_DIP, CONTROL_CENTER_HEIGHT_DIP, 1),
            ControlCenterAction::ToggleMonitorOnBar
        );
        assert_eq!(
            hit_test_control_center_tab(120.0, 354.0, CONTROL_CENTER_WIDTH_DIP, CONTROL_CENTER_HEIGHT_DIP, 1),
            ControlCenterAction::ToggleMonitorCpu
        );
    }

    #[test]
    fn topbar_controls_and_clock_popup_hit_testing() {
        assert_eq!(
            hit_test_topbar_controls(2560.0 - 40.0, 18.0, 2560.0, 36.0, 13),
            TopbarControlHit::ClockPill
        );
        assert_eq!(
            hit_test_topbar_controls(2560.0 - 110.0, 18.0, 2560.0, 36.0, 13),
            TopbarControlHit::MetaPill
        );
        let (px, py) = compute_clock_popup_rect(2548, 44, 296, 324, 0, 52, 2560, 1440);
        assert!(px + 296 <= 2552 && py >= 50);
        assert_eq!(hit_test_clock_popup(30.0, CLOCK_POPUP_HEIGHT_DIP - 20.0, CLOCK_POPUP_WIDTH_DIP, CLOCK_POPUP_HEIGHT_DIP), ClockPopupAction::None);
    }

    #[test]
    fn dock_preview_strip_and_start_pill_hit_testing() {
        assert_eq!(
            hit_test_topbar_controls(40.0, 18.0, 2560.0, 36.0, 13),
            TopbarControlHit::StartPill
        );
        let (pw, ph) = compute_dock_preview_size_dip(3);
        assert!(pw > 600.0 && ph > 150.0);
        let slots = compute_dock_preview_thumb_slots_dip(3);
        assert_eq!(slots.len(), 3);
        assert_eq!(hit_test_dock_preview(50.0, 60.0, 3), Some(0));
        assert_eq!(hit_test_dock_preview(260.0, 60.0, 3), Some(1));
        assert_eq!(hit_test_dock_preview(480.0, 60.0, 3), Some(2));
        assert_eq!(hit_test_dock_preview(2.0, 60.0, 3), None);
        assert_eq!(
            hit_test_dock_preview_ex(DOCK_PREVIEW_PAD_DIP + DOCK_PREVIEW_CARD_W_DIP - 12.0, DOCK_PREVIEW_PAD_DIP + 12.0, 3),
            DockPreviewHit::CloseButton(0)
        );
    }

    #[test]
    fn monitor_picker_topology_and_hit_testing() {
        let items = vec![
            MonitorPickerItem {
                index: 1,
                label: "屏幕 1 · 主屏".to_string(),
                resolution: "2560×1440".to_string(),
                bounds: (0, 0, 2560, 1440),
                is_current: true,
                is_primary: true,
            },
            MonitorPickerItem {
                index: 2,
                label: "屏幕 2 · 副屏".to_string(),
                resolution: "1920×1080".to_string(),
                bounds: (2560, 190, 4480, 1270),
                is_current: false,
                is_primary: false,
            },
        ];
        let (pw, ph) = compute_monitor_picker_size_dip(items.len());
        assert_eq!(pw, MONITOR_PICKER_WIDTH_DIP);
        assert!(ph > 180.0);
        let boxes = compute_monitor_topology_boxes_dip(&items);
        assert_eq!(boxes.len(), 2);
        // Primary monitor must sit strictly left of secondary monitor in topology tray
        assert!(boxes[0].2 <= boxes[1].0 + 4.0);
        // Click inside topology box 1 (secondary) hits index 1
        let cx1 = (boxes[1].0 + boxes[1].2) * 0.5;
        let cy1 = (boxes[1].1 + boxes[1].3) * 0.5;
        assert_eq!(hit_test_monitor_picker(cx1, cy1, &items), Some(1));
        // Click on list row 0 hits index 0
        let list_y0 = MONITOR_PICKER_PAD_DIP + MONITOR_PICKER_HEADER_H_DIP + MONITOR_PICKER_TOPO_H_DIP + 18.0;
        assert_eq!(hit_test_monitor_picker(80.0, list_y0, &items), Some(0));
        // Rect flips left when anchor is near right edge
        let (rx, _ry) = compute_monitor_picker_rect(2350, 2540, 800, 256, 200, 0, 0, 2560, 1440);
        assert!(rx < 2350);
    }



    #[test]
    fn sm2_transition_blocks_wrong_layer_hits_and_uses_shared_prefix() {
        let rows = vec![
            StartMenu2AlphaRowVisual { is_header: true, is_folder: false, folder_expanded: false, indented: false, expand_t: 1.0, label: "A".into(), icon_key: None },
            StartMenu2AlphaRowVisual { is_header: false, is_folder: false, folder_expanded: false, indented: false, expand_t: 1.0, label: "App1".into(), icon_key: None },
            StartMenu2AlphaRowVisual { is_header: false, is_folder: false, folder_expanded: false, indented: false, expand_t: 1.0, label: "App2".into(), icon_key: None },
            StartMenu2AlphaRowVisual { is_header: false, is_folder: false, folder_expanded: false, indented: false, expand_t: 1.0, label: "App3".into(), icon_key: None },
        ];
        let prefix = compute_sm2_alpha_prefix_heights(&rows);
        let body_top = SM2_PAD_DIP + SM2_SEARCH_H_DIP + 10.0;
        let body_h = start_menu_v2_list_viewport_h_dip(false);
        let rects_half = compute_sm2_jump_grid_scaled_rects_dip(SM2_LEFT_X_DIP, body_top, SM2_LEFT_W_DIP, body_h, 0.5);
        let (l, t, r, b) = rects_half[10];
        let cx = (l + r) * 0.5;
        let cy = (t + b) * 0.5;

        // Closing matrix (open=false, gt=0.5): matrix still visible -> MUST NOT hit AlphaApp underneath!
        assert_eq!(
            hit_test_start_menu_v2_with_snapshot(cx, cy, false, 0, false, 0.5, &rows, &prefix, 0.0, 0, 0, &[]),
            StartMenu2Hit::None
        );
        // Opening matrix at t=0.0 (not yet visible): MUST NOT hit invisible cell!
        assert_eq!(
            hit_test_start_menu_v2_with_snapshot(cx, cy, false, 0, true, 0.0, &rows, &prefix, 0.0, 0, 0, &[]),
            StartMenu2Hit::None
        );
        // Visual seam between cells returns None
        let (_l0, t0, r0, b0) = rects_half[0];
        assert_eq!(
            hit_test_start_menu_v2_with_snapshot(r0 - 0.5, (t0 + b0) * 0.5, false, 0, true, 0.5, &rows, &prefix, 0.0, 0, 0, &[]),
            StartMenu2Hit::None
        );
    }

    #[test]
    fn sm2_prefix_heights_and_scaled_jump_grid_hit_test_match_1_to_1() {
        let rows = vec![
            StartMenu2AlphaRowVisual { is_header: true, is_folder: false, folder_expanded: false, indented: false, expand_t: 1.0, label: "A".into(), icon_key: None },
            StartMenu2AlphaRowVisual { is_header: false, is_folder: true, folder_expanded: true, indented: false, expand_t: 1.0, label: "Admin (2)".into(), icon_key: None },
            StartMenu2AlphaRowVisual { is_header: false, is_folder: false, folder_expanded: false, indented: true, expand_t: 0.5, label: "Child1".into(), icon_key: None },
            StartMenu2AlphaRowVisual { is_header: false, is_folder: false, folder_expanded: false, indented: true, expand_t: 0.5, label: "Child2".into(), icon_key: None },
            StartMenu2AlphaRowVisual { is_header: false, is_folder: false, folder_expanded: false, indented: false, expand_t: 1.0, label: "AppB".into(), icon_key: None },
        ];
        let prefix = compute_sm2_alpha_prefix_heights(&rows);
        assert_eq!(prefix.len(), 6);
        assert!((prefix[2] - (SM2_HEADER_H_DIP + SM2_ROW_H_DIP)).abs() < 0.01);
        assert!((prefix[4] - (SM2_HEADER_H_DIP + SM2_ROW_H_DIP * 2.0)).abs() < 0.01);
        assert!((prefix[5] - (SM2_HEADER_H_DIP + SM2_ROW_H_DIP * 3.0)).abs() < 0.01);

        let body_top = SM2_PAD_DIP + SM2_SEARCH_H_DIP + 10.0;
        let hit_app_b = hit_test_start_menu_v2(
            SM2_LEFT_X_DIP + 40.0,
            body_top + prefix[4] + 8.0,
            false,
            0,
            false,
            &rows,
            0.0,
            0,
            0,
            &[],
        );
        assert_eq!(hit_app_b, StartMenu2Hit::AlphaApp(4));

        // Verify mid-zoom scaled jump grid cell center hits exact cell index 1:1
        let body_h = start_menu_v2_list_viewport_h_dip(false);
        for gt in [0.25f32, 0.5, 1.0] {
            let rects = compute_sm2_jump_grid_scaled_rects_dip(SM2_LEFT_X_DIP, body_top, SM2_LEFT_W_DIP, body_h, gt);
            let (l, t, r, b) = rects[10]; // interior cell guaranteed inside clip
            let cx = (l + r) * 0.5;
            let cy = (t + b) * 0.5;
            let hit = hit_test_start_menu_v2_with_grid_t(
                cx,
                cy,
                false,
                0,
                true,
                gt,
                &rows,
                0.0,
                0,
                0,
                &[],
            );
            assert_eq!(hit, StartMenu2Hit::AlphaJumpCell(10));
        }
    }

    #[test]
    fn start_menu_v2_dual_column_jump_grid_and_tiles_hit_testing() {
        let tiles = vec![
            StartMenu2TileVisual { title: "Edge".into(), subtitle: "".into(), is_wide: false, icon_key: None, is_hovered: false },
            StartMenu2TileVisual { title: "VS Code".into(), subtitle: "编辑器".into(), is_wide: true, icon_key: None, is_hovered: false },
        ];
        let rows = vec![
            StartMenu2AlphaRowVisual { is_header: true, is_folder: false, folder_expanded: false, indented: false, expand_t: 1.0, label: "A".into(), icon_key: None },
            StartMenu2AlphaRowVisual { is_header: false, is_folder: false, folder_expanded: false, indented: false, expand_t: 1.0, label: "App1".into(), icon_key: None },
        ];
        let body_top = SM2_PAD_DIP + SM2_SEARCH_H_DIP + 10.0;
        // Clicking header row 0 hits AlphaHeader(0)
        assert_eq!(
            hit_test_start_menu_v2(SM2_LEFT_X_DIP + 24.0, body_top + 10.0, false, 0, false, &rows, 0.0, 0, 0, &tiles),
            StartMenu2Hit::AlphaHeader(0)
        );
        // When jump matrix is open, clicking top-left cell hits AlphaJumpCell(0)
        assert_eq!(
            hit_test_start_menu_v2(SM2_LEFT_X_DIP + 24.0, body_top + 18.0, false, 0, true, &rows, 0.0, 0, 0, &tiles),
            StartMenu2Hit::AlphaJumpCell(0)
        );
        // Clicking right-pane tile 0 hits PinnedTile(0)
        let right_x = SM2_LEFT_X_DIP + SM2_LEFT_W_DIP + SM2_COL_GAP_DIP;
        assert_eq!(
            hit_test_start_menu_v2(right_x + 24.0, body_top + SM2_RIGHT_HDR_H_DIP + 24.0, false, 0, false, &rows, 0.0, 0, 0, &tiles),
            StartMenu2Hit::PinnedTile(0)
        );
        // Clicking far-left rail bottom Power button hits RailAction(4)
        assert_eq!(
            hit_test_start_menu_v2(24.0, SM2_HEIGHT_DIP - 24.0, false, 0, false, &rows, 0.0, 0, 0, &tiles),
            StartMenu2Hit::RailAction(4)
        );
    }
}

pub const MAX_GPU_ICON_CACHE: usize = 2048;

/// Returns oldest keys to evict (FIFO) so the GPU icon cache never exceeds `cap`
/// and never wipes all existing icons when crossing a threshold.
pub fn plan_icon_cache_evictions(
    current_len: usize,
    order: &mut std::collections::VecDeque<u64>,
    cap: usize,
) -> Vec<u64> {
    let mut evicted = Vec::new();
    let mut len = current_len;
    while len >= cap {
        if let Some(k) = order.pop_front() {
            evicted.push(k);
            len = len.saturating_sub(1);
        } else {
            break;
        }
    }
    evicted
}

#[cfg(test)]
mod icon_cache_tests {
    use super::*;
    use std::collections::{HashMap, VecDeque};


    #[test]
    fn sm2_rect_for_origin_anchors_bottom_dock_vs_top_start_button() {
        let (bx, by) = compute_sm2_rect_for_origin(
            0, 40, 2560, 1440, 1374, 38, 12, 760, 528, StartMenuSlideOrigin::BottomDock,
        );
        assert_eq!(bx, 900);
        assert_eq!(by, 834);

        let (tx, ty) = compute_sm2_rect_for_origin(
            0, 40, 2560, 1440, 1374, 38, 12, 760, 528, StartMenuSlideOrigin::TopStartButton,
        );
        assert_eq!(tx, 12);
        assert_eq!(ty, 46);
    }



    #[test]
    fn dock_centered_expansion_locks_group_center_and_yields_neighbors() {
        let mon_cx = 1280.0f32;
        let max_w = 2000.0f32;
        // Test both k=0 (leftmost) and k=1 (off-center) in a 6-icon compact dock
        for k in [0usize, 1usize, 4usize] {
            let base_p = vec![1.0f32; 6];
            let base_w = compute_dock_live_width_dip(&base_p, max_w, true);
            let base_left = mon_cx - base_w * 0.5;
            let base_rects = compute_dock_slot_rects_dip(&base_p, base_w, base_w, true);
            let anchor_x = base_left + base_rects[k].0 + base_rects[k].1 * 0.5;
            let orig_centers: Vec<f32> = base_rects
                .iter()
                .map(|&(l, w)| base_left + l + w * 0.5)
                .collect();

            // Expand slot k into 4 icons (middle child index 2 stays 1.0, 3 siblings grow t=0..1)
            let stride = COMPACT_DOCK_ITEM_WIDTH_DIP + COMPACT_DOCK_ITEM_GAP_DIP;
            for t in [0.0f32, 0.35, 0.7, 1.0] {
                let mut exp_p = Vec::new();
                for i in 0..6 {
                    if i == k {
                        exp_p.extend([t, t, 1.0, t]);
                    } else {
                        exp_p.push(1.0);
                    }
                }
                let live_w = compute_dock_live_width_dip(&exp_p, max_w, true);
                let live_left = mon_cx - live_w * 0.5;
                let rects = compute_dock_slot_rects_dip(&exp_p, live_w, live_w, true);
                let extra = 3.0 * stride * t;
                assert!((live_w - (base_w + extra)).abs() < 0.01);

                // Group span center (accounting for symmetric half-gaps of outer siblings) MUST stay locked at anchor_x at every t!
                let half_outer = 0.5 * COMPACT_DOCK_ITEM_GAP_DIP * t;
                let g_left = live_left + rects[k].0 - half_outer;
                let g_right = live_left + rects[k + 3].0 + rects[k + 3].1 + half_outer;
                let g_center = (g_left + g_right) * 0.5;
                assert!(
                    (g_center - anchor_x).abs() < 0.01,
                    "k={k} t={t}: g_center={g_center} != anchor_x={anchor_x}"
                );

                // Left neighbors yield smoothly left by -extra/2
                for j in 0..k {
                    let c = live_left + rects[j].0 + rects[j].1 * 0.5;
                    assert!((c - (orig_centers[j] - extra * 0.5)).abs() < 0.01);
                }
                // Right neighbors yield smoothly right by +extra/2
                for j in (k + 1)..6 {
                    let c = live_left + rects[j + 3].0 + rects[j + 3].1 * 0.5;
                    assert!((c - (orig_centers[j] + extra * 0.5)).abs() < 0.01);
                }
            }
        }
    }

    #[test]
    fn fit_aspect_rect_preserves_ratio_without_stretching() {
        let (l, t, r, b) = fit_aspect_rect(0.0, 0.0, 300.0, 200.0, 400.0, 800.0);
        assert!((r - l - 100.0).abs() < 0.01);
        assert!((b - t - 200.0).abs() < 0.01);
        assert!((l - 100.0).abs() < 0.01);
        let (l2, t2, r2, b2) = fit_aspect_rect(10.0, 20.0, 310.0, 220.0, 1600.0, 400.0);
        assert!((r2 - l2 - 300.0).abs() < 0.01);
        assert!((b2 - t2 - 75.0).abs() < 0.01);
        assert!((t2 - 82.5).abs() < 0.01);
    }

    #[test]
    fn perspective_y_matrix_projects_true_3d_foreshortening() {
        let id = build_d2d_perspective_y_matrix(500.0, 400.0, 0.0, 1050.0);
        assert_eq!(project_point_4x4(&id, 300.0, 200.0), (300.0, 200.0));

        // Negative angle (-46 deg): left edge recedes (+Z -> shorter), right edge approaches (-Z -> taller)
        let m = build_d2d_perspective_y_matrix(500.0, 400.0, -0.80, 1050.0);
        let (lx_t, ly_t) = project_point_4x4(&m, 350.0, 300.0);
        let (_lx_b, ly_b) = project_point_4x4(&m, 350.0, 500.0);
        let (rx_t, ry_t) = project_point_4x4(&m, 650.0, 300.0);
        let (_rx_b, ry_b) = project_point_4x4(&m, 650.0, 500.0);
        let left_h = ly_b - ly_t;
        let right_h = ry_b - ry_t;
        assert!(right_h > left_h + 15.0, "right edge must project taller than receding left edge");
        assert!(rx_t - lx_t < 300.0, "horizontal span must narrow under 3D Y-rotation");
    }

    #[test]
    fn alttab_fullscreen_layout_holds_all_14_windows_and_interpolates_flight() {
        let (slots, hero) = compute_alttab_fullscreen_slots(2560.0, 1440.0, 14);
        assert_eq!(slots.len(), 14);
        assert!(hero.left > 1200.0 && hero.right < 2560.0, "mirrored hero stage must be on right half");
        for s in &slots {
            assert!(s.right < 1300.0, "mirrored shelf cards must be on left half");
            assert!(s.right - s.left >= 180.0);
            assert!(s.bottom - s.top >= 140.0);
        }
        let start = interpolate_alttab_flight(&slots[0], &hero, 0.0);
        assert!((start.left - slots[0].left).abs() < 0.01);
        let pull = interpolate_alttab_flight(&slots[0], &hero, 0.25);
        assert!(pull.left > slots[0].left && pull.left < hero.left, "phase 1 must pull straight rightward toward right hero");
        assert!((pull.perspective_tilt - slots[0].perspective_tilt).abs() < 0.01, "phase 1 keeps -56 deg tilt unchanged");
        assert_eq!(compute_dock_preview_thumb_slots_dip(8).len(), 8);
        let glide = interpolate_alttab_flight(&slots[0], &hero, 0.75);
        assert!(glide.left > slots[0].left && glide.left < hero.left);
        assert_eq!((DesignTokens::RADIUS_SM, DesignTokens::RADIUS_MD, DesignTokens::RADIUS_LG), (6.0, 10.0, 16.0));
        let end = interpolate_alttab_flight(&slots[0], &hero, 1.0);
        assert!((end.left - hero.left).abs() < 0.01);
        // Hit-testing right hero returns selected_idx
        assert_eq!(
            hit_test_alttab_fullscreen(
                (hero.left + hero.right) * 0.5,
                (hero.top + hero.bottom) * 0.5,
                2560.0,
                1440.0,
                4,
                14,
                9,
            ),
            AltTabHitTarget::WindowRow(9)
        );
    }

    #[test]
    fn radial_hover_slot_selects_fixed_orbit_with_center_deadzone() {
        assert_eq!(radial_hover_slot_index(5.0, -5.0, 24.0, 4), None);
        assert_eq!(radial_hover_slot_index(0.0, -90.0, 24.0, 4), Some(0)); // 12 o'clock
        assert_eq!(radial_hover_slot_index(90.0, 0.0, 24.0, 4), Some(1));  // 3 o'clock
        assert_eq!(radial_hover_slot_index(0.0, 90.0, 24.0, 4), Some(2));  // 6 o'clock
        assert_eq!(radial_hover_slot_index(-90.0, 0.0, 24.0, 4), Some(3)); // 9 o'clock
    }

    #[test]
    fn icon_cache_holds_over_256_apps_and_evicts_only_oldest() {
        let mut cache: HashMap<u64, ()> = HashMap::new();
        let mut order: VecDeque<u64> = VecDeque::new();
        for k in 0..300u64 {
            for ev in plan_icon_cache_evictions(cache.len(), &mut order, MAX_GPU_ICON_CACHE) {
                cache.remove(&ev);
            }
            cache.insert(k, ());
            order.push_back(k);
        }
        assert_eq!(cache.len(), 300);
        // Earlier pinned tiles / A-L apps must remain resident
        assert!(cache.contains_key(&0));
        assert!(cache.contains_key(&127));

        // Pushing past cap evicts only the single oldest entry, not the whole cache
        for k in 300..=(MAX_GPU_ICON_CACHE as u64) {
            for ev in plan_icon_cache_evictions(cache.len(), &mut order, MAX_GPU_ICON_CACHE) {
                cache.remove(&ev);
            }
            cache.insert(k, ());
            order.push_back(k);
        }
        assert_eq!(cache.len(), MAX_GPU_ICON_CACHE);
        assert!(!cache.contains_key(&0));
        assert!(cache.contains_key(&1));
        assert!(cache.contains_key(&(MAX_GPU_ICON_CACHE as u64)));
    }

    #[test]
    fn rounded_rect_perimeter_sampling_starts_top_left_and_closes_clockwise() {
        let pts0 = super::sample_rounded_rect_progress_points(10.0, 20.0, 50.0, 60.0, 8.0, 0.0);
        assert!(pts0.is_empty());

        let pts25 = super::sample_rounded_rect_progress_points(10.0, 20.0, 50.0, 60.0, 8.0, 0.25);
        assert!(pts25.len() >= 3);
        assert!((pts25[0].0 - 18.0).abs() < 0.01 && (pts25[0].1 - 20.0).abs() < 0.01);
        let last25 = *pts25.last().unwrap();
        assert!(last25.0 > 45.0);

        let pts100 = super::sample_rounded_rect_progress_points(10.0, 20.0, 50.0, 60.0, 8.0, 1.0);
        assert!(pts100.len() >= 20);
        let first = pts100[0];
        let last = *pts100.last().unwrap();
        assert!((first.0 - last.0).abs() < 0.05 && (first.1 - last.1).abs() < 0.05);
    }
}

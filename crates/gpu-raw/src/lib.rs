//! Controlled `unsafe` FFI boundary for D3D11, Direct2D, DirectWrite, DXGI, and DirectComposition.
//! Architecture: ONE `SharedGpuEngine` per process (single D3D11/D2D/DComp/DWrite device) shared
//! across all monitor topbars and the bottom floating Dock to minimize GPU driver memory overhead.

use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use thiserror::Error;

mod luma_popups;

/// Steps all smooth popup control hover springs; returns `true` while any hover transition is active.
pub fn step_popup_hover_springs(dt: f32) -> bool {
    #[cfg(windows)]
    {
        luma_popups::win_luma_popups::step_popup_hover_springs(dt)
    }
    #[cfg(not(windows))]
    {
        let _ = dt;
        false
    }
}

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

pub use luma_ui::control_center::*;
pub use luma_ui::monitor::{MonitorPopupAction, MONITOR_POPUP_WIDTH_DIP, MONITOR_POPUP_HEIGHT_DIP,
    MONITOR_POPUP_PAD_DIP, hit_test_monitor_popup};

/// Interactive targets inside the standalone Live Privacy Activity Popover.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrivacyPopupAction {
    None,
    ToggleMicMute,
    OpenMicPrivacy,
    OpenLocPrivacy,
}

pub const PRIVACY_POPUP_WIDTH_DIP: f32 = 304.0;
pub const PRIVACY_POPUP_HEIGHT_DIP: f32 = 216.0;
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

// 返回开始按钮的左右及上下边界。
pub fn topbar_start_pill_rect_dip(bar_h_dip: f32, bottom_island_mode: bool) -> (f32, f32, f32, f32) {
    let r = luma_ui::flat_app::StartButton::new(bar_h_dip, bottom_island_mode).surface.rect;
    (r.x, r.y, r.right(), r.bottom())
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

    let mixed = modules.iter().any(|m| m.id == "tray" && m.width_dip > 0.);
    let tray_n = if mixed { exposed_tray_count.min(modules.len()) } else { exposed_tray_count.min(TOPBAR_TRAY_MAX_VISIBLE) };
    let has_tray_mod = modules.iter().any(|m| m.id == "tray");
    let mut module_slots = vec![(0.0, top, 0.0, bottom); modules.len()];
    let mut tray_slots = Vec::new();
    let mut overflow = None;

    for i in (0..modules.len()).rev() {
        if mixed && modules[i].id == "tray" {
            if tray_slots.len() >= tray_n { continue; }
            let l = (cursor - TOPBAR_TRAY_SLOT_W_DIP).max(120.0);
            let cell = (l, top, cursor, bottom);
            module_slots[i] = cell;
            tray_slots.push(cell);
            cursor = l - 3.;
        } else if modules[i].id == "tray" {
            let group_r = cursor;
            let mut slots = vec![(0.0, top, 0.0, bottom); tray_n];
            for ti in (0..tray_n).rev() {
                let l = (cursor - TOPBAR_TRAY_SLOT_W_DIP).max(120.0);
                slots[ti] = (l, top, cursor, bottom);
                cursor = l - 3.0;
            }
            tray_slots = slots;
            module_slots[i] = (cursor, top, group_r, bottom);
            if tray_n > 0 {
                cursor -= 2.0;
            }
        } else {
            let mw = modules[i].width_dip.max(22.0);
            let l = (cursor - mw).max(120.0);
            module_slots[i] = (l, top, cursor, bottom);
            cursor = l - 4.0;
        }
    }

    if mixed { tray_slots.reverse(); }
    if has_tray_mod && folded_tray_count > 0 {
        // Keep the overflow chevron (^) strictly at the leftmost end of the right-side cluster.
        let l = (cursor - 24.0).max(120.0);
        overflow = Some((l, top, cursor, bottom));
        cursor = l - 4.0;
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
    hit_test_topbar_at(x_dip, y_dip, bar_w_dip, bar_h_dip, exposed_tray_count,
        folded_tray_count, privacy_w_dip, modules, bar_h_dip >= 40.)
}

pub fn hit_test_topbar_at(
    x_dip: f32,
    y_dip: f32,
    bar_w_dip: f32,
    bar_h_dip: f32,
    exposed_tray_count: usize,
    folded_tray_count: usize,
    privacy_w_dip: f32,
    modules: &[TopbarModuleVisual],
    bottom: bool,
) -> TopbarControlHit {
    // D21: Accept full vertical bar height [0..=bar_h_dip] so Fitts's Law clicks at the
    // screen top edge (y=0..2 DIP on 30 DIP bar) never miss tray icons or modules.
    let y_ok = y_dip >= 0.0 && y_dip <= bar_h_dip.max(4.0);
    if !y_ok {
        return TopbarControlHit::None;
    }
    if luma_ui::flat_app::StartButton::new(bar_h_dip, bottom).hit_x(x_dip) {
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
    for (i, &(l, _t, r, _b)) in lay.module_slots.iter().enumerate() {
        if modules.get(i).is_some_and(|m| m.id == "tray") {
            continue;
        }
        if x_dip >= l && x_dip <= r {
            return TopbarControlHit::SystemModule(i);
        }
    }
    if let Some((l, _t, r, _b)) = lay.overflow
        && x_dip >= l
        && x_dip <= r
    {
        return TopbarControlHit::OverflowButton;
    }
    for (i, &(l, _t, r, _b)) in lay.tray_slots.iter().enumerate() {
        // Expand horizontal hit tolerance by 1.5 DIP into the 3 DIP inter-icon gap so
        // clicks on tray icon edges do not fall through to TopbarControlHit::None.
        if x_dip >= l - 1.5 && x_dip <= r + 1.5 {
            return TopbarControlHit::TrayIcon(i);
        }
    }
    if let Some((l, _t, r, _b)) = lay.privacy
        && x_dip >= l
        && x_dip <= r
    {
        return TopbarControlHit::PrivacyCapsule;
    }
    TopbarControlHit::None
}

/// Returns the exact rounded control rect `(x, y, w, h, radius)` in DIP for a `TopbarControlHit`
/// so `RipplePool` `WaterRim` border glow + water-fill ripples clip 1:1 to the clicked control.
pub fn topbar_hit_surface_dip(
    hit: TopbarControlHit,
    bar_w_dip: f32,
    bar_h_dip: f32,
    exposed_tray_count: usize,
    folded_tray_count: usize,
    privacy_w_dip: f32,
    modules: &[TopbarModuleVisual],
    bottom_island_mode: bool,
) -> Option<(f32, f32, f32, f32, f32)> {
    match hit {
        TopbarControlHit::StartPill => {
            let s = luma_ui::flat_app::StartButton::new(bar_h_dip, bottom_island_mode).surface;
            Some((s.rect.x, s.rect.y, s.rect.w, s.rect.h, s.radius))
        }
        TopbarControlHit::PrivacyCapsule => {
            let lay = compute_topbar_right_layout_v4(
                bar_w_dip, bar_h_dip, exposed_tray_count, folded_tray_count, privacy_w_dip, modules,
            );
            lay.privacy.map(|(l, t, r, b)| (l, t, (r - l).max(4.0), (b - t).max(4.0), 7.0))
        }
        TopbarControlHit::OverflowButton => {
            let lay = compute_topbar_right_layout_v4(
                bar_w_dip, bar_h_dip, exposed_tray_count, folded_tray_count, privacy_w_dip, modules,
            );
            lay.overflow.map(|(l, t, r, b)| (l, t, (r - l).max(4.0), (b - t).max(4.0), 6.0))
        }
        TopbarControlHit::TrayIcon(i) => {
            let lay = compute_topbar_right_layout_v4(
                bar_w_dip, bar_h_dip, exposed_tray_count, folded_tray_count, privacy_w_dip, modules,
            );
            lay.tray_slots.get(i).map(|&(l, t, r, b)| (l, t, (r - l).max(4.0), (b - t).max(4.0), 6.0))
        }
        TopbarControlHit::SystemModule(i) => {
            let lay = compute_topbar_right_layout_v4(
                bar_w_dip, bar_h_dip, exposed_tray_count, folded_tray_count, privacy_w_dip, modules,
            );
            if modules.get(i).is_some_and(|m| m.id == "tray") {
                return None;
            }
            lay.module_slots.get(i).map(|&(l, t, r, b)| (l, t, (r - l).max(4.0), (b - t).max(4.0), 6.5))
        }
        _ => None,
    }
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
    let base_h = 178.0 + dev_rows * VOLUME_POPUP_DEV_ROW_H_DIP + VOLUME_MIXER_HEADER_H_DIP;
    if !mixer_expanded {
        return (base_h.min(max_height_dip.max(236.0)), 0);
    }
    let eff_sessions = session_count.max(1);
    let avail = (max_height_dip - base_h - 4.0).max(VOLUME_MIXER_ROW_H_DIP);
    let max_fit = ((avail / VOLUME_MIXER_ROW_H_DIP).floor() as usize).max(1);
    let vis_rows = eff_sessions.min(max_fit);
    let total_h = (base_h + (vis_rows as f32) * VOLUME_MIXER_ROW_H_DIP + 4.0).min(max_height_dip.max(260.0));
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
    hit_test_volume_popup_v2_ex(
        x_dip,
        y_dip,
        width_dip,
        height_dip,
        device_count,
        mixer_expanded,
        visible_sessions,
        scroll_offset,
        false,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn hit_test_volume_popup_v2_ex(
    x_dip: f32,
    y_dip: f32,
    width_dip: f32,
    height_dip: f32,
    device_count: usize,
    mixer_expanded: bool,
    visible_sessions: usize,
    scroll_offset: usize,
    open_from_bottom: bool,
) -> VolumePopupAction {
    let current_h = if mixer_expanded {
        height_dip
    } else {
        compute_volume_popup_height_dip_v2(device_count, false, 0, height_dip).0.min(height_dip)
    };
    let y_off = if open_from_bottom { (height_dip - current_h).max(0.0) } else { 0.0 };
    if y_dip < y_off || y_dip > y_off + current_h {
        return VolumePopupAction::None;
    }
    let y_dip = y_dip - y_off;
    let height_dip = current_h;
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
    RescanCtxShellExts,
    AddCustomShellExt,
    ResetCtxShellExts,
    SetCtxScopeFilter(u8),
    ToggleCtxShellExt(usize),
    DeleteCustomShellExt(usize),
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
    /// Scope filter for Tab 5 Shell Extension Manager: 0=全部, 1=桌面, 2=文件, 3=文件夹.
    pub ctx_scope_filter: u8,
    /// Discovered third-party & custom Shell extensions displayed in Tab 5.
    pub ctx_shell_exts: Vec<SettingsShellExtItem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsShellExtItem {
    pub id: String,
    pub label: String,
    pub scope_badge: String,
    pub enabled: bool,
    pub is_custom: bool,
}

/// Computes total scrollable content height (in DIP) for each unified Settings tab.
pub fn settings_tab_content_height(active_tab: usize, monitor_count: usize) -> f32 {
    settings_tab_content_height_ex(active_tab, monitor_count, 0)
}

/// Extended height calculation accounting for dynamic Shell extension rows in Tab 5.
pub fn settings_tab_content_height_ex(
    active_tab: usize,
    monitor_count: usize,
    ctx_ext_count: usize,
) -> f32 {
    match active_tab {
        0 => 3.0 * 64.0 + 14.0 + 38.0 + 16.0,
        1 => 3.0 * 64.0 + 12.0 + 24.0 + 42.0 + 28.0 + 16.0,
        2 => 64.0 + 4.0 * 50.0 + 12.0 + 38.0 + 16.0,
        3 => 54.0 + (monitor_count.clamp(1, 4) as f32) * 76.0 + 10.0 + 38.0 + 16.0,
        4 => 7.0 * 48.0 + 14.0 + 24.0 + 40.0 + 14.0 + 24.0 + 40.0 + 16.0,
        5 => {
            // Master toggle (50) + Builtin header (24) + 6 builtin rows (288)
            // + Toolbar (42) + Scope filter (44) + Ext header (24) + Ext rows
            50.0 + 24.0 + 6.0 * 48.0 + 42.0 + 44.0 + 24.0 + (ctx_ext_count.max(1) as f32) * 46.0 + 18.0
        }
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
    hit_test_settings_window_scrolled_ex(x_dip, y_dip, width_dip, height_dip, active_tab, scroll_y, 0)
}

pub fn hit_test_settings_window_scrolled_ex(
    x_dip: f32,
    y_dip: f32,
    width_dip: f32,
    height_dip: f32,
    active_tab: usize,
    scroll_y: f32,
    ctx_ext_count: usize,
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
            // Tab 5: Unified Context Menu & Shell Extension Manager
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
            // Action toolbar: [↻ 重新扫描] [+ 添加外部应用…] [恢复全部启用]
            let tools_top = list_top + 6.0 * 48.0 + 4.0;
            if y >= tools_top && y <= tools_top + 32.0 {
                let bw = ((cx1 - cx0 - 16.0) / 3.0).max(90.0);
                if x_dip >= cx0 && x_dip <= cx0 + bw {
                    return SettingsWinAction::RescanCtxShellExts;
                }
                let x1 = cx0 + bw + 8.0;
                if x_dip >= x1 && x_dip <= x1 + bw {
                    return SettingsWinAction::AddCustomShellExt;
                }
                let x2 = x1 + bw + 8.0;
                if x_dip >= x2 && x_dip <= cx1 {
                    return SettingsWinAction::ResetCtxShellExts;
                }
            }
            // Scope filter segmented bar: [全部 | 桌面 | 文件 | 文件夹]
            let scope_top = tools_top + 42.0;
            if y >= scope_top && y <= scope_top + 36.0 {
                let seg_w = (cx1 - cx0 - 8.0) / 4.0;
                for i in 0..4usize {
                    let sx0 = cx0 + 4.0 + (i as f32) * seg_w;
                    if x_dip >= sx0 && x_dip <= sx0 + seg_w {
                        return SettingsWinAction::SetCtxScopeFilter(i as u8);
                    }
                }
            }
            // Per-extension list (discovered third-party + custom apps)
            let ext_list_top = scope_top + 44.0 + 24.0;
            for i in 0..ctx_ext_count {
                let top = ext_list_top + (i as f32) * 46.0;
                if y >= top && y <= top + 40.0 {
                    if x_dip >= cx1 - 102.0 && x_dip <= cx1 - 64.0 {
                        return SettingsWinAction::DeleteCustomShellExt(i);
                    }
                    return SettingsWinAction::ToggleCtxShellExt(i);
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
    if luma_ui::flat_app::StartButton::new(bar_h_dip, false).hit_x(x_dip) {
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
    if luma_ui::flat_app::StartButton::new(bar_h_dip, false).hit_x(x_dip) {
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
    /// Calendar view: click header (`2026年12月` -> `2026年` -> `2020 - 2029`) to zoom out.
    CalZoomOut,
    /// Calendar view: previous month / year / decade (`▲`).
    CalPrev,
    /// Calendar view: next month / year / decade (`▼`).
    CalNext,
    /// Calendar view: jump straight back to Today.
    CalJumpToday,
    /// Calendar view: click a grid cell (0..41 in Day view, 0..15 in Month/Year view).
    CalCell(usize),
}

/// Interactive Windows 11-style calendar view state for the Clock Popup.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CalendarViewState {
    /// 0 = Day grid (7x6), 1 = Month grid (4x4), 2 = Year/Decade grid (4x4).
    pub view_mode: u8,
    pub view_year: i32,
    pub view_month: u32,
    pub today_year: i32,
    pub today_month: u32,
    pub today_day: u32,
    pub selected_year: i32,
    pub selected_month: u32,
    pub selected_day: u32,
    /// Vertical slide offset in DIP for smooth month/year/decade paging (`±30.0 -> 0.0`).
    pub anim_slide_y: f32,
    /// Center-anchored zoom scale for Day ↔ Month ↔ Decade drill transitions (`0.86..1.14 -> 1.0`).
    pub anim_zoom_scale: f32,
    /// Content opacity (`0.25..=1.0`) coupled to slide/zoom transition progress.
    pub anim_alpha: f32,
}

/// Computes smooth calendar grid opacity from active slide and zoom spring offsets.
#[inline]
pub fn cal_transition_alpha(slide_y: f32, zoom_scale: f32) -> f32 {
    let slide_norm = (slide_y.abs() / 32.0).clamp(0.0, 1.0);
    let zoom_norm = ((zoom_scale - 1.0).abs() / 0.15).clamp(0.0, 1.0);
    let active = slide_norm.max(zoom_norm);
    (1.0 - active * 0.65).clamp(0.30, 1.0)
}

pub const CLOCK_CALENDAR_HEIGHT_DIP: f32 = 390.0;

#[inline]
pub const fn cal_is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0)
}

#[inline]
pub const fn cal_days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => if cal_is_leap_year(year) { 29 } else { 28 },
        _ => 30,
    }
}

/// Sakamoto's algorithm returning Monday = 0 .. Sunday = 6.
#[inline]
pub const fn cal_weekday_mon0(year: i32, month: u32, day: u32) -> u32 {
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let m = if month < 1 { 1 } else if month > 12 { 12 } else { month };
    let y = if m < 3 { year - 1 } else { year };
    let sun0 = (y + y / 4 - y / 100 + y / 400 + T[(m - 1) as usize] + day as i32).rem_euclid(7) as u32;
    (sun0 + 6) % 7
}

#[inline]
pub const fn cal_prev_year_month(year: i32, month: u32) -> (i32, u32) {
    if month <= 1 { (year - 1, 12) } else { (year, month - 1) }
}

#[inline]
pub const fn cal_next_year_month(year: i32, month: u32) -> (i32, u32) {
    if month >= 12 { (year + 1, 1) } else { (year, month + 1) }
}

/// Converts civil Gregorian date to Julian Day Number for exact day-difference calculation.
#[inline]
pub const fn cal_to_jdn(year: i32, month: u32, day: u32) -> i64 {
    let y = year as i64;
    let m = month as i64;
    let d = day as i64;
    let a = (14 - m) / 12;
    let y2 = y + 4800 - a;
    let m2 = m + 12 * a - 3;
    d + (153 * m2 + 2) / 5 + 365 * y2 + y2 / 4 - y2 / 100 + y2 / 400 - 32045
}

/// Resolves slot `0..41` in the 7x6 Day grid to `(year, month, day, is_current_month)`.
pub fn cal_day_slot_date(view_year: i32, view_month: u32, slot: usize) -> (i32, u32, u32, bool) {
    let m = view_month.clamp(1, 12);
    let first_wd = cal_weekday_mon0(view_year, m, 1) as usize;
    let dim = cal_days_in_month(view_year, m) as usize;
    if slot < first_wd {
        let (py, pm) = cal_prev_year_month(view_year, m);
        let pdim = cal_days_in_month(py, pm) as usize;
        let d = pdim - (first_wd - 1 - slot);
        (py, pm, d as u32, false)
    } else if slot < first_wd + dim {
        let d = (slot - first_wd + 1) as u32;
        (view_year, m, d, true)
    } else {
        let (ny, nm) = cal_next_year_month(view_year, m);
        let d = (slot - first_wd - dim + 1) as u32;
        (ny, nm, d, false)
    }
}

/// Hit-tests the interactive Windows 11-style Calendar popup (`notif_mode == false`).
pub fn hit_test_clock_calendar(
    x_dip: f32,
    y_dip: f32,
    width_dip: f32,
    height_dip: f32,
    view_mode: u8,
) -> ClockPopupAction {
    let pad = CLOCK_POPUP_PAD_DIP;
    // Top today date subtitle (y = 36..60) -> Jump to Today
    if y_dip >= 36.0 && y_dip <= 60.0 && x_dip >= pad && x_dip <= width_dip - pad {
        return ClockPopupAction::CalJumpToday;
    }
    // Calendar nav bar (y = 68..102): [2026年12月] on left, [▲] [▼] on right
    if y_dip >= 68.0 && y_dip <= 102.0 {
        if x_dip >= width_dip - pad - 30.0 && x_dip <= width_dip - pad {
            return ClockPopupAction::CalNext;
        }
        if x_dip >= width_dip - pad - 64.0 && x_dip <= width_dip - pad - 34.0 {
            return ClockPopupAction::CalPrev;
        }
        if x_dip >= pad && x_dip <= width_dip - pad - 72.0 {
            return ClockPopupAction::CalZoomOut;
        }
        return ClockPopupAction::None;
    }
    // Grid area
    let inner_w = (width_dip - pad * 2.0).max(70.0);
    if view_mode == 0 {
        let grid_top = 128.0f32;
        let cell_w = inner_w / 7.0;
        let cell_h = 32.0f32;
        if x_dip >= pad && x_dip <= width_dip - pad && y_dip >= grid_top && y_dip < grid_top + 6.0 * cell_h {
            let col = ((x_dip - pad) / cell_w).floor() as usize;
            let row = ((y_dip - grid_top) / cell_h).floor() as usize;
            if col < 7 && row < 6 {
                return ClockPopupAction::CalCell(row * 7 + col);
            }
        }
    } else {
        let grid_top = 112.0f32;
        let cell_w = inner_w / 4.0;
        let cell_h = 51.0f32;
        if x_dip >= pad && x_dip <= width_dip - pad && y_dip >= grid_top && y_dip < grid_top + 4.0 * cell_h {
            let col = ((x_dip - pad) / cell_w).floor() as usize;
            let row = ((y_dip - grid_top) / cell_h).floor() as usize;
            if col < 4 && row < 4 {
                return ClockPopupAction::CalCell(row * 4 + col);
            }
        }
    }
    // Footer "回到今天" button (y = height_dip - 36 .. height_dip - 8)
    if y_dip >= height_dip - 36.0 && y_dip <= height_dip - 8.0 && x_dip >= width_dip - pad - 72.0 && x_dip <= width_dip - pad {
        return ClockPopupAction::CalJumpToday;
    }
    ClockPopupAction::None
}


/// Returns the exact rounded control rect `(x, y, w, h, radius)` for WaterRim clipping inside Clock Calendar popup.
pub fn clock_calendar_hit_surface_dip(
    x_dip: f32,
    y_dip: f32,
    width_dip: f32,
    height_dip: f32,
    view_mode: u8,
) -> Option<(f32, f32, f32, f32, f32)> {
    let pad = CLOCK_POPUP_PAD_DIP;
    let inner_w = (width_dip - pad * 2.0).max(120.0);
    if y_dip >= 68.0 && y_dip <= 102.0 {
        if x_dip >= width_dip - pad - 30.0 && x_dip <= width_dip - pad {
            return Some((width_dip - pad - 30.0, 70.0, 28.0, 30.0, 8.0));
        }
        if x_dip >= width_dip - pad - 64.0 && x_dip <= width_dip - pad - 34.0 {
            return Some((width_dip - pad - 64.0, 70.0, 28.0, 30.0, 8.0));
        }
        if x_dip >= pad && x_dip <= width_dip - pad - 72.0 {
            return Some((pad, 70.0, (inner_w - 72.0).max(40.0), 30.0, 8.0));
        }
        return None;
    }
    if view_mode == 0 {
        let grid_top = 128.0f32;
        let cell_w = inner_w / 7.0;
        let cell_h = 32.0f32;
        if x_dip >= pad && x_dip <= width_dip - pad && y_dip >= grid_top && y_dip < grid_top + 6.0 * cell_h {
            let col = ((x_dip - pad) / cell_w).floor() as usize;
            let row = ((y_dip - grid_top) / cell_h).floor() as usize;
            if col < 7 && row < 6 {
                return Some((pad + (col as f32) * cell_w + 2.0, grid_top + (row as f32) * cell_h + 2.0, (cell_w - 4.0).max(12.0), cell_h - 4.0, 8.0));
            }
        }
    } else {
        let grid_top = 112.0f32;
        let cell_w = inner_w / 4.0;
        let cell_h = 51.0f32;
        if x_dip >= pad && x_dip <= width_dip - pad && y_dip >= grid_top && y_dip < grid_top + 4.0 * cell_h {
            let col = ((x_dip - pad) / cell_w).floor() as usize;
            let row = ((y_dip - grid_top) / cell_h).floor() as usize;
            if col < 4 && row < 4 {
                return Some((pad + (col as f32) * cell_w + 3.0, grid_top + (row as f32) * cell_h + 3.0, (cell_w - 6.0).max(20.0), cell_h - 6.0, 10.0));
            }
        }
    }
    if y_dip >= height_dip - 36.0 && y_dip <= height_dip - 8.0 && x_dip >= width_dip - pad - 72.0 && x_dip <= width_dip - pad {
        return Some((width_dip - pad - 72.0, height_dip - 34.0, 72.0, 26.0, 9.0));
    }
    None
}

/// Returns the exact rounded control rect `(x, y, w, h, radius)` for WaterRim clipping inside Volume Popup.
#[allow(clippy::too_many_arguments)]
pub fn volume_popup_hit_surface_dip(
    x_dip: f32,
    y_dip: f32,
    width_dip: f32,
    height_dip: f32,
    device_count: usize,
    mixer_expanded: bool,
    visible_sessions: usize,
    open_from_bottom: bool,
) -> Option<(f32, f32, f32, f32, f32)> {
    let current_h = if mixer_expanded {
        height_dip
    } else {
        compute_volume_popup_height_dip_v2(device_count, false, 0, height_dip).0.min(height_dip)
    };
    let y_off = if open_from_bottom { (height_dip - current_h).max(0.0) } else { 0.0 };
    if y_dip < y_off || y_dip > y_off + current_h {
        return None;
    }
    let ly = y_dip - y_off;
    let pad = VOLUME_POPUP_PAD_DIP;
    let inner_w = (width_dip - pad * 2.0).max(120.0);
    if ly >= 8.0 && ly <= 38.0 && x_dip >= pad && x_dip <= pad + 28.0 {
        return Some((pad, y_off + 9.0, 26.0, 26.0, 7.0));
    }
    if ly >= 44.0 && ly <= 104.0 && x_dip >= pad + 4.0 && x_dip <= pad + 40.0 {
        return Some((pad + 4.0, y_off + 54.0, 34.0, 34.0, 9.0));
    }
    let dev_top = 122.0;
    let visible_dev = device_count.min(VOLUME_POPUP_MAX_DEVICES);
    for i in 0..visible_dev {
        let rt = dev_top + (i as f32) * VOLUME_POPUP_DEV_ROW_H_DIP;
        let rb = rt + VOLUME_POPUP_DEV_ROW_H_DIP - 4.0;
        if x_dip >= pad && x_dip <= width_dip - pad && ly >= rt && ly <= rb {
            return Some((pad, y_off + rt, inner_w, rb - rt, 9.0));
        }
    }
    let mixer_hdr_top = dev_top + (device_count.clamp(1, VOLUME_POPUP_MAX_DEVICES) as f32) * VOLUME_POPUP_DEV_ROW_H_DIP + 4.0;
    let mixer_hdr_bot = mixer_hdr_top + VOLUME_MIXER_HEADER_H_DIP - 4.0;
    if x_dip >= pad && x_dip <= width_dip - pad && ly >= mixer_hdr_top && ly <= mixer_hdr_bot {
        return Some((pad, y_off + mixer_hdr_top, inner_w, mixer_hdr_bot - mixer_hdr_top, 9.0));
    }
    if mixer_expanded && visible_sessions > 0 {
        let list_top = mixer_hdr_top + VOLUME_MIXER_HEADER_H_DIP + 2.0;
        for vi in 0..visible_sessions {
            let rt = list_top + (vi as f32) * VOLUME_MIXER_ROW_H_DIP;
            let rb = rt + VOLUME_MIXER_ROW_H_DIP - 4.0;
            if ly >= rt && ly <= rb && x_dip >= pad + 2.0 && x_dip <= pad + 36.0 {
                return Some((pad + 2.0, y_off + rt + 4.0, 32.0, 32.0, 8.0));
            }
        }
    }
    let foot_top = current_h - pad - 30.0;
    if x_dip >= pad && x_dip <= width_dip - pad && ly >= foot_top && ly <= foot_top + 30.0 {
        return Some((pad, y_off + foot_top, inner_w, 30.0, 10.0));
    }
    None
}

/// Returns the exact rounded control rect `(x, y, w, h, radius)` for WaterRim clipping inside Start Menu v2.
#[allow(clippy::too_many_arguments)]
pub fn sm2_hit_surface_dip(
    hit: StartMenu2Hit,
    tiles: &[StartMenu2TileVisual],
    has_clip: bool,
    scroll_y_dip: f32,
    alpha_prefix_y: &[f32],
    alpha_rows: &[StartMenu2AlphaRowVisual],
    power_show_hibernate: bool,
) -> Option<(f32, f32, f32, f32, f32)> {
    let pw = SM2_WIDTH_DIP;
    let ph = SM2_HEIGHT_DIP;
    let content_x = SM2_LEFT_X_DIP;
    let content_w = (pw - content_x - SM2_PAD_DIP).max(200.0);
    let search_top = SM2_PAD_DIP;
    let clip_top = search_top + SM2_SEARCH_H_DIP + 8.0;
    let body_top = if has_clip { clip_top + SM2_CLIP_H_DIP + 10.0 } else { clip_top + 2. };
    let body_h = (ph - body_top - SM2_PAD_DIP).max(120.0);
    let left_x = content_x;
    let left_w = SM2_LEFT_W_DIP;
    let right_x = left_x + left_w + SM2_COL_GAP_DIP;
    let right_w = (pw - SM2_PAD_DIP - right_x).max(120.0);
    match hit {
        StartMenu2Hit::None => None,
        StartMenu2Hit::RailAction(idx) => {
            let rects = compute_sm2_rail_rects_dip();
            rects.get(idx).map(|&(l, t, r, b)| (l, t, r - l, b - t, 10.0))
        }
        StartMenu2Hit::RightTab(ti) => {
            let r = *luma_ui::menu::start_frame::start_tabs(right_x, body_top).get(ti)?;
            Some((r.x, r.y, r.w, r.h, luma_ui::menu::start_frame::START_TAB_RADIUS))
        }
        StartMenu2Hit::PinnedTile(i) => {
            let tile_top = body_top + SM2_RIGHT_HDR_H_DIP + 8.0;
            let rects = compute_sm2_tile_rects_dip(tiles, right_x, tile_top, right_w);
            rects.get(i).map(|&(l, t, r, b)| (l, t, r - l, b - t, 12.0))
        }
        StartMenu2Hit::FileShortcut(i) => {
            let tile_top = body_top + SM2_RIGHT_HDR_H_DIP + 8.0;
            let rects = compute_sm2_file_shortcut_rects_dip(i + 1, right_x, tile_top, right_w);
            rects.get(i).map(|&(l, t, r, b)| (l, t, r - l, b - t, 10.0))
        }
        StartMenu2Hit::AlphaHeader(i)
        | StartMenu2Hit::AlphaFolder(i)
        | StartMenu2Hit::AlphaApp(i) => {
            let y0 = *alpha_prefix_y.get(i)?;
            let rh = if alpha_rows.get(i).is_some_and(|r| r.is_header) { SM2_HEADER_H_DIP } else { SM2_ROW_H_DIP };
            let rt = body_top + y0 - scroll_y_dip;
            Some((left_x, rt, left_w, rh - 2.0, 8.0))
        }
        StartMenu2Hit::AlphaJumpCell(ci) => {
            let col = ci % 4;
            let row = ci / 4;
            let gap = 6.0f32;
            let cw = (left_w - gap * 3.0) / 4.0;
            let ch = ((body_h - gap * 7.0) / 8.0).clamp(28.0, 44.0);
            Some((left_x + (col as f32) * (cw + gap), body_top + (row as f32) * (ch + gap), cw, ch, 8.0))
        }
        StartMenu2Hit::SearchResult(i) => {
            let row_h = 44.0f32;
            let rt = body_top + (i as f32) * row_h;
            Some((content_x, rt, content_w, row_h - 4.0, 10.0))
        }
        StartMenu2Hit::ClipboardAction(i) => {
            let bw = 82.0f32;
            let bx = content_x + content_w - 8.0 - ((i + 1) as f32) * (bw + 6.0);
            Some((bx, clip_top + 6.0, bw, SM2_CLIP_H_DIP - 12.0, 8.0))
        }
        StartMenu2Hit::PowerAction(pi) => {
            let (_, prows) = compute_sm2_power_menu_dip(power_show_hibernate);
            prows.get(pi).map(|&(l, t, r, b)| (l, t, r - l, b - t, 8.0))
        }
        StartMenu2Hit::FooterAction(fi) => {
            let footer_y = ph - SM2_FOOTER_H_DIP - 6.0;
            let bw = 96.0f32;
            let bx = content_x + (fi as f32) * (bw + 8.0);
            Some((bx, footer_y, bw, SM2_FOOTER_H_DIP - 4.0, 8.0))
        }
    }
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
    pub page_slide_x: f32,
    pub selected: bool,
    pub hover: f32,
    pub scale: f32,
    pub is_dragging: bool,
}

impl DesktopIconRenderItem {
    /// 位置未变时，文件夹内部翻页、悬停和异步图标也需要刷新。
    pub fn content_stamp(&self) -> u64 {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut stamp = DefaultHasher::new();
        self.icon_key.hash(&mut stamp);
        self.label.hash(&mut stamp);
        self.is_merge_target.hash(&mut stamp);
        self.is_dragging.hash(&mut stamp);
        if self.is_folder {
            self.page_slide_x.to_bits().hash(&mut stamp);
            self.is_resizing.hash(&mut stamp);
            self.resize_handle_hover.to_bits().hash(&mut stamp);
            self.is_renaming.hash(&mut stamp);
            self.rename_text.hash(&mut stamp);
            for child in &self.children {
                child.icon_key.hash(&mut stamp);
            }
            for hover in &self.child_hover_values {
                hover.to_bits().hash(&mut stamp);
            }
        }
        stamp.finish()
    }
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
    pub scroll_y_dip: f32,
    pub hovered_slot: Option<usize>,
    pub items: Vec<DesktopFolderChildVisual>,
}

/// Maximum vertical scroll offset (DIP) for an expanded Desktop Folder Overlay.
pub fn desktop_folder_overlay_max_scroll_dip(ov: &DesktopFolderOverlayVisual) -> f32 {
    let total_rows = ov.items.len().div_ceil(4);
    let content_h = (total_rows as f32) * 82.0;
    let viewport_h = (ov.h_dip - 46.0 - 12.0).max(82.0);
    (content_h - viewport_h).max(0.0)
}

/// Hit-tests the expanded smartphone-style Desktop Folder Overlay (accounting for `scroll_y_dip`).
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
    let grid_bottom = (ov.y_dip + ov.h_dip - 12.0).max(grid_top);
    let inner_w = (ov.w_dip - pad * 2.0).max(60.0);
    let cols = 4usize;
    let cell_w = inner_w / cols as f32;
    let cell_h = 82.0f32;
    if y_dip < grid_top || y_dip > grid_bottom || x_dip < ov.x_dip + pad || x_dip > ov.x_dip + ov.w_dip - pad {
        return None;
    }
    let c = (((x_dip - (ov.x_dip + pad)) / cell_w).floor() as usize).min(cols - 1);
    let r = ((y_dip - grid_top + ov.scroll_y_dip.max(0.0)) / cell_h).floor() as usize;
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

pub const CLOCK_POPUP_WIDTH_DIP: f32 = 340.0;
pub const CLOCK_NOTIF_SECTION_H_DIP: f32 = 232.0;
pub const CLOCK_POPUP_HEIGHT_DIP: f32 = 238.0 + CLOCK_NOTIF_SECTION_H_DIP;
pub const CLOCK_POPUP_PAD_DIP: f32 = 14.0;
/// Stage K r148: Windows 11 Notification Center dimensions (DIPs).
pub const NOTIF_CENTER_WIDTH_DIP: f32 = 376.0;
pub const NOTIF_CENTER_HEIGHT_DIP: f32 = 440.0;
/// Stage K r148: Top-right slide-in notification toast banner dimensions (DIPs).
pub const TOAST_BANNER_WIDTH_DIP: f32 = 368.0;
pub const TOAST_BANNER_HEIGHT_DIP: f32 = 92.0;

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
    if luma_ui::flat_app::StartButton::new(bar_h_dip, false).hit_x(x_dip) {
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

pub use luma_ui::tray_drag::TrayIconVisual;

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

pub use luma_ui::tray_drag::{
    TRAY_OVERFLOW_COLS, TRAY_OVERFLOW_CELL_DIP, TRAY_OVERFLOW_GAP_DIP, TRAY_OVERFLOW_PAD_DIP,
    TRAY_OVERFLOW_MAX_ITEMS, TRAY_OVERFLOW_WIDTH_DIP,
};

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

pub use luma_ui::tray_drag::TRAY_OVERFLOW_FOOTER_H_DIP;

pub fn compute_tray_overflow_height_dip(item_count: usize) -> f32 {
    luma_ui::tray_drag::content_height(item_count.min(TRAY_OVERFLOW_MAX_ITEMS))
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
    luma_ui::tray_drag::Drawer {
        rect: luma_ui::RectF::new(0., 0., width_dip, luma_ui::tray_drag::content_height(item_count)),
        progress: 1., bottom: false, scroll: 0.,
    }.hit(x_dip, y_dip, item_count)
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

/// 按投影后的可见宽度排列切换卡片和右侧预览。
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

    let slots = luma_ui::alt_tab::shelf(w, h, count).into_iter().map(|(r, col)| {
        AltTabCardSlot {
            left: r.x,
            top: r.y,
            right: r.right(),
            bottom: r.bottom(),
            thumb_rect: (r.x + 1., r.y + 1., r.right() - 1., r.bottom() - 1.),
            perspective_tilt: 1.,
            depth_rank: col,
        }
    }).collect();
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
    for i in 0..group_count.min(8) {
        if luma_ui::alt_tab::group_rect(w_dip, group_count, i).contains(x_dip, y_dip) {
            return AltTabHitTarget::GroupChip(i);
        }
    }
    let page = luma_ui::alt_tab::page(w_dip, h_dip, item_count, selected_idx);
    let (slots, hero) = compute_alttab_fullscreen_slots(w_dip, h_dip, page.len());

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
        let mat = build_d2d_perspective_y_matrix(pivot_x, cy, -luma_ui::alt_tab::TILT * s.perspective_tilt, luma_ui::alt_tab::CAMERA);
        let quad = [
            project_point_4x4(&mat, s.left, s.top),
            project_point_4x4(&mat, s.right, s.top),
            project_point_4x4(&mat, s.right, s.bottom),
            project_point_4x4(&mat, s.left, s.bottom),
        ];
        if point_in_quad(x_dip, y_dip, quad) {
            return AltTabHitTarget::WindowRow(page.start + i);
        }
    }
    // Secondary: strictly monotonic right-spine snapping inside the shelf row band so
    // sliding across thin/crowded cards never drops into dead gaps or jumps backward.
    let mut best_spine: Option<(usize, f32)> = None;
    for (i, s) in slots.iter().enumerate() {
        if y_dip >= s.top - 8.0 && y_dip <= s.bottom + 8.0 && (x_dip - s.right).abs() <= 8.0 {
            let dist = (x_dip - s.right).abs();
            if best_spine.map(|(_, d)| dist < d).unwrap_or(true) {
                best_spine = Some((i, dist));
            }
        }
    }
    if let Some((idx, _)) = best_spine {
        return AltTabHitTarget::WindowRow(page.start + idx);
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
    pub icon_key: Option<u64>,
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

pub use luma_ui::menu::start_frame::{StartMenu2Hit, StartMenuFrame};

/// Computes the 5 far-left Windows rail icon button rects in Start Menu DIP coordinates:
/// 左栏依次为账户、文件管理器、任务管理器、设置和电源。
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

/// Ordered power/session actions shown in the Start Menu Power flyout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sm2PowerAction {
    Sleep,
    Hibernate,
    Lock,
    Restart,
    Shutdown,
    RestartExplorer,
    SafeExit,
}

/// Returns the Start Menu Power flyout action list based on live Windows hibernate capability.
pub fn sm2_power_menu_actions(show_hibernate: bool) -> Vec<Sm2PowerAction> {
    if show_hibernate {
        vec![
            Sm2PowerAction::Sleep,
            Sm2PowerAction::Hibernate,
            Sm2PowerAction::Lock,
            Sm2PowerAction::Restart,
            Sm2PowerAction::Shutdown,
            Sm2PowerAction::RestartExplorer,
            Sm2PowerAction::SafeExit,
        ]
    } else {
        vec![
            Sm2PowerAction::Sleep,
            Sm2PowerAction::Lock,
            Sm2PowerAction::Restart,
            Sm2PowerAction::Shutdown,
            Sm2PowerAction::RestartExplorer,
            Sm2PowerAction::SafeExit,
        ]
    }
}

/// Computes the centered Power & Session dialog rect and its dynamic item rects inside Start Menu
/// (6 items normally, or 7 items when Windows hibernation is enabled on this system).
pub fn compute_sm2_power_menu_dip(
    show_hibernate: bool,
) -> ((f32, f32, f32, f32), Vec<(f32, f32, f32, f32)>) {
    let count = if show_hibernate { 7 } else { 6 };
    let mw = 232.0f32;
    let hdr_h = 30.0f32;
    let row_h = 34.0f32;
    let pad = 8.0f32;
    let mh = pad * 2.0 + hdr_h + row_h * (count as f32);
    let area_cx = (SM2_LEFT_X_DIP + SM2_WIDTH_DIP - SM2_PAD_DIP) * 0.5;
    let area_cy = SM2_HEIGHT_DIP * 0.5;
    let ml = (area_cx - mw * 0.5).round();
    let mt = (area_cy - mh * 0.5).round();
    let mb = mt + mh;
    let mut rows = Vec::with_capacity(count);
    for i in 0..count {
        let rt = mt + pad + hdr_h + (i as f32) * row_h;
        rows.push((ml + pad, rt + 1.0, ml + mw - pad, rt + row_h - 1.0));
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
    (0..count).map(|i| {
        let r = luma_ui::menu::start_frame::start_file_card(i, area_x, area_y, area_w);
        (r.x, r.y, r.right(), r.bottom())
    }).collect()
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
    /// Triggered by mouse click on Bottom-bar Start pill: anchored left-aligned above bottom Start pill, slides up from bottom edge.
    BottomStartButton,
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
        StartMenuSlideOrigin::BottomStartButton => {
            let x = start_anchor_x.clamp(work_left + 10, (work_right - w_px - 10).max(work_left + 10));
            let y = (dock_top - h_px - 12).clamp(work_top + 10, (work_bottom - h_px - 12).max(work_top + 10));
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
    luma_ui::start_tiles::layout(tiles.iter().map(|t| t.is_wide), pane_left, pane_top, pane_w)
        .into_iter().map(|r| (r.x, r.y, r.right(), r.y + r.h)).collect()
}

pub fn start_tile_scroll_limit(tiles: &[StartMenu2TileVisual], viewport: f32) -> f32 {
    let width = SM2_WIDTH_DIP - SM2_PAD_DIP - SM2_LEFT_X_DIP - SM2_LEFT_W_DIP - SM2_COL_GAP_DIP;
    let height = compute_sm2_tile_rects_dip(tiles, 0., 0., width).last().map_or(0., |r| r.3);
    (height - viewport + SM2_RIGHT_HDR_H_DIP + 8.).max(0.)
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
    let center = (left_x + left_w * 0.5, body_top + body_h * 0.5);
    base.map(|cell| luma_ui::menu::start_frame::letter_cell(cell, center, gt))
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
    power_show_hibernate: bool,
) -> StartMenu2Hit {
    if x_dip < 0.0 || x_dip > SM2_WIDTH_DIP || y_dip < 0.0 || y_dip > SM2_HEIGHT_DIP {
        return StartMenu2Hit::None;
    }
    // 0a. Inline Power flyout (topmost modal overlay inside Start Menu when open)
    if power_menu_open {
        let ((ml, mt, mr, mb), rows) = compute_sm2_power_menu_dip(power_show_hibernate);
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
        if gt > SM2_GRID_VISIBLE_THRESHOLD && (letter_grid_open || luma_ui::menu::start_frame::grid_owns_pointer(gt)) {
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
        use luma_ui::menu::start_frame::{start_control_contains, start_tabs, START_TAB_RADIUS, START_FILE_RADIUS};
        if y_dip <= body_top + SM2_RIGHT_HDR_H_DIP {
            return start_tabs(right_x, body_top).into_iter()
                .position(|r| start_control_contains(r, START_TAB_RADIUS, x_dip, y_dip))
                .map_or(StartMenu2Hit::None, StartMenu2Hit::RightTab);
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
                if start_control_contains(luma_ui::RectF::new(l, t, r - l, b - t), START_FILE_RADIUS, x_dip, y_dip) {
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

pub const DOCK_ITEM_WIDTH_DIP: f32 = 132.0;
pub const DOCK_ITEM_GAP_DIP: f32 = 8.0;
pub const DOCK_PAD_X_DIP: f32 = 12.0;
pub const DOCK_HEIGHT_DIP: f32 = 40.0;

/// Transparent overhead headroom above the compact Dock glass capsule so magnified
/// hovered icons pop cleanly above the Dock edge without clipping (macOS Dock style).
pub const DOCK_OVERFLOW_TOP_DIP: f32 = 22.0;
/// Visible glass capsule height of the slim compact Dock (also matched by Bottom 3-Island bar).
pub const COMPACT_DOCK_CAPSULE_HEIGHT_DIP: f32 = 44.0;
pub const COMPACT_DOCK_ITEM_WIDTH_DIP: f32 = 50.0;
pub const COMPACT_DOCK_ITEM_GAP_DIP: f32 = 5.0;
/// Total Dock window height = slim 44 DIP glass capsule + 22 DIP transparent pop-out headroom.
pub const COMPACT_DOCK_HEIGHT_DIP: f32 = COMPACT_DOCK_CAPSULE_HEIGHT_DIP + DOCK_OVERFLOW_TOP_DIP;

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
    let sum_p: f32 = presences.iter().map(|&p| p.clamp(0.0, 1.0)).sum::<f32>();
    let inner_w = (w - DOCK_PAD_X_DIP * 2.0).max(1.0);
    let total_gaps = (sum_p - 1.0).max(0.0) * gap;
    let max_unit = ((inner_w - total_gaps) / sum_p.max(0.05)).max(24.0);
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

/// Exact per-slot visual geometry produced by the real Luma Dock layout engine.
/// Shared by both `gpu-raw::render_dock_styled_ex` (live `shell-host` Dock) and `luma-ui-studio`
/// so the embedded preview uses 100% identical real Dock math (zero fake click-bounce).
#[derive(Debug, Clone, Copy)]
pub struct DockVisualSlot {
    pub visible: bool,
    pub presence: f32,
    pub cx: f32,
    pub left: f32,
    pub right: f32,
    pub card_top: f32,
    pub card_bottom: f32,
    pub icon_x: f32,
    pub icon_y: f32,
    pub icon_sz: f32,
}

// 详细按钮与系统最小化共用同一份槽位和图标位置。
pub fn detailed_dock_slots_dip<I>(
    items: I, canvas_w: f32, pill_w: f32, height: f32,
) -> impl Iterator<Item = DockVisualSlot>
where
    I: Iterator<Item = (f32, f32)> + Clone,
{
    let w = pill_w.clamp(100.0_f32.min(canvas_w), canvas_w);
    let mut sum = 0.0_f32;
    let mut gaps = 0.0_f32;
    for (i, (presence, _)) in items.clone().enumerate() {
        let p = presence.clamp(0., 1.);
        sum += p;
        if i != 0 { gaps += p; }
    }
    let inner = (w - DOCK_PAD_X_DIP * 2.).max(1.);
    let unit = ((inner - gaps * DOCK_ITEM_GAP_DIP) / sum.max(0.05)).max(24.);
    let mut cursor = (canvas_w - w) * 0.5 + DOCK_PAD_X_DIP;
    items.enumerate().map(move |(i, (presence, hover))| {
        let p = presence.clamp(0., 1.);
        if i != 0 { cursor += DOCK_ITEM_GAP_DIP * p; }
        let left = cursor;
        let span = unit * p;
        cursor += span;
        let lift = hover.clamp(0., 1.2) * 8. * p;
        let top = 6. - lift;
        let bottom = (height - 6. - lift * 0.4).max(14.);
        DockVisualSlot {
            visible: p >= 0.05 && span >= 8.,
            presence: p, cx: (left + cursor) * 0.5,
            left, right: cursor, card_top: top, card_bottom: bottom,
            icon_x: left + 9., icon_y: (top + bottom) * 0.5 - 9.,
            icon_sz: if cursor - left >= 44. { 18. } else { 0. },
        }
    })
}

// 在当前屏幕对齐图标像素中心和边长，动画期间保留连续位置。
pub fn dock_icon_rect(x: f32, y: f32, side: f32, dpi: f32, animated: bool) -> (f32, f32, f32) {
    if animated { return (x, y, side); }
    let scale = dpi.max(96.) / 96.;
    let pixels = (side * scale).round().max(1.);
    let aligned = |v: f32| (((v + side * 0.5) * scale - pixels * 0.5).round()) / scale;
    (aligned(x), aligned(y), pixels / scale)
}

pub fn compute_dock_visual_slots_dip(
    presences: &[f32],
    hover_lifts: &[f32],
    offset_xs: &[f32],
    canvas_w: f32,
    pill_w: f32,
    pill_h: f32,
    compact_mac: bool,
) -> Vec<DockVisualSlot> {
    let slot_rects = compute_dock_slot_rects_dip(presences, canvas_w, pill_w, compact_mac);
    let mut out = Vec::with_capacity(slot_rects.len());
    for (i, (slot_left, slot_w)) in slot_rects.into_iter().enumerate() {
        let p = presences.get(i).copied().unwrap_or(1.0).clamp(0.0, 1.0);
        if p < 0.04 || slot_w < 4.0 {
            out.push(DockVisualSlot {
                visible: false,
                presence: p,
                cx: slot_left + slot_w * 0.5,
                left: slot_left,
                right: slot_left + slot_w,
                card_top: 7.0,
                card_bottom: (pill_h - 7.0).max(35.0),
                icon_x: slot_left,
                icon_y: 7.0,
                icon_sz: 0.0,
            });
            continue;
        }
        let ht = hover_lifts.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.2) * p;
        let off_x = offset_xs.get(i).copied().unwrap_or(0.0);
        let capsule_top = (pill_h - COMPACT_DOCK_CAPSULE_HEIGHT_DIP).max(0.0);
        let capsule_h = (pill_h - capsule_top).max(28.0);
        let has_headroom = capsule_top >= 8.0;
        let lift = if has_headroom { ht * 16.0 } else { ht * 6.0 };
        let vis_scale = 0.65 + 0.35 * p;
        let mag = 1.0 + 0.56 * ht;
        let grow = slot_w * 0.16 * ht;
        let vis_w = (slot_w + grow) * vis_scale;
        let cx = slot_left + slot_w * 0.5 + off_x;
        let left = cx - vis_w * 0.5;
        let right = cx + vis_w * 0.5;
        // Hover highlight card stays neatly inside the slim glass capsule.
        let card_top = capsule_top + 4.0;
        let card_bottom = (pill_h - 5.0).max(card_top + 24.0);
        // Magnified icon scales smoothly (+56% at peak) and pops cleanly above the Dock capsule edge.
        let base_icon = (capsule_h - 14.0).clamp(24.0, 30.0);
        let max_icon = if has_headroom { 52.0 } else { (capsule_h - 4.0).max(24.0) };
        let icon_sz = (base_icon * vis_scale * mag).clamp(12.0, max_icon);
        let icon_x = cx - icon_sz * 0.5;
        let rest_cy = capsule_top + (capsule_h - 3.0) * 0.5;
        let icon_y = (rest_cy - lift - icon_sz * 0.5).max(1.0);
        out.push(DockVisualSlot {
            visible: true,
            presence: p,
            cx,
            left,
            right,
            card_top,
            card_bottom,
            icon_x,
            icon_y,
            icon_sz,
        });
    }
    out
}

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

pub const COMPACT_MIN_SLOT_WIDTH_DIP: f32 = 42.0;

/// Computes how many compact Dock slots fit within `max_width_dip` without crushing icons below 42 DIP.
pub fn max_compact_items_for_width(max_width_dip: f32) -> usize {
    let usable = (max_width_dip - DOCK_PAD_X_DIP * 2.0).max(COMPACT_MIN_SLOT_WIDTH_DIP);
    ((usable + COMPACT_DOCK_ITEM_GAP_DIP) / (COMPACT_MIN_SLOT_WIDTH_DIP + COMPACT_DOCK_ITEM_GAP_DIP))
        .floor()
        .max(1.0) as usize
}

/// Allocates pixel widths inside the Bottom 3-Island corridor `[corr_left, corr_right]` with Primary Dock priority.
pub fn allocate_bottom_corridor_widths(
    corr_w: i32,
    gap_px: i32,
    raw_primary_w: i32,
    proxy_widths: &[i32],
) -> (i32, Vec<i32>) {
    if proxy_widths.is_empty() {
        return (raw_primary_w.min(corr_w.max(120)), Vec::new());
    }
    let total_gaps = (proxy_widths.len() as i32) * gap_px;
    let total_proxies: i32 = proxy_widths.iter().sum();
    let total = raw_primary_w + total_proxies + total_gaps;
    if total <= corr_w {
        return (raw_primary_w, proxy_widths.to_vec());
    }
    let avail = (corr_w - total_gaps).max(120);
    let min_proxy = 96i32;
    let min_proxies_total = (proxy_widths.len() as i32) * min_proxy;
    let priority_cap = (avail - min_proxies_total).max((avail * 62) / 100);
    let primary_w = raw_primary_w
        .min(priority_cap)
        .max(120.min(avail))
        .min(avail);
    let rem = (avail - primary_w).max(0);
    let mut out = Vec::with_capacity(proxy_widths.len());
    if total_proxies <= 0 {
        let even = (rem / (proxy_widths.len() as i32).max(1)).max(1);
        out.resize(proxy_widths.len(), even);
    } else {
        let mut used = 0i32;
        for (i, &pw) in proxy_widths.iter().enumerate() {
            let alloc = if i + 1 == proxy_widths.len() {
                (rem - used).max(1)
            } else {
                (((pw as f32 / total_proxies as f32) * rem as f32).round() as i32)
                    .max(1)
                    .min((rem - used).max(1))
            };
            used += alloc;
            out.push(alloc);
        }
    }
    (primary_w, out)
}

pub fn dock_height_dip_styled(compact: bool) -> f32 {
    if compact { COMPACT_DOCK_HEIGHT_DIP } else { DOCK_HEIGHT_DIP }
}

/// In Bottom 3-Island mode, ALL Dock styles match `COMPACT_DOCK_HEIGHT_DIP` (56.0 DIP)
/// so Start Island, Dock(s), and Status Island stay 100% flush in height.
pub fn dock_height_dip_for_mode(compact: bool, bottom_bar: bool) -> f32 {
    if compact || bottom_bar { COMPACT_DOCK_HEIGHT_DIP } else { DOCK_HEIGHT_DIP }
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
        DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget,
        IDCompositionVisual, IDCompositionScaleTransform, IDCompositionEffectGroup,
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
        #[allow(dead_code)]
        clock_format: IDWriteTextFormat,
        #[allow(dead_code)]
        meta_format: IDWriteTextFormat,
        dock_format: IDWriteTextFormat,
        clock_stacked_time_format: IDWriteTextFormat,
        clock_stacked_date_format: IDWriteTextFormat,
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

                let clock_stacked_time_format = factory
                    .CreateTextFormat(
                        w!("Segoe UI Variable"),
                        None,
                        DWRITE_FONT_WEIGHT_SEMI_BOLD,
                        DWRITE_FONT_STYLE_NORMAL,
                        DWRITE_FONT_STRETCH_NORMAL,
                        13.0,
                        w!("en-US"),
                    )
                    .map_err(|e| GpuError::HResult(e.code().0 as u32))?;
                let _ = clock_stacked_time_format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
                let _ = clock_stacked_time_format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
                let _ = clock_stacked_time_format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);

                let clock_stacked_date_format = factory
                    .CreateTextFormat(
                        w!("Microsoft YaHei UI"),
                        None,
                        windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT_NORMAL,
                        DWRITE_FONT_STYLE_NORMAL,
                        DWRITE_FONT_STRETCH_NORMAL,
                        10.5,
                        w!("zh-CN"),
                    )
                    .map_err(|e| GpuError::HResult(e.code().0 as u32))?;
                let _ = clock_stacked_date_format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
                let _ = clock_stacked_date_format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
                let _ = clock_stacked_date_format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);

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
                    clock_stacked_time_format,
                    clock_stacked_date_format,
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
                let create = |kind, out: &mut Option<ID3D11Device>| D3D11CreateDevice(
                    None,
                    kind,
                    windows::Win32::Foundation::HMODULE::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    Some(&feature_levels),
                    D3D11_SDK_VERSION,
                    Some(out),
                    None,
                    None,
                );
                create(D3D_DRIVER_TYPE_HARDWARE, &mut d3d_device)
                .or_else(|e| {
                    eprintln!("[gpu] D3D11 hardware unavailable ({:?}), trying WARP", e.code());
                    create(windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP, &mut d3d_device)
                })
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

                // Unified LumaPalette::dark() cool slate + #60A5FA accent (matches luma-ui / Settings / Files)
                let pal = luma_ui::theme::LumaPalette::dark();
                let panel_bg_brush = brush(pal.sidebar_bg.r, pal.sidebar_bg.g, pal.sidebar_bg.b, 0.92)?;
                let text_brush = brush(pal.text_primary.r, pal.text_primary.g, pal.text_primary.b, super::DesignTokens::TEXT_PRIMARY_ALPHA)?;
                let muted_brush = brush(pal.text_secondary.r, pal.text_secondary.g, pal.text_secondary.b, 0.92)?;
                let accent_brush = brush(pal.accent.r, pal.accent.g, pal.accent.b, 0.96)?;
                let border_brush = brush(1.0, 1.0, 1.0, 0.10)?;
                let pill_bg_brush = brush(pal.card_bg.r, pal.card_bg.g, pal.card_bg.b, 0.72)?;
                let pill_active_brush = brush(pal.accent.r, pal.accent.g, pal.accent.b, 0.24)?;
                let pill_hover_brush = brush(pal.card_hover.r, pal.card_hover.g, pal.card_hover.b, 0.88)?;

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

    // 桌面纹理与图标缓存、窗口预览分开管理。
    #[derive(Clone)]
    pub struct DesktopTexture(ID2D1Bitmap1);

    pub struct DesktopBackground {
        pub color_ref: u32,
        pub texture: Option<DesktopTexture>,
        pub rect_px: [f32; 4],
        pub tile: bool,
    }

    /// Lightweight per-window SwapChain + DirectComposition visual bound to `SharedGpuEngine`.
    pub struct WindowSurface {
        pub flat: std::cell::RefCell<luma_ui::flat_app::Interaction>,
        pub hwnd: HWND,
        pub width_px: u32,
        pub height_px: u32,
        pub dpi: f32,
        swap_chain: IDXGISwapChain1,
        _target: Option<IDCompositionTarget>,
        _visual: IDCompositionVisual,
        shelf_effect: Option<(IDCompositionScaleTransform,IDCompositionEffectGroup)>,
        target_bitmap: ID2D1Bitmap1,
        dirty_ring: std::cell::RefCell<[Option<(i32, i32, i32, i32)>; 3]>,
        full_frames_needed: std::cell::Cell<u8>,
    }

    /// Process-wide single GPU engine shared across all monitor topbars and the bottom Dock.
    pub struct SharedGpuEngine {
        typo: TypographyResources,
        dev: SharedDeviceResources,
        luma_canvas: std::cell::RefCell<luma_ui::LumaCanvas>,
        device_gen: std::cell::Cell<u64>,
        icon_cache: std::cell::RefCell<std::collections::HashMap<u64, ID2D1Bitmap1>>,
        icon_gen: std::cell::RefCell<std::collections::HashMap<u64, u64>>,
        icon_order: std::cell::RefCell<std::collections::VecDeque<u64>>,
        icon_pixels: std::cell::RefCell<std::collections::HashMap<u64, (u32, u32, Vec<u8>)>>,
        pinned_icons: std::cell::RefCell<std::collections::HashSet<u64>>,
        backdrop_bitmap: std::cell::RefCell<Option<ID2D1Bitmap1>>,
        light_theme: std::cell::Cell<bool>,
        motion_level: std::cell::Cell<u8>,
        active_ripple: std::cell::Cell<Option<((f32, f32), f32)>>,
        open_from_bottom: std::cell::Cell<bool>,
        show_back_arrow: std::cell::Cell<bool>,
    }

    impl SharedGpuEngine {
        pub fn set_shelf_motion(&self, surface: &mut WindowSurface, p: f32, bar_bottom: Option<bool>, compact: f32) -> windows::core::Result<()> {
            self.set_shelf_transform(surface, p, bar_bottom, compact, 1.)
        }

        pub fn set_dwell_scale(&self, surface: &mut WindowSurface, scale: f32) -> windows::core::Result<()> {
            self.set_shelf_transform(surface, 0., None, 0., scale)
        }

        fn set_shelf_transform(&self, surface: &mut WindowSurface, p: f32, bar_bottom: Option<bool>, compact: f32, dwell: f32) -> windows::core::Result<()> {
            unsafe {
                let device = &self.dev.dcomp_device;
                if surface.shelf_effect.is_none() {
                    if p == 0.0 && compact == 0.0 && dwell == 1. { return Ok(()); }
                    let scale = device.CreateScaleTransform()?;
                    let fade = device.CreateEffectGroup()?;
                    surface._visual.SetTransform(&scale)?;
                    surface._visual.SetEffect(&fade)?;
                    surface.shelf_effect = Some((scale,fade));
                }
                if let Some((scale,fade)) = &surface.shelf_effect {
                    scale.SetCenterX2(if dwell < 1. { 0. } else { surface.width_px as f32 * 0.5 })?;
                    let s = luma_ui::edge_shelf::compact_scale(compact) * dwell;
                    let anchor_y = match bar_bottom {
                        Some(true) => surface.height_px as f32,
                        Some(false) => 0.,
                        None if dwell < 1. => surface.height_px as f32,
                        None => surface.height_px as f32 * 0.5,
                    };
                    scale.SetCenterY2(anchor_y)?;
                    // 状态栏的横向变换在各自绘制区内完成。
                    scale.SetScaleX2(if bar_bottom.is_some() { 1. } else { s * (1. - 0.24 * p) })?;
                    scale.SetScaleY2(s * (1.0 - 0.36 * p))?;
                    fade.SetOpacity2((1.0 - p * p) * (1.0 - 0.20 * compact))?;
                }
                device.Commit()
            }
        }

        pub fn new() -> Result<Self, GpuError> {
            let typo = TypographyResources::new()?;
            let dev = SharedDeviceResources::new()?;
            let luma_canvas = luma_ui::LumaCanvas::from_render_target(
                dev.d2d_factory
                    .cast()
                    .map_err(|e| GpuError::HResult(e.code().0 as u32))?,
                typo._dwrite_factory.clone(),
                dev.d2d_context
                    .cast()
                    .map_err(|e| GpuError::HResult(e.code().0 as u32))?,
            )
            .map_err(|e| GpuError::HResult(e.code().0 as u32))?;
            Ok(Self {
                typo,
                dev,
                luma_canvas: std::cell::RefCell::new(luma_canvas),
                device_gen: std::cell::Cell::new(1),
                icon_cache: std::cell::RefCell::new(std::collections::HashMap::new()),
                icon_gen: std::cell::RefCell::new(std::collections::HashMap::new()),
                icon_order: std::cell::RefCell::new(std::collections::VecDeque::new()),
                icon_pixels: std::cell::RefCell::new(std::collections::HashMap::new()),
                pinned_icons: std::cell::RefCell::new(std::collections::HashSet::new()),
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
            let _ = self.recreate_device_with_report()?;
            Ok(())
        }

        /// Rebuilds the shared GPU device and returns `(reupload_ok, reupload_fail, new_gen, failed_key_hr)`.
        pub fn recreate_device_with_report(
            &mut self,
        ) -> Result<(usize, usize, u64, Vec<(u64, u32)>), GpuError> {
            self.dev = SharedDeviceResources::new()?;
            let rebuilt_luma = luma_ui::LumaCanvas::from_render_target(
                self.dev
                    .d2d_factory
                    .cast()
                    .map_err(|e| GpuError::HResult(e.code().0 as u32))?,
                self.typo._dwrite_factory.clone(),
                self.dev
                    .d2d_context
                    .cast()
                    .map_err(|e| GpuError::HResult(e.code().0 as u32))?,
            )
            .map_err(|e| GpuError::HResult(e.code().0 as u32))?;
            *self.luma_canvas.borrow_mut() = rebuilt_luma;
            let next_gen = self.device_gen.get().wrapping_add(1).max(1);
            self.device_gen.set(next_gen);
            // Drop stale ID2D1Bitmap1 handles bound to the old D2D1DeviceContext
            // and re-upload every cached icon from CPU backing memory immediately.
            self.icon_cache.borrow_mut().clear();
            self.icon_gen.borrow_mut().clear();
            *self.backdrop_bitmap.borrow_mut() = None;
            let snapshot: Vec<(u64, u32, u32, Vec<u8>)> = self
                .icon_pixels
                .borrow()
                .iter()
                .map(|(&k, (w, h, px))| (k, *w, *h, px.clone()))
                .collect();
            let mut ok_count = 0usize;
            let mut failed: Vec<(u64, u32)> = Vec::new();
            for (k, w, h, px) in snapshot {
                match self.upload_icon_bitmap_only(k, w, h, &px) {
                    Ok(()) => ok_count += 1,
                    Err(hr) => failed.push((k, hr)),
                }
            }
            if self.light_theme.get() {
                self.set_light_theme(true);
            }
            let fail_count = failed.len();
            Ok((ok_count, fail_count, next_gen, failed))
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
                    flat: Default::default(),
                    hwnd,
                    width_px: width_px.max(1),
                    height_px: height_px.max(1),
                    dpi: dpi.max(96.0),
                    swap_chain,
                    _target: Some(target),
                    _visual: visual,
                    shelf_effect: None,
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


        pub fn clear_backdrop(&self) {
            *self.backdrop_bitmap.borrow_mut() = None;
        }

        pub fn retain_pinned_icons(&self, keep: impl Fn(u64) -> bool) {
            let mut pixels = self.icon_pixels.borrow_mut();
            let mut cache = self.icon_cache.borrow_mut();
            let mut gens = self.icon_gen.borrow_mut();
            // 解除托盘固定后仍允许桌面和开始菜单复用同一内容键。
            let mut order = self.icon_order.borrow_mut();
            self.pinned_icons.borrow_mut().retain(|&key| {
                if keep(key) { return true; }
                if pixels.contains_key(&key) {
                    for old in super::plan_icon_cache_evictions(order.len(), &mut order, super::MAX_GPU_ICON_CACHE) {
                        pixels.remove(&old);
                        cache.remove(&old);
                        gens.remove(&old);
                    }
                    order.push_back(key);
                }
                false
            });
        }

        pub fn device_generation(&self) -> u64 {
            self.device_gen.get()
        }

        /// Returns true if `key` currently has a live D2D bitmap in GPU `icon_cache`
        /// matching the current `device_gen`.
        pub fn has_icon_key(&self, key: u64) -> bool {
            self.icon_cache.borrow().contains_key(&key)
                && self.icon_gen.borrow().get(&key).copied() == Some(self.device_gen.get())
        }

        /// Self-healing fast path: if `key` is missing from GPU `icon_cache` (or bound to a stale
        /// device generation) but CPU backing `icon_pixels` still has it, immediately re-uploads
        /// to GPU without re-running OS icon extraction.
        /// Returns:
        /// - `Ok(false)`: already live on current GPU device generation (no work done)
        /// - `Ok(true)`: successfully re-uploaded from CPU `icon_pixels`
        /// - `Err(0)`: not present in CPU `icon_pixels` (caller must re-extract)
        /// - `Err(hr)`: re-upload failed with Win32/D2D HRESULT `hr`
        pub fn ensure_icon_uploaded(&self, key: u64) -> Result<bool, u32> {
            if self.has_icon_key(key) {
                return Ok(false);
            }
            let backing = self
                .icon_pixels
                .borrow()
                .get(&key)
                .map(|(w, h, px)| (*w, *h, px.clone()));
            if let Some((w, h, px)) = backing {
                self.upload_icon_bitmap_only(key, w, h, &px)?;
                Ok(true)
            } else {
                Err(0)
            }
        }

        /// Returns `(gpu_bitmaps, cpu_backing_pixels, pinned_count)` for diagnostic logging.
        pub fn icon_cache_counts(&self) -> (usize, usize, usize) {
            (
                self.icon_cache.borrow().len(),
                self.icon_pixels.borrow().len(),
                self.pinned_icons.borrow().len(),
            )
        }

        /// Uploads a pinned Dock/Tray icon (never added to FIFO eviction queue) and returns
        /// `Ok(true)` on fresh upload, `Ok(false)` if already valid at current `device_gen`,
        /// or `Err(hr)` with the D2D `CreateBitmap` HRESULT on failure.
        pub fn upload_pinned_icon_bgra_detailed(
            &self,
            key: u64,
            width: u32,
            height: u32,
            bgra_premul: &[u8],
        ) -> Result<bool, u32> {
            if !super::exact_icon_buffer(width, height, bgra_premul.len()) {
                return Err(0x8007_0057);
            }
            if self.pinned_icons.borrow_mut().insert(key) {
                self.icon_order.borrow_mut().retain(|k| *k != key);
            }
            let same = super::matches_icon_backing(self.icon_pixels.borrow().get(&key), width, height, bgra_premul);
            if !same {
                self.icon_pixels.borrow_mut().insert(key, (width, height, bgra_premul.to_vec()));
                self.icon_gen.borrow_mut().remove(&key);
                self.icon_cache.borrow_mut().remove(&key);
            } else if self.has_icon_key(key) {
                return Ok(false);
            }
            self.upload_icon_bitmap_only(key, width, height, bgra_premul)?;
            Ok(true)
        }

        /// Uploads a pinned Dock/Tray icon that is NEVER added to the evictable FIFO queue,
        /// guaranteeing Dock & Tray icons cannot be evicted by Start Menu / Desktop / Thumbnail uploads.
        pub fn upload_pinned_icon_bgra(&self, key: u64, width: u32, height: u32, bgra_premul: &[u8]) -> bool {
            self.upload_pinned_icon_bgra_detailed(key, width, height, bgra_premul).is_ok()
        }

        // 仅复用本代设备上尺寸和内容均匹配的位图。
        pub fn upload_icon_bgra(&self, key: u64, width: u32, height: u32, bgra_premul: &[u8]) -> bool {
            if !super::exact_icon_buffer(width, height, bgra_premul.len()) { return false; }
            if self.has_icon_key(key)
                && super::matches_icon_backing(self.icon_pixels.borrow().get(&key), width, height, bgra_premul)
            {
                return true;
            }
            self.icon_order.borrow_mut().retain(|&k| k != key);
            {
                let mut cache = self.icon_cache.borrow_mut();
                let mut gens = self.icon_gen.borrow_mut();
                let mut order = self.icon_order.borrow_mut();
                let mut pixels = self.icon_pixels.borrow_mut();
                let pinned = self.pinned_icons.borrow();
                for evict_key in super::plan_icon_cache_evictions(order.len(), &mut order, super::MAX_GPU_ICON_CACHE) {
                    if !pinned.contains(&evict_key) {
                        cache.remove(&evict_key);
                        gens.remove(&evict_key);
                        pixels.remove(&evict_key);
                    }
                }
            }
            if self.upload_icon_bitmap_only(key, width, height, bgra_premul).is_ok() {
                if !self.pinned_icons.borrow().contains(&key) {
                    self.icon_order.borrow_mut().push_back(key);
                }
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
        ) -> Result<(), u32> {
            if !super::exact_icon_buffer(width, height, bgra_premul.len()) { return Err(0x8007_0057); }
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
                match self.dev.d2d_context.CreateBitmap(
                    D2D_SIZE_U { width, height },
                    Some(bgra_premul.as_ptr() as *const std::ffi::c_void),
                    width * 4,
                    &props,
                ) {
                    Ok(bmp) => {
                        self.icon_cache.borrow_mut().insert(key, bmp);
                        self.icon_gen.borrow_mut().insert(key, self.device_gen.get());
                        Ok(())
                    }
                    Err(e) => Err(e.code().0 as u32),
                }
            }
        }

        /// 同步移除预览的纹理和 CPU 像素副本。
        pub fn discard_window_tex(&self, key: u64) {
            self.icon_cache.borrow_mut().remove(&key);
            self.icon_gen.borrow_mut().remove(&key);
            self.icon_pixels.borrow_mut().remove(&key);
            self.icon_order.borrow_mut().retain(|&k| k != key);
        }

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
            let already = self.has_icon_key(key);
            if !already {
                let mut cache = self.icon_cache.borrow_mut();
                let mut gens = self.icon_gen.borrow_mut();
                let mut order = self.icon_order.borrow_mut();
                let mut pixels = self.icon_pixels.borrow_mut();
                let pinned = self.pinned_icons.borrow();
                for evict_key in super::plan_icon_cache_evictions(order.len(), &mut order, super::MAX_GPU_ICON_CACHE) {
                    if !pinned.contains(&evict_key) {
                        cache.remove(&evict_key);
                        gens.remove(&evict_key);
                        pixels.remove(&evict_key);
                    }
                }
            }
            if self.upload_icon_bitmap_only(key, width, height, bgra_premul).is_ok() {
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
                    let pal = luma_ui::theme::LumaPalette::light();
                    self.dev.panel_bg_brush.SetColor(&D2D1_COLOR_F { r: pal.sidebar_bg.r, g: pal.sidebar_bg.g, b: pal.sidebar_bg.b, a: 0.94 });
                    self.dev.text_brush.SetColor(&D2D1_COLOR_F { r: pal.text_primary.r, g: pal.text_primary.g, b: pal.text_primary.b, a: 0.96 });
                    self.dev.muted_brush.SetColor(&D2D1_COLOR_F { r: pal.text_secondary.r, g: pal.text_secondary.g, b: pal.text_secondary.b, a: 0.92 });
                    self.dev.accent_brush.SetColor(&D2D1_COLOR_F { r: pal.accent.r, g: pal.accent.g, b: pal.accent.b, a: 0.96 });
                    self.dev.border_brush.SetColor(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.14 });
                    self.dev.pill_bg_brush.SetColor(&D2D1_COLOR_F { r: pal.card_bg.r, g: pal.card_bg.g, b: pal.card_bg.b, a: 0.78 });
                    self.dev.pill_active_brush.SetColor(&D2D1_COLOR_F { r: pal.accent.r, g: pal.accent.g, b: pal.accent.b, a: 0.18 });
                    self.dev.pill_hover_brush.SetColor(&D2D1_COLOR_F { r: pal.card_hover.r, g: pal.card_hover.g, b: pal.card_hover.b, a: 0.90 });
                } else {
                    let pal = luma_ui::theme::LumaPalette::dark();
                    self.dev.panel_bg_brush.SetColor(&D2D1_COLOR_F { r: pal.sidebar_bg.r, g: pal.sidebar_bg.g, b: pal.sidebar_bg.b, a: 0.92 });
                    self.dev.text_brush.SetColor(&D2D1_COLOR_F { r: pal.text_primary.r, g: pal.text_primary.g, b: pal.text_primary.b, a: super::DesignTokens::TEXT_PRIMARY_ALPHA });
                    self.dev.muted_brush.SetColor(&D2D1_COLOR_F { r: pal.text_secondary.r, g: pal.text_secondary.g, b: pal.text_secondary.b, a: 0.92 });
                    self.dev.accent_brush.SetColor(&D2D1_COLOR_F { r: pal.accent.r, g: pal.accent.g, b: pal.accent.b, a: 0.96 });
                    self.dev.border_brush.SetColor(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.10 });
                    self.dev.pill_bg_brush.SetColor(&D2D1_COLOR_F { r: pal.card_bg.r, g: pal.card_bg.g, b: pal.card_bg.b, a: 0.72 });
                    self.dev.pill_active_brush.SetColor(&D2D1_COLOR_F { r: pal.accent.r, g: pal.accent.g, b: pal.accent.b, a: 0.24 });
                    self.dev.pill_hover_brush.SetColor(&D2D1_COLOR_F { r: pal.card_hover.r, g: pal.card_hover.g, b: pal.card_hover.b, a: 0.88 });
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
            let _ = min_opacity;
            let pal = luma_ui::theme::LumaPalette::for_dark_mode(!light);
            let base_stops = [
                D2D1_GRADIENT_STOP { position: 0.0, color: D2D1_COLOR_F { r: pal.window_bg.r, g: pal.window_bg.g, b: pal.window_bg.b, a: a } },
                D2D1_GRADIENT_STOP { position: 0.50, color: D2D1_COLOR_F { r: pal.window_bg.r, g: pal.window_bg.g, b: pal.window_bg.b, a: a } },
                D2D1_GRADIENT_STOP { position: 1.0, color: D2D1_COLOR_F { r: pal.window_bg.r, g: pal.window_bg.g, b: pal.window_bg.b, a: a } },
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
        #[inline]
        fn current_palette(&self) -> luma_ui::theme::LumaPalette {
            if self.light_theme.get() {
                luma_ui::theme::LumaPalette::light()
            } else {
                luma_ui::theme::LumaPalette::dark()
            }
        }

        #[inline]
        fn draw_icon_with_brush(&self, icon: luma_ui::icons::LumaIcon, cx: f32, cy: f32, sz: f32, brush: &ID2D1SolidColorBrush) {
            unsafe {
                let c = brush.GetColor();
                let col = luma_ui::theme::Rgba::new(c.r, c.g, c.b, c.a);
                luma_ui::icons::d2d::draw_icon(&self.dev.d2d_context, brush, icon, cx, cy, sz, col);
            }
        }

        fn draw_ethernet_icon(&self, cx: f32, cy: f32, sz: f32, brush: &ID2D1SolidColorBrush) {
            self.draw_icon_with_brush(luma_ui::icons::LumaIcon::Ethernet, cx, cy, sz, brush);
        }

        fn draw_wifi_icon(&self, cx: f32, cy: f32, sz: f32, brush: &ID2D1SolidColorBrush) {
            self.draw_icon_with_brush(luma_ui::icons::LumaIcon::Wifi, cx, cy, sz, brush);
        }

        /// Draws a crisp vector Bluetooth rune centered at `(cx, cy)` with size `sz` DIP via `luma-ui`.
        unsafe fn draw_bluetooth_icon(&self, cx: f32, cy: f32, sz: f32, brush: &ID2D1SolidColorBrush) {
            self.draw_icon_with_brush(luma_ui::icons::LumaIcon::Bluetooth, cx, cy, sz, brush);
        }

        /// Draws a crisp vector chevron (`up=true` -> `^`, `up=false` -> `v`).
        /// Draws a crisp, optically centered vector touch-keyboard icon at `(cx, cy)`.
        unsafe fn draw_keyboard_icon(&self, cx: f32, cy: f32, sz: f32, brush: &ID2D1SolidColorBrush) {
            let dc = &self.dev.d2d_context;
            let kw = (sz * 1.04).max(12.0);
            let kh = (sz * 0.68).max(8.5);
            let l = cx - kw * 0.5;
            let t = cy - kh * 0.5;
            let r = cx + kw * 0.5;
            let b = cy + kh * 0.5;
            let frame = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F { left: l, top: t, right: r, bottom: b },
                radiusX: 2.0,
                radiusY: 2.0,
            };
            let pt = |x: f32, y: f32| {
                let mut p = D2D1_ELLIPSE::default().point;
                p.X = x;
                p.Y = y;
                p
            };
            unsafe {
                dc.DrawRoundedRectangle(&frame, brush, 1.25, None);
                let y1 = t + kh * 0.30;
                for i in 0..4 {
                    let kx = l + kw * (0.20 + (i as f32) * 0.20);
                    dc.DrawLine(pt(kx - 0.85, y1), pt(kx + 0.85, y1), brush, 1.25, None);
                }
                let y2 = t + kh * 0.54;
                for i in 0..3 {
                    let kx = l + kw * (0.28 + (i as f32) * 0.22);
                    dc.DrawLine(pt(kx - 0.85, y2), pt(kx + 0.85, y2), brush, 1.25, None);
                }
                let y3 = t + kh * 0.77;
                dc.DrawLine(pt(cx - kw * 0.22, y3), pt(cx + kw * 0.22, y3), brush, 1.25, None);
            }
        }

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
            let pal = self.current_palette();
            unsafe {
                if st.disabled {
                    if let Ok(db) = dc.CreateSolidColorBrush(&pal.card_bg.with_alpha(0.28).to_d2d(), None) {
                        dc.FillRoundedRectangle(&draw_rc, &db);
                    }
                    return;
                }
                if st.pressed && st.hovered {
                    if let Ok(pb) = dc.CreateSolidColorBrush(&pal.accent_soft.to_d2d(), None) {
                        dc.FillRoundedRectangle(&draw_rc, &pb);
                    }
                    if let Ok(hb) = dc.CreateSolidColorBrush(&pal.card_border_hover.to_d2d(), None) {
                        dc.DrawRoundedRectangle(&draw_rc, &hb, 1.0, None);
                    }
                } else if st.hovered {
                    if let Ok(fb) = dc.CreateSolidColorBrush(&pal.card_hover.to_d2d(), None) {
                        dc.FillRoundedRectangle(&draw_rc, &fb);
                    }
                    if let Ok(hb) = dc.CreateSolidColorBrush(&pal.card_border_hover.with_alpha(pal.card_border_hover.a * 0.85).to_d2d(), None) {
                        dc.DrawRoundedRectangle(&draw_rc, &hb, 1.0, None);
                    }
                }
                if st.focused {
                    if let Ok(fb) = dc.CreateSolidColorBrush(&pal.accent.with_alpha(0.95).to_d2d(), None) {
                        dc.DrawRoundedRectangle(&draw_rc, &fb, 1.5, None);
                    }
                }
            }
        }

        /// Refined neutral translucent glass hover pill + soft proximity edge shimmer for Topbar
        /// tray icons and controls (replaces harsh hard-cut blue hover boxes).
        unsafe fn draw_topbar_hover_pill(
            &self,
            rc: &D2D1_ROUNDED_RECT,
            hover_t: f32,
            pressed: bool,
        ) {
            let t = hover_t.clamp(0.0, 1.0);
            if t <= 0.005 {
                return;
            }
            let dc = &self.dev.d2d_context;
            let light = self.light_theme.get();
            let fill_col = if light {
                D2D1_COLOR_F {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: (0.07 + if pressed { 0.045 } else { 0.0 }) * t,
                }
            } else {
                D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: (0.10 + if pressed { 0.055 } else { 0.0 }) * t,
                }
            };
            let border_col = if light {
                D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.12 * t }
            } else {
                D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.14 * t }
            };
            unsafe {
                if let Ok(fb) = dc.CreateSolidColorBrush(&fill_col, None) {
                    dc.FillRoundedRectangle(rc, &fb);
                }
                if let Ok(bb) = dc.CreateSolidColorBrush(&border_col, None) {
                    dc.DrawRoundedRectangle(rc, &bb, 0.85, None);
                }
                let pal = self.current_palette();
                let lc = self.luma_canvas.borrow();
                let r_ui = luma_ui::RectF::new(
                    rc.rect.left,
                    rc.rect.top,
                    (rc.rect.right - rc.rect.left).max(2.0),
                    (rc.rect.bottom - rc.rect.top).max(2.0),
                );
                lc.draw_proximity_reveal(r_ui, rc.radiusX, &pal, t * 0.85, false);
            }
        }

        /// Draws either a Windows 11-style 2-line stacked clock (`time\ndate`) or single-line clock
        /// cleanly centered inside `rect` without clipping.
        unsafe fn draw_clock_label_in_rect(&self, label: &str, rect: &D2D_RECT_F) {
            let dc = &self.dev.d2d_context;
            unsafe {
                if let Some((line1, line2)) = label.split_once('\n') {
                    let h = (rect.bottom - rect.top).max(20.0);
                    let mid = rect.top + h * 0.5;
                    let top_rc = D2D_RECT_F {
                        left: rect.left,
                        top: (rect.top - 1.5).max(0.0),
                        right: rect.right,
                        bottom: mid + 0.5,
                    };
                    let bot_rc = D2D_RECT_F {
                        left: rect.left,
                        top: mid - 1.0,
                        right: rect.right,
                        bottom: rect.bottom + 1.5,
                    };
                    let l1_u16: Vec<u16> = line1.encode_utf16().collect();
                    let l2_u16: Vec<u16> = line2.encode_utf16().collect();
                    dc.DrawText(
                        &l1_u16,
                        &self.typo.clock_stacked_time_format,
                        &top_rc,
                        &self.dev.text_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                    let pal = self.current_palette();
                    let date_col = pal.text_primary.with_alpha(0.84).to_d2d();
                    if let Ok(date_br) = dc.CreateSolidColorBrush(&date_col, None) {
                        dc.DrawText(
                            &l2_u16,
                            &self.typo.clock_stacked_date_format,
                            &bot_rc,
                            &date_br,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    } else {
                        dc.DrawText(
                            &l2_u16,
                            &self.typo.clock_stacked_date_format,
                            &bot_rc,
                            &self.dev.muted_brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                } else {
                    let lbl_u16: Vec<u16> = label.encode_utf16().collect();
                    dc.DrawText(
                        &lbl_u16,
                        &self.typo.dock_format,
                        rect,
                        &self.dev.text_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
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
            let pal = self.current_palette();
            unsafe {
                let motion_off = self.motion_level.get() == 0;
                let (fill_col, border_col, stroke_w) = if pressed && hovered {
                    (
                        if active { pal.accent.with_alpha(0.32) } else { pal.accent_soft },
                        pal.card_border_hover,
                        if motion_off { 1.2 } else { 0.95 },
                    )
                } else if hovered {
                    (
                        if active { pal.accent_soft } else { pal.card_hover },
                        pal.card_border_hover,
                        if motion_off { 1.1 } else { 0.9 },
                    )
                } else if active {
                    (
                        pal.accent_soft,
                        pal.accent.with_alpha(0.45),
                        0.95,
                    )
                } else {
                    (
                        pal.card_bg,
                        pal.card_border,
                        0.85,
                    )
                };
                if let Ok(fb) = dc.CreateSolidColorBrush(&fill_col.to_d2d(), None) {
                    dc.FillRoundedRectangle(&draw_rc, &fb);
                }
                if let Ok(rb) = dc.CreateSolidColorBrush(&border_col.to_d2d(), None) {
                    dc.DrawRoundedRectangle(&draw_rc, &rb, stroke_w, None);
                }
                if !motion_off {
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
        #[allow(dead_code)]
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
                    "wifi" => { self.draw_icon_with_brush(luma_ui::icons::LumaIcon::Wifi, cx, cy, sz, brush); true }
                    "bluetooth" => { self.draw_icon_with_brush(luma_ui::icons::LumaIcon::Bluetooth, cx, cy, sz, brush); true }
                    "ethernet" => { self.draw_icon_with_brush(luma_ui::icons::LumaIcon::Ethernet, cx, cy, sz, brush); true }
                    "usb" => { self.draw_icon_with_brush(luma_ui::icons::LumaIcon::Usb, cx, cy, sz, brush); true }
                    "back" => { self.draw_icon_with_brush(luma_ui::icons::LumaIcon::Back, cx, cy, sz, brush); true }
                    "search" => { self.draw_icon_with_brush(luma_ui::icons::LumaIcon::Search, cx, cy, sz, brush); true }
                    "edit" => { self.draw_icon_with_brush(luma_ui::icons::LumaIcon::Rename, cx, cy, sz, brush); true }
                    "volume" => { self.draw_icon_with_brush(luma_ui::icons::LumaIcon::Volume, cx, cy, sz, brush); true }
                    "volume_muted" => { self.draw_icon_with_brush(luma_ui::icons::LumaIcon::VolumeMuted, cx, cy, sz, brush); true }
                    "night_light" => { self.draw_icon_with_brush(luma_ui::icons::LumaIcon::FocusMoon, cx, cy, sz, brush); true }
                    "energy_saver" => { self.draw_icon_with_brush(luma_ui::icons::LumaIcon::Battery, cx, cy, sz, brush); true }
                    "mic" => { self.draw_icon_with_brush(luma_ui::icons::LumaIcon::Mic, cx, cy, sz, brush); true }
                    "screenshot" => { self.draw_icon_with_brush(luma_ui::icons::LumaIcon::Cut, cx, cy, sz, brush); true }
                    "cast" => { self.draw_icon_with_brush(luma_ui::icons::LumaIcon::Monitor, cx, cy, sz, brush); true }
                    "settings" => { self.draw_icon_with_brush(luma_ui::icons::LumaIcon::Settings, cx, cy, sz, brush); true }
                    "airplane" => {
                        dc.DrawLine(pt(cx - r * 0.70, cy), pt(cx + r * 0.72, cy), brush, sw + 0.1, None);
                        dc.DrawLine(pt(cx + r * 0.10, cy), pt(cx - r * 0.22, cy - r * 0.68), brush, sw, None);
                        dc.DrawLine(pt(cx + r * 0.10, cy), pt(cx - r * 0.22, cy + r * 0.68), brush, sw, None);
                        dc.DrawLine(pt(cx - r * 0.52, cy), pt(cx - r * 0.72, cy - r * 0.34), brush, sw, None);
                        dc.DrawLine(pt(cx - r * 0.52, cy), pt(cx - r * 0.72, cy + r * 0.34), brush, sw, None);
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
        #[allow(dead_code)]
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
        #[allow(dead_code)]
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
                let pal = self.current_palette();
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
                let track_col = pal.toggle_off_track.lerp(pal.accent, t);
                let rim_col = if hovered { pal.card_border_hover } else { pal.card_border };
                if let Ok(tbr) = dc.CreateSolidColorBrush(&track_col.to_d2d(), None) {
                    dc.FillRoundedRectangle(&track, &tbr);
                }
                if let Ok(rbr) = dc.CreateSolidColorBrush(&rim_col.to_d2d(), None) {
                    dc.DrawRoundedRectangle(&track, &rbr, 1.0, None);
                }
                let (rx, ry) = if pressed {
                    (7.4f32, 6.0f32)
                } else if hovered {
                    (6.5f32, 6.5f32)
                } else {
                    (5.7f32, 5.7f32)
                };
                let knob_x = (left + 10.0) + ((right_x - 10.0) - (left + 10.0)) * t;
                let sh_rect = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: knob_x - rx,
                        top: cy - ry + 0.8,
                        right: knob_x + rx,
                        bottom: cy + ry + 0.8,
                    },
                    radiusX: ry,
                    radiusY: ry,
                };
                if let Ok(sh_b) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.22 }, None) {
                    dc.FillRoundedRectangle(&sh_rect, &sh_b);
                }
                let thumb_rc = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: knob_x - rx,
                        top: cy - ry,
                        right: knob_x + rx,
                        bottom: cy + ry,
                    },
                    radiusX: ry,
                    radiusY: ry,
                };
                if let Ok(tb) = dc.CreateSolidColorBrush(&pal.toggle_thumb.to_d2d(), None) {
                    dc.FillRoundedRectangle(&thumb_rc, &tb);
                } else {
                    dc.FillRoundedRectangle(&thumb_rc, &self.dev.text_brush);
                }
            }
        }

        fn draw_toggle_switch(&self, right_x: f32, cy: f32, on: bool, hovered: bool, pressed: bool) {
            self.draw_toggle_switch_anim(right_x, cy, if on { 1.0 } else { 0.0 }, hovered, pressed);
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
            compact: f32,
            tray_feedback: luma_ui::tray_drag::Feedback,
            ripples: &luma_ui::RipplePool,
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

                let start = luma_ui::flat_app::StartButton::new(h, bottom_island_mode);
                let (sp_l, sp_r) = (start.surface.rect.x, start.surface.rect.right());
                use luma_ui::edge_shelf::{BarSections, compact_scale};
                let parts = BarSections::new(w, (sp_l, sp_r), lay.right_zone_left, bottom_island_mode);
                let sx = compact_scale(compact);
                let mut base = Default::default();
                dc.GetTransform(&mut base);
                let island_radius = luma_ui::edge_shelf::shelf_radius(h - 1.);
                let draw_island = |(l, r): (f32, f32)| {
                    self.luma_canvas.borrow().draw_shelf_frame(
                        luma_ui::RectF::new(l, 0.5, r - l, h - 1.), &self.current_palette(), surface.dpi, false);
                };
                let (left_dx, right_dx) = parts.offsets(sx);
                let select_part = |dx| {
                    let mut m = base;
                    m.M11 = sx;
                    m.M31 = dx;
                    dc.SetTransform(&m);
                };
                let draw_ink = |dx, bounds: (f32, f32), radius, layer| {
                    if ripples.ripples.is_empty() { return; }
                    select_part(dx);
                    let (l, r) = bounds;
                    let y = if bottom_island_mode { 0.5 } else { 0. };
                    let clip = luma_ui::click_feedback::ClickSurface::new(
                        luma_ui::RectF::new(l, y, r - l, h - 2. * y), radius);
                    self.luma_canvas.borrow().draw_bar_layer(ripples, &self.current_palette(), clip, layer);
                };
                let draw_left = |layer| {
                    if bottom_island_mode { draw_ink(left_dx, parts.start, island_radius, layer); }
                    else { draw_ink(left_dx, (0., if sx < 1. { parts.status.0 } else { w }), 0., layer); }
                };
                let draw_right = |layer| {
                    if bottom_island_mode { draw_ink(right_dx, parts.status, island_radius, layer); }
                    else if sx < 1. { draw_ink(right_dx, (parts.status.0, w), 0., layer); }
                };
                if bottom_island_mode {
                    select_part(left_dx);
                    draw_island(parts.start);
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

                draw_left(luma_ui::RippleLayer::Base);
                select_part(left_dx);
                let hovered = hovered_hit == TopbarControlHit::StartPill;
                let hover = crate::luma_popups::win_luma_popups::smooth_hover(7, 1, hovered);
                let fx = luma_ui::flat_app::Feedback::pointer(hover, hovered && super::shell_pointer_pressed());
                let palette = self.current_palette();
                start.draw(&self.luma_canvas.borrow(), &palette, palette.window_bg, surface.dpi, fx, 1.);

                // 2. Active window title (only shown in Flush Top mode; Bottom mode leaves center open for Dock!)
                let title_left = sp_r + 10.0;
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

                select_part(right_dx);
                if bottom_island_mode {
                    draw_island(parts.status);
                }
                draw_right(luma_ui::RippleLayer::Base);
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

                luma_ui::tray_drag::draw_bar(
                    &self.luma_canvas.borrow(), &self.current_palette(), &self.icon_cache.borrow(),
                    tray_items, &lay.tray_slots, &lay.module_slots, lay.overflow, tray_feedback, super::shell_pointer_pressed(),
                );

                // 5. Overflow chevron
                if let Some((ol, ot, or, ob)) = lay.overflow {
                    let orc = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: ol, top: ot, right: or, bottom: ob },
                        radiusX: 6.0,
                        radiusY: 6.0,
                    };
                    let ohov = hovered_hit == TopbarControlHit::OverflowButton;
                    let ohov_t = crate::luma_popups::win_luma_popups::smooth_hover(7, 2, ohov);
                    if overflow_open {
                        dc.FillRoundedRectangle(&orc, &self.dev.pill_active_brush);
                    }
                    self.draw_topbar_hover_pill(&orc, ohov_t, ohov && super::shell_pointer_pressed());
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
                    if m.id == "tray" || tray_feedback.module_source == Some(i) {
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
                    let mhov_t = crate::luma_popups::win_luma_popups::smooth_hover(7, 200 + i as u32, mhov);
                    self.luma_canvas.borrow().draw_flat_feedback(
                        luma_ui::RectF::new(l, t, r - l, b - t), mrc.radiusX,
                        &self.current_palette(), luma_ui::flat_app::Feedback::pointer(mhov_t, mprs), 1.);
                    let cx = (l + r) * 0.5;
                    let cy = (t + b) * 0.5 + mdy;
                    let pal_cur = if self.light_theme.get() {
                        luma_ui::theme::LumaPalette::light()
                    } else {
                        luma_ui::theme::LumaPalette::dark()
                    };
                    let icon_col = if m.active { pal_cur.accent } else { pal_cur.text_primary };
                    let draw_tb_icon = |icon: luma_ui::icons::LumaIcon, ix: f32, iy: f32, sz: f32, col: luma_ui::theme::Rgba| {
                        if let Ok(br) = dc.CreateSolidColorBrush(&col.to_d2d(), None) {
                            luma_ui::icons::d2d::draw_icon(dc, &br, icon, ix, iy, sz, col);
                        }
                    };
                    let parse_pct = |s: &str| -> Option<u8> {
                        let digits: String = s.chars().filter(|c| c.is_ascii_digit()).collect();
                        if digits.is_empty() { None } else { digits.parse::<u8>().ok().map(|v| v.min(100)) }
                    };
                    if m.id == "network_dual" {
                        let wifi_bars = luma_ui::icons::d2d::bars_from_percent(parse_pct(&m.label).unwrap_or(100));
                        draw_tb_icon(luma_ui::icons::LumaIcon::Ethernet, cx - 9.0, cy, 14.5, icon_col);
                        if let Ok(br) = dc.CreateSolidColorBrush(&icon_col.to_d2d(), None) {
                            luma_ui::icons::d2d::draw_wifi_signal(dc, &br, cx + 9.0, cy, 14.5, icon_col, wifi_bars);
                        }
                    } else if m.id == "usb" {
                        draw_tb_icon(luma_ui::icons::LumaIcon::Usb, cx, cy, 15.5, icon_col);
                    } else if m.id == "volume" {
                        // Icon-only volume indicator with 0 (muted), 1 (low), 2 (mid), or 3 (high) arcs
                        let is_muted = m.label.starts_with('🔇');
                        let vol_pct = parse_pct(&m.label).unwrap_or(if is_muted { 0 } else { 50 });
                        let vol_bars = luma_ui::icons::d2d::bars_from_percent(vol_pct);
                        if let Ok(br) = dc.CreateSolidColorBrush(&icon_col.to_d2d(), None) {
                            luma_ui::icons::d2d::draw_volume_level(dc, &br, cx, cy, 16.0, icon_col, is_muted, vol_bars);
                        }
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
                        let wifi_bars = luma_ui::icons::d2d::bars_from_percent(parse_pct(&m.label).unwrap_or(100));
                        if let Ok(br) = dc.CreateSolidColorBrush(&icon_col.to_d2d(), None) {
                            luma_ui::icons::d2d::draw_wifi_signal(dc, &br, cx, cy, 15.5, icon_col, wifi_bars);
                        }
                    } else if m.id == "ethernet" {
                        draw_tb_icon(luma_ui::icons::LumaIcon::Ethernet, cx, cy, 15.5, icon_col);
                    } else if m.id == "bluetooth" {
                        draw_tb_icon(luma_ui::icons::LumaIcon::Bluetooth, cx, cy, 15.5, icon_col);
                    } else if m.id == "notif" {
                        draw_tb_icon(luma_ui::icons::LumaIcon::Bell, cx, cy, 15.5, icon_col);
                    } else if m.id == "control_center" {
                        draw_tb_icon(luma_ui::icons::LumaIcon::ControlCenter, cx, cy, 15.5, icon_col);
                    } else if m.id == "mic" {
                        draw_tb_icon(luma_ui::icons::LumaIcon::Mic, cx, cy, 15.5, icon_col);
                    } else if m.id == "snip" {
                        draw_tb_icon(luma_ui::icons::LumaIcon::Cut, cx, cy, 15.5, icon_col);
                    } else if m.id == "touch_kb" {
                        if let Ok(br) = dc.CreateSolidColorBrush(&icon_col.to_d2d(), None) {
                            self.draw_keyboard_icon(cx, cy, 15.5, &br);
                        }
                    } else if m.id == "pen" {
                        draw_tb_icon(luma_ui::icons::LumaIcon::Rename, cx, cy, 15.5, icon_col);
                    } else if m.id == "monitor" {
                        luma_ui::monitor::draw_readout(&self.luma_canvas.borrow(), &m.label,
                            luma_ui::RectF::new(l, t + mdy, r - l, b - t), icon_col);
                    } else if m.id == "ime" {
                        let lbl_u16: Vec<u16> = m.label.encode_utf16().collect();
                        dc.DrawText(
                            &lbl_u16,
                            &self.typo.dock_format,
                            &D2D_RECT_F { left: l + 1.0, top: t + mdy, right: r - 1.0, bottom: b + mdy },
                            &self.dev.text_brush,
                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    } else if m.id == "show_desktop" {
                        draw_tb_icon(luma_ui::icons::LumaIcon::ShowDesktop, cx, cy, 15.5, icon_col);
                    } else if m.id == "clock" {
                        let clk_rc = D2D_RECT_F { left: l + 1.0, top: t + mdy, right: r - 1.0, bottom: b + mdy };
                        self.draw_clock_label_in_rect(&m.label, &clk_rc);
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
                draw_left(luma_ui::RippleLayer::Top);
                draw_right(luma_ui::RippleLayer::Top);
                dc.SetTransform(&base);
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

                let start = luma_ui::flat_app::StartButton::new(h, false);
                let hovered = hovered_hit == TopbarControlHit::StartPill;
                let hover = crate::luma_popups::win_luma_popups::smooth_hover(8, 1, hovered);
                let fx = luma_ui::flat_app::Feedback::pointer(hover, hovered && super::shell_pointer_pressed());
                let palette = self.current_palette();
                start.draw(&self.luma_canvas.borrow(), &palette, palette.window_bg, surface.dpi, fx, 1.);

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
                let mid_left = start.surface.rect.right() + 10.;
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
                    let ov_t = crate::luma_popups::win_luma_popups::smooth_hover(8, 2, ov_hov);
                    self.draw_topbar_hover_pill(&ov_rc, ov_t, ov_hov && super::shell_pointer_pressed());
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
                    let hovered = item.hovered || hovered_hit == TopbarControlHit::TrayIcon(i);
                    let hover = crate::luma_popups::win_luma_popups::smooth_hover(8, 100 + i as u32, hovered);
                    let fx = luma_ui::flat_app::Feedback::pointer(hover, hovered && super::shell_pointer_pressed());
                    let cell = luma_ui::RectF::new(l, t, r - l, b - t);
                    let c = self.luma_canvas.borrow();
                    let p = self.current_palette();
                    c.draw_flat_feedback(cell, 5., &p, fx, 1.);
                    luma_ui::tray_drag::draw_glyph(&c, &p, &self.icon_cache.borrow(), item,
                        luma_ui::tray_drag::inset_icon(cell, 16.).translate(0., fx.dy), 1.);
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
                if let Some((l, t, r, b)) = lay.touch_kb {
                    let rr = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F { left: l, top: t, right: r, bottom: b },
                        radiusX: 5.5,
                        radiusY: 5.5,
                    };
                    if hovered_hit == TopbarControlHit::TouchKeyboardButton {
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
                    self.draw_keyboard_icon((l + r) * 0.5, (t + b) * 0.5, 15.0, &self.dev.text_brush);
                }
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
                let _ = &clock_utf16;
                let clk_txt_rc = D2D_RECT_F {
                    left: clock_pill.rect.left,
                    top: clock_pill.rect.top + clk_dy,
                    right: clock_pill.rect.right,
                    bottom: clock_pill.rect.bottom + clk_dy,
                };
                self.draw_clock_label_in_rect(clock_text, &clk_txt_rc);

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

        /// Renders arbitrary `luma-ui` widget hierarchies directly onto a DirectComposition
        /// hardware `WindowSurface` with transparent per-pixel alpha and `D2DERR_RECREATE_TARGET` handling.
        pub fn render_with_luma_canvas<F>(
            &self,
            surface: &WindowSurface,
            cursor_dip: Option<(f32, f32)>,
            draw_fn: F,
        ) -> Result<(), GpuError>
        where
            F: FnOnce(&mut luma_ui::LumaCanvas, &luma_ui::LumaPalette, f32, f32),
        {
            let scale = 96.0 / surface.dpi.max(96.0);
            let w = surface.width_px as f32 * scale;
            let h = surface.height_px as f32 * scale;
            let palette = if self.light_theme.get() {
                luma_ui::LumaPalette::light()
            } else {
                luma_ui::LumaPalette::dark()
            };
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
                {
                    let mut canvas = self.luma_canvas.borrow_mut();
                    canvas.set_proximity_reveal(cursor_dip);
                    draw_fn(&mut canvas, &palette, w, h);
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

        pub fn render_tray_overflow(
            &self,
            surface: &WindowSurface,
            items: &[TrayIconVisual],
            cursor_dip: Option<(f32, f32)>,
            drawer: luma_ui::tray_drag::Drawer,
            feedback: luma_ui::tray_drag::Feedback,
        ) -> Result<(), GpuError> {
            self.render_with_luma_canvas(surface, cursor_dip, |c, p, _, _| {
                let mut flat = surface.flat.borrow_mut();
                flat.begin(None);
                if drawer.progress <= 0.01 {
                    flat.ink.ripples.clear();
                }
                let shell = drawer.visible().inset(1., 1.);
                flat.background = Some(luma_ui::click_feedback::ClickSurface::new(shell, 14.));
                for i in 0..items.len() {
                    if let Some(cell) = luma_ui::flat_app::clipped(drawer.cell(i), shell) {
                        flat.register(cell, 9.);
                    }
                }
                luma_ui::tray_drag::draw_drawer(c, p, &self.icon_cache.borrow(), items, drawer,
                    feedback, super::shell_pointer_pressed(), feedback.source.is_none().then_some(&flat.ink));
                if feedback.source.is_none() {
                    c.draw_ink_layer(&flat.ink, p, drawer.progress, luma_ui::RippleLayer::Top);
                }
            })
        }

        pub fn render_tray_drag(
            &self,
            surface: &WindowSurface,
            item: &TrayIconVisual,
            icon_px: i32,
        ) -> Result<(), GpuError> {
            self.render_with_luma_canvas(surface, None, |c, p, w, h| {
                let size = icon_px as f32 * 96.0 / surface.dpi.max(96.0);
                let dst = luma_ui::tray_drag::inset_icon(luma_ui::RectF::new(0., 0., w, h), size);
                luma_ui::tray_drag::draw_glyph(c, p, &self.icon_cache.borrow(), item, dst, 1.);
            })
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
            ripples: &luma_ui::RipplePool,
        ) -> Result<(), GpuError> {
            let from_bot = self.open_from_bottom.get();
            let show_back = self.show_back_arrow.get();
            self.render_with_luma_canvas(surface, cursor_dip, |canvas, palette, w, full_h| {
                crate::luma_popups::win_luma_popups::render_luma_volume_popup(
                    canvas,
                    palette,
                    w,
                    full_h,
                    volume,
                    muted,
                    devices,
                    mixer_expanded,
                    mixer_progress,
                    sessions,
                    mixer_scroll,
                    visible_mixer_rows,
                    hovered_action,
                    pressed,
                    open_progress,
                    from_bot,
                    show_back,
                    ripples,
                );
            })
        }

        /// Renders the Priority-Tiered Obsidian Control Center (P0 Wi-Fi/BT hero cards ->
        /// P1 4 compact toggles -> P2 System Monitor module with Topbar toggle -> P3 Brightness & Media).
        #[allow(clippy::too_many_arguments)]
        /// Renders the Dual-Column Control Center & Topbar Edit Mode (`680 × 540` DIP).
        #[allow(clippy::too_many_arguments)]
        pub fn render_control_center_edit(
            &self,
            surface: &WindowSurface,
            edit: &ControlCenterEditVisual,
            hovered_action: ControlCenterAction,
            pressed: bool,
            cursor_dip: Option<(f32, f32)>,
            open_progress: f32,
            ripples: &luma_ui::RipplePool,
        ) -> Result<(), GpuError> {
            self.render_with_luma_canvas(surface, cursor_dip, |canvas, palette, w, h| {
                crate::luma_popups::win_luma_popups::render_luma_control_center_edit(
                    canvas,
                    palette,
                    w,
                    h,
                    edit,
                    hovered_action,
                    pressed,
                    open_progress,
                    ripples,
                );
            })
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
            ripples: &luma_ui::RipplePool,
            subpage: Option<&ControlCenterSubpageVisual<'_>>,
        ) -> Result<(), GpuError> {
            let from_bot = self.open_from_bottom.get();
            self.render_with_luma_canvas(surface, cursor_dip, |canvas, palette, w, h| {
                crate::luma_popups::win_luma_popups::render_luma_control_center_modular(
                    canvas,
                    palette,
                    w,
                    h,
                    brightness_sliders,
                    volume,
                    muted,
                    media_playing,
                    tele,
                    extras,
                    tiles,
                    lock_pending,
                    hovered_action,
                    pressed,
                    open_progress,
                    from_bot,
                    active_tab,
                    tab_t,
                    ripples,
                    subpage,
                );
            })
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
            let from_bot = self.open_from_bottom.get();
            let ripple = self.active_ripple.get();
            self.render_with_luma_canvas(surface, cursor_dip, |canvas, palette, w, full_h| {
                crate::luma_popups::win_luma_popups::render_luma_monitor_popup(
                    canvas,
                    palette,
                    w,
                    full_h,
                    telemetry,
                    hovered_action,
                    pressed,
                    open_progress,
                    from_bot,
                    ripple,
                );
            })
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
            let from_bot = self.open_from_bottom.get();
            let ripple = self.active_ripple.get();
            self.render_with_luma_canvas(surface, cursor_dip, |canvas, palette, w, full_h| {
                crate::luma_popups::win_luma_popups::render_luma_privacy_popup(
                    canvas,
                    palette,
                    w,
                    full_h,
                    mic_app,
                    loc_app,
                    cam_app,
                    mic_muted,
                    hovered_action,
                    pressed,
                    open_progress,
                    from_bot,
                    ripple,
                );
            })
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
                    let total_h = settings_tab_content_height_ex(state.active_tab, state.monitors.len(), state.ctx_shell_exts.len());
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
                            // Action toolbar: Rescan / Add Custom External App / Reset All
                            let tools_top = list_top + 6.0 * 48.0 + 4.0;
                            let bw = ((cx1 - cx0 - 16.0) / 3.0).max(90.0);
                            let tool_btns = [
                                (cx0, cx0 + bw, "↻ 重新扫描", SettingsWinAction::RescanCtxShellExts, false),
                                (cx0 + bw + 8.0, cx0 + 2.0 * bw + 8.0, "+ 添加外部应用…", SettingsWinAction::AddCustomShellExt, true),
                                (cx0 + 2.0 * bw + 16.0, cx1, "恢复全部启用", SettingsWinAction::ResetCtxShellExts, false),
                            ];
                            for (bx0, bx1, lbl, act, accent_btn) in tool_btns {
                                let brc = D2D1_ROUNDED_RECT {
                                    rect: D2D_RECT_F { left: bx0, top: tools_top, right: bx1, bottom: tools_top + 32.0 },
                                    radiusX: 7.0,
                                    radiusY: 7.0,
                                };
                                let hov = hovered_action == act;
                                self.draw_fluent_button(&brc, hov, accent_btn, pressed && hov);
                                self.draw_reveal_highlight(&brc, adj_cursor, 96.0, 0.14, 0.56);
                                let lu: Vec<u16> = lbl.encode_utf16().collect();
                                dc.DrawText(
                                    &lu,
                                    &self.typo.dock_format,
                                    &brc.rect,
                                    if accent_btn || hov { &self.dev.text_brush } else { &self.dev.muted_brush },
                                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                    DWRITE_MEASURING_MODE_NATURAL,
                                );
                            }
                            // Scope filter segmented bar
                            let scope_top = tools_top + 42.0;
                            let sc_hov = match hovered_action {
                                SettingsWinAction::SetCtxScopeFilter(k) => Some(k as usize),
                                _ => None,
                            };
                            self.draw_settings_segmented_control(
                                cx0,
                                scope_top,
                                cx1,
                                36.0,
                                &["全部", "桌面", "文件", "文件夹"],
                                state.ctx_scope_filter as usize,
                                sc_hov,
                                pressed,
                                adj_cursor,
                            );
                            // Discovered Third-Party + Custom Shell Extensions section
                            let ext_hdr_top = scope_top + 44.0;
                            let eh_u16: Vec<u16> = format!(
                                "已发现的第三方 Shell 扩展与自定义项（{} 项，按需开关即时生效）",
                                state.ctx_shell_exts.len()
                            )
                            .encode_utf16()
                            .collect();
                            dc.DrawText(
                                &eh_u16,
                                &self.typo.dock_format,
                                &D2D_RECT_F { left: cx0 + 2.0, top: ext_hdr_top, right: cx1, bottom: ext_hdr_top + 20.0 },
                                &self.dev.muted_brush,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                DWRITE_MEASURING_MODE_NATURAL,
                            );
                            let ext_list_top = ext_hdr_top + 24.0;
                            if state.ctx_shell_exts.is_empty() {
                                let empty_rc = D2D1_ROUNDED_RECT {
                                    rect: D2D_RECT_F { left: cx0, top: ext_list_top, right: cx1, bottom: ext_list_top + 40.0 },
                                    radiusX: 8.0,
                                    radiusY: 8.0,
                                };
                                dc.FillRoundedRectangle(&empty_rc, &self.dev.pill_bg_brush);
                                dc.DrawRoundedRectangle(&empty_rc, &self.dev.border_brush, 0.75, None);
                                let em_u16: Vec<u16> = "当前作用域未发现第三方扩展，可点击「+ 添加外部应用…」自定义".encode_utf16().collect();
                                dc.DrawText(
                                    &em_u16,
                                    &self.typo.meta_format,
                                    &D2D_RECT_F { left: cx0 + 12.0, top: ext_list_top + 11.0, right: cx1 - 12.0, bottom: ext_list_top + 32.0 },
                                    &self.dev.muted_brush,
                                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                    DWRITE_MEASURING_MODE_NATURAL,
                                );
                            } else {
                                for (i, ext) in state.ctx_shell_exts.iter().enumerate() {
                                    let top = ext_list_top + (i as f32) * 46.0;
                                    let row_rc = D2D1_ROUNDED_RECT {
                                        rect: D2D_RECT_F { left: cx0, top, right: cx1, bottom: top + 40.0 },
                                        radiusX: 8.0,
                                        radiusY: 8.0,
                                    };
                                    let row_hov = hovered_action == SettingsWinAction::ToggleCtxShellExt(i);
                                    dc.FillRoundedRectangle(
                                        &row_rc,
                                        if row_hov { &self.dev.pill_hover_brush } else { &self.dev.pill_bg_brush },
                                    );
                                    dc.DrawRoundedRectangle(&row_rc, &self.dev.border_brush, 0.75, None);
                                    self.draw_reveal_highlight(&row_rc, adj_cursor, 120.0, 0.12, 0.50);

                                    // Scope badge pill
                                    let badge_rc = D2D1_ROUNDED_RECT {
                                        rect: D2D_RECT_F { left: cx0 + 10.0, top: top + 10.0, right: cx0 + 62.0, bottom: top + 30.0 },
                                        radiusX: 5.0,
                                        radiusY: 5.0,
                                    };
                                    dc.FillRoundedRectangle(
                                        &badge_rc,
                                        if ext.is_custom { &self.dev.pill_active_brush } else { &self.dev.pill_hover_brush },
                                    );
                                    let bu: Vec<u16> = ext.scope_badge.encode_utf16().collect();
                                    dc.DrawText(
                                        &bu,
                                        &self.typo.dock_format,
                                        &badge_rc.rect,
                                        if ext.is_custom { &self.dev.accent_brush } else { &self.dev.muted_brush },
                                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                        DWRITE_MEASURING_MODE_NATURAL,
                                    );

                                    // Extension label
                                    let lbl_r = if ext.is_custom { cx1 - 108.0 } else { cx1 - 64.0 };
                                    let lu: Vec<u16> = ext.label.encode_utf16().collect();
                                    dc.DrawText(
                                        &lu,
                                        &self.typo.title_format,
                                        &D2D_RECT_F { left: cx0 + 70.0, top: top + 9.0, right: lbl_r, bottom: top + 31.0 },
                                        if ext.enabled && state.ctx_load_shell_exts { &self.dev.text_brush } else { &self.dev.muted_brush },
                                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                        DWRITE_MEASURING_MODE_NATURAL,
                                    );

                                    // Delete button for custom entries
                                    if ext.is_custom {
                                        let del_rc = D2D1_ROUNDED_RECT {
                                            rect: D2D_RECT_F { left: cx1 - 102.0, top: top + 8.0, right: cx1 - 64.0, bottom: top + 32.0 },
                                            radiusX: 5.0,
                                            radiusY: 5.0,
                                        };
                                        let dhov = hovered_action == SettingsWinAction::DeleteCustomShellExt(i);
                                        if dhov {
                                            dc.FillRoundedRectangle(&del_rc, &self.dev.pill_hover_brush);
                                        }
                                        let du: Vec<u16> = "删除".encode_utf16().collect();
                                        dc.DrawText(
                                            &du,
                                            &self.typo.dock_format,
                                            &del_rc.rect,
                                            if dhov { &self.dev.accent_brush } else { &self.dev.muted_brush },
                                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                            DWRITE_MEASURING_MODE_NATURAL,
                                        );
                                    }

                                    // Toggle switch pill on right
                                    let sw_on = ext.enabled && state.ctx_load_shell_exts;
                                    let sw_rc = D2D1_ROUNDED_RECT {
                                        rect: D2D_RECT_F { left: cx1 - 52.0, top: top + 10.0, right: cx1 - 12.0, bottom: top + 30.0 },
                                        radiusX: 10.0,
                                        radiusY: 10.0,
                                    };
                                    dc.FillRoundedRectangle(
                                        &sw_rc,
                                        if sw_on { &self.dev.accent_brush } else { &self.dev.pill_hover_brush },
                                    );
                                    let knob_x = if sw_on { cx1 - 22.0 } else { cx1 - 42.0 };
                                    let knob = D2D1_ROUNDED_RECT {
                                        rect: D2D_RECT_F { left: knob_x - 7.0, top: top + 13.0, right: knob_x + 7.0, bottom: top + 27.0 },
                                        radiusX: 7.0,
                                        radiusY: 7.0,
                                    };
                                    dc.FillRoundedRectangle(&knob, &self.dev.text_brush);
                                }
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
                let t2: Vec<u16> = "选择要交给 Luma 的功能，未开启的项目继续使用 Windows".encode_utf16().collect();
                dc.DrawText(&t2, &self.typo.title_format, &D2D_RECT_F { left: pad, top: 46.0, right: w - pad, bottom: 70.0 }, &self.dev.muted_brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);

                let cards = [
                    ("接管任务栏", "隐藏系统原生任务栏，启用 Luma 顶栏、Dock 与控制中心", takeover_taskbar, OnboardingAction::ToggleTaskbar),
                    ("接管桌面", "启用 Luma 桌面图标网格、文件夹合并与自定义右键菜单", takeover_desktop, OnboardingAction::ToggleDesktop),
                    ("接管默认文件管理器", "使用 Luma 文件打开文件夹和 Win + E", takeover_file_manager, OnboardingAction::ToggleFileManager),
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

                let hint: Vec<u16> = "Ctrl + Alt + Q 恢复桌面与任务栏，保留文件夹关联".encode_utf16().collect();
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
                None,
                0.0,
                1.0,
                &luma_ui::RipplePool::default(),
                0.0,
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
            adapter_dd: Option<&QuickListAdapterDropdownVisual>,
            scan_phase: f32,
            toggle_anim_t: f32,
            ripples: &luma_ui::RipplePool,
            scrollbar_alpha: f32,
            top_toast: Option<(&str, bool, f32)>,
        ) -> Result<(), GpuError> {
            let from_bot = self.open_from_bottom.get();
            let show_back = self.show_back_arrow.get();
            self.render_with_luma_canvas(surface, cursor_dip, |canvas, palette, w, full_h| {
                crate::luma_popups::win_luma_popups::render_luma_quick_list_popup(
                    canvas,
                    palette,
                    w,
                    full_h,
                    header_title,
                    footer_label,
                    master_toggle,
                    loading,
                    empty_label,
                    items,
                    hovered_action,
                    pressed,
                    open_progress,
                    from_bot,
                    show_back,
                    scroll_y_dip,
                    status_banner,
                    wifi_form,
                    adapter_dd,
                    scan_phase,
                    toggle_anim_t,
                    ripples,
                    scrollbar_alpha,
                    top_toast,
                );
            })
        }

        #[allow(clippy::too_many_arguments)]
        pub fn render_clock_popup(
            &self,
            surface: &WindowSurface,
            clock_time: luma_ui::calendar_clock::LumaClockTime,
            date_label: &str,
            cal: &luma_ui::calendar_clock::LumaCalendar,
            cursor_dip: Option<(f32, f32)>,
            open_progress: f32,
            ripples: &luma_ui::RipplePool,
        ) -> Result<Vec<luma_ui::calendar_clock::CalendarHit>, GpuError> {
            let from_bot = self.open_from_bottom.get();
            let mut cal_hits = Vec::new();
            self.render_with_luma_canvas(surface, cursor_dip, |canvas, palette, w, full_h| {
                cal_hits = crate::luma_popups::win_luma_popups::render_luma_clock_popup(
                    canvas,
                    palette,
                    w,
                    full_h,
                    clock_time,
                    date_label,
                    cal,
                    cursor_dip,
                    open_progress,
                    from_bot,
                    ripples,
                );
            })?;
            Ok(cal_hits)
        }


        pub fn forget_notification_thumbnail(&self, key: u64) {
            self.icon_pixels.borrow_mut().remove(&key);
            self.icon_cache.borrow_mut().remove(&key);
            self.icon_gen.borrow_mut().remove(&key);
            self.pinned_icons.borrow_mut().remove(&key);
            self.icon_order.borrow_mut().retain(|&id| id != key);
        }

        pub fn notification_bitmap(&self, key: u64) -> Option<ID2D1Bitmap1> {
            self.has_icon_key(key).then(|| self.icon_cache.borrow().get(&key).cloned()).flatten()
        }

        /// 绘制带可选缩略图和操作按钮的通知横幅。
        #[allow(clippy::too_many_arguments)]
        pub fn render_toast_banner(
            &self,
            surface: &WindowSurface,
            app_name: &str,
            app_icon_key: Option<u64>,
            title: &str,
            body: &str,
            time_label: &str,
            tone: luma_ui::NotifTone,
            open_progress: f32,
            closing: bool,
            remain_ratio: f32,
            hovered: bool,
            close_hovered: bool,
            cursor_dip: Option<(f32, f32)>,
            actions: &[String],
            thumbnail_key: Option<u64>,
            pressed: Option<luma_ui::notification_center::banner::BannerHit>,
        ) -> Result<(), GpuError> {
            let icon_cache = self.icon_cache.borrow();
            self.render_with_luma_canvas(surface, cursor_dip, |canvas, palette, w, h| {
                crate::luma_popups::win_luma_popups::render_luma_toast_banner(
                    canvas,
                    &icon_cache,
                    palette,
                    w,
                    h,
                    app_name,
                    app_icon_key,
                    title,
                    body,
                    time_label,
                    tone,
                    open_progress,
                    closing,
                    remain_ratio,
                    hovered,
                    close_hovered,
                    cursor_dip,
                    actions,
                    thumbnail_key,
                    pressed,
                );
            })
        }

        pub fn desktop_texture(&self, width: u32, height: u32, pixels: &[u8]) -> Option<DesktopTexture> {
            let stride = width.checked_mul(4)?;
            if width == 0 || height == 0 || stride.checked_mul(height)? as usize != pixels.len() {
                return None;
            }
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96., dpiY: 96.,
                ..Default::default()
            };
            unsafe {
                self.dev.d2d_context.CreateBitmap(D2D_SIZE_U { width, height },
                    Some(pixels.as_ptr().cast()), stride, &props).ok().map(DesktopTexture)
            }
        }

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
            self.render_desktop_layer(surface, icons, marquee_rect, drag_target_cell,
                folder_overlay, show_icons, dirty_dip, None)
        }

        pub fn render_desktop_layer(
            &self,
            surface: &WindowSurface,
            icons: &[DesktopIconRenderItem],
            marquee_rect: Option<(f32, f32, f32, f32)>,
            drag_target_cell: Option<(f32, f32, f32, f32)>,
            folder_overlay: Option<&DesktopFolderOverlayVisual>,
            show_icons: bool,
            dirty_dip: Option<(f32, f32, f32, f32)>,
            background: Option<DesktopBackground>,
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
                    surface.full_frames_needed.set(if background.is_some() {
                        2
                    } else { rem.max(2).saturating_sub(1) });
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
                if let Some(bg) = background {
                    // 在同一脏区内先恢复底色和壁纸，再绘制图标。
                    let c = bg.color_ref;
                    dc.Clear(Some(&D2D1_COLOR_F {
                        r: (c & 255) as f32 / 255.,
                        g: ((c >> 8) & 255) as f32 / 255.,
                        b: ((c >> 16) & 255) as f32 / 255.,
                        a: 1.,
                    }));
                    if let Some(texture) = bg.texture {
                        let [x, y, w, h] = bg.rect_px.map(|v| v * scale);
                        if bg.tile {
                            use windows::Win32::Graphics::Direct2D::{
                                D2D1_BITMAP_BRUSH_PROPERTIES1, D2D1_BRUSH_PROPERTIES, D2D1_EXTEND_MODE_WRAP,
                            };
                            let tile = D2D1_BITMAP_BRUSH_PROPERTIES1 {
                                extendModeX: D2D1_EXTEND_MODE_WRAP,
                                extendModeY: D2D1_EXTEND_MODE_WRAP,
                                interpolationMode: D2D1_INTERPOLATION_MODE_LINEAR,
                            };
                            let mut props = D2D1_BRUSH_PROPERTIES { opacity: 1., ..Default::default() };
                            let size = texture.0.GetPixelSize();
                            props.transform.M11 = w / size.width as f32;
                            props.transform.M22 = h / size.height as f32;
                            props.transform.M31 = x;
                            props.transform.M32 = y;
                            if let Ok(brush) = dc.CreateBitmapBrush(&texture.0, Some(&tile), Some(&props)) {
                                dc.FillRectangle(&D2D_RECT_F { left: 0., top: 0., right: _w, bottom: _h }, &brush);
                            }
                        } else {
                            let dest = D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h };
                            dc.DrawBitmap(&texture.0, Some(&dest), 1., D2D1_INTERPOLATION_MODE_LINEAR, None, None);
                        }
                    }
                } else {
                    dc.Clear(Some(&D2D1_COLOR_F { r: 0., g: 0., b: 0., a: 0. }));
                }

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
                        .CreateSolidColorBrush(&self.current_palette().accent.with_alpha(0.28).to_d2d(), None)
                        .ok();
                    let sel_border = dc
                        .CreateSolidColorBrush(&self.current_palette().accent_hover.with_alpha(0.72).to_d2d(), None)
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

                                let (ic, ir) = luma_ui::motion::FolderPages::grid(it.span_cols, it.span_rows);
                                let cap = ic * ir;
                                let ipad = if is_large { 12.0 } else { 7.0 * s };
                                let gx = glass_rr.rect.left + ipad;
                                let gy = glass_rr.rect.top + ipad;
                                let gw = (glass_rr.rect.right - glass_rr.rect.left - ipad * 2.0).max(16.0);
                                let gh = (glass_rr.rect.bottom - glass_rr.rect.top - ipad * 2.0).max(16.0);
                                let cw = gw / ic as f32;
                                let ch = gh / ir as f32;
                                let layout = if is_large {
                                    luma_ui::motion::FolderPages::new(it.children.len(), cap, it.page_slide_x)
                                } else {
                                    luma_ui::motion::FolderPages::new(it.children.len().min(cap), cap, 0.)
                                };
                                let pages = layout.count;
                                let page = layout.position.round() as usize;
                                dc.PushAxisAlignedClip(&glass_rr.rect, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                                for visible in layout.visible() {
                                    let slide_dx = (visible as f32 - layout.position) * gw;
                                    let has_more = is_large && visible + 1 < pages;
                                    let range = layout.items(visible);
                                    let page_start = range.start;
                                    let visible_cap = range.len().min(cap);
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
                                        let ml = gx + slide_dx + (c as f32 + 0.5) * cw - sz * 0.5;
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
                                }
                                dc.PopAxisAlignedClip();
                                // Multi-page indicator dots (• ○ ○) at bottom of Large Folder card!
                                if is_large && pages > 1 {
                                    let dot_gap = 8.0f32;
                                    let total_w = (pages.min(8).saturating_sub(1) as f32) * dot_gap;
                                    let dot_y = glass_rr.rect.bottom - 7.0;
                                    let start_x = cx - total_w * 0.5;
                                    for p_i in 0..pages.min(8) {
                                        let mut pt = D2D1_ELLIPSE::default().point;
                                        pt.X = start_x + (p_i as f32) * dot_gap;
                                        pt.Y = dot_y;
                                        let active_dot = p_i + page.saturating_sub(4).min(pages.saturating_sub(8)) == page;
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
                        if let Ok(mf) = dc.CreateSolidColorBrush(&self.current_palette().accent.with_alpha(0.20).to_d2d(), None) {
                            dc.FillRectangle(&m_rc, &mf);
                        }
                        if let Ok(mb) = dc.CreateSolidColorBrush(&self.current_palette().accent_hover.with_alpha(0.78).to_d2d(), None) {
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
                        // Header count badge
                        if content_alpha > 0.05 {
                            let cnt_txt = format!("{} 项", ov.items.len());
                            let cnt_u16: Vec<u16> = cnt_txt.encode_utf16().collect();
                            let cnt_rc = D2D_RECT_F {
                                left: cur_x + cur_w - 76.0 * sx,
                                top: cur_y + 15.0 * sy,
                                right: cur_x + cur_w - 16.0 * sx,
                                bottom: cur_y + 36.0 * sy,
                            };
                            if let Ok(mb) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.68, g: 0.74, b: 0.84, a: 0.78 * content_alpha }, None) {
                                dc.DrawText(&cnt_u16, &self.typo.dock_format, &cnt_rc, &mb, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                            }
                        }
                        let pad = 16.0 * sx;
                        let grid_top = cur_y + 46.0 * sy;
                        let grid_bottom = (cur_y + cur_h - 10.0 * sy).max(grid_top + 1.0);
                        let grid_clip = D2D_RECT_F {
                            left: cur_x,
                            top: grid_top,
                            right: cur_x + cur_w,
                            bottom: grid_bottom,
                        };
                        dc.PushAxisAlignedClip(&grid_clip, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                        let inner_w = (cur_w - pad * 2.0).max(24.0);
                        let cols = 4usize;
                        let cw = inner_w / cols as f32;
                        let ch = 82.0 * sy;
                        let scroll_scaled = ov.scroll_y_dip.max(0.0) * sy;
                        if ov.items.is_empty() {
                            if content_alpha > 0.05
                                && let Ok(mb) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.72, g: 0.77, b: 0.86, a: 0.72 * content_alpha }, None)
                            {
                                let empty_u16: Vec<u16> = "空文件夹 · 拖动图标到此处放入".encode_utf16().collect();
                                let erc = D2D_RECT_F {
                                    left: cur_x + pad,
                                    top: grid_top + 22.0 * sy,
                                    right: cur_x + cur_w - pad,
                                    bottom: grid_bottom - 8.0 * sy,
                                };
                                dc.DrawText(&empty_u16, &self.typo.dock_format, &erc, &mb, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
                            }
                        } else {
                            let total_rows = ov.items.len().div_ceil(cols);
                            let first_row = if ch > 1.0 {
                                ((scroll_scaled / ch).floor() as isize - 1).max(0) as usize
                            } else {
                                0
                            };
                            let vis_rows = if ch > 1.0 {
                                (((grid_bottom - grid_top) / ch).ceil() as usize) + 2
                            } else {
                                total_rows
                            };
                            let last_row = (first_row + vis_rows).min(total_rows);
                            let start_idx = (first_row * cols).min(ov.items.len());
                            let end_idx = (last_row * cols).min(ov.items.len());
                            for (idx, child) in ov.items[start_idx..end_idx].iter().enumerate().map(|(o, c)| (start_idx + o, c)) {
                                let c = idx % cols;
                                let r = idx / cols;
                                let cx = cur_x + pad + (c as f32 + 0.5) * cw;
                                let iy = grid_top + (r as f32) * ch - scroll_scaled;
                                let is_ov_hov = ov.hovered_slot == Some(idx) && alpha > 0.85;
                                if is_ov_hov
                                    && let Ok(hb) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.09 * content_alpha }, None)
                                {
                                    let hrc = D2D1_ROUNDED_RECT {
                                        rect: D2D_RECT_F {
                                            left: cx - cw * 0.45,
                                            top: iy + 1.0 * sy,
                                            right: cx + cw * 0.45,
                                            bottom: iy + ch - 2.0 * sy,
                                        },
                                        radiusX: 10.0 * s_icon,
                                        radiusY: 10.0 * s_icon,
                                    };
                                    dc.FillRoundedRectangle(&hrc, &hb);
                                }
                                let half_sz = (if is_ov_hov { 22.0 } else { 20.0 }) * s_icon;
                                let lift = if is_ov_hov { 2.5 } else { 0.0 };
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
                            // Scrollbar + subtle bottom overflow cue when content exceeds 4 visible rows
                            let max_scroll = super::desktop_folder_overlay_max_scroll_dip(ov);
                            if max_scroll > 0.5 && content_alpha > 0.25 {
                                let vp_h = (grid_bottom - grid_top).max(16.0);
                                let total_h = (total_rows as f32) * ch;
                                let thumb_h = (vp_h * (vp_h / total_h.max(vp_h))).clamp(22.0 * sy, vp_h * 0.85);
                                let frac = (ov.scroll_y_dip / max_scroll).clamp(0.0, 1.0);
                                let thumb_y = grid_top + frac * (vp_h - thumb_h);
                                if let Ok(sb) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.85, g: 0.90, b: 1.0, a: 0.34 * content_alpha }, None) {
                                    let srr = D2D1_ROUNDED_RECT {
                                        rect: D2D_RECT_F {
                                            left: cur_x + cur_w - 7.5 * sx,
                                            top: thumb_y,
                                            right: cur_x + cur_w - 4.0 * sx,
                                            bottom: thumb_y + thumb_h,
                                        },
                                        radiusX: 2.0,
                                        radiusY: 2.0,
                                    };
                                    dc.FillRoundedRectangle(&srr, &sb);
                                }
                                if ov.scroll_y_dip < max_scroll - 1.0
                                    && let Ok(fade_b) = dc.CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.05, g: 0.07, b: 0.11, a: 0.48 * content_alpha }, None)
                                {
                                    dc.FillRectangle(
                                        &D2D_RECT_F {
                                            left: cur_x,
                                            top: (grid_bottom - 14.0 * sy).max(grid_top),
                                            right: cur_x + cur_w,
                                            bottom: grid_bottom,
                                        },
                                        &fade_b,
                                    );
                                }
                            }
                        }
                        dc.PopAxisAlignedClip();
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
            _label: &str,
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
                        self.luma_canvas.borrow().draw_unknown_app(
                            luma_ui::RectF::new(ix, iy, icon_sz, icon_sz), &self.current_palette(), a);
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
                _ => self.current_palette().accent.with_alpha(0.96 * alpha).to_d2d(),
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
            _progress_ring: Option<(f32, u8, f32)>,
            frame_width: f32,
        ) -> Result<(), GpuError> {
            self.render_with_luma_canvas(surface, None, |canvas, palette, w, h| {
                crate::luma_popups::win_luma_popups::render_luma_dock_preview(
                    canvas,
                    palette,
                    w.min(frame_width),
                    h,
                    titles,
                    hovered_idx,
                    highlight_x_dip,
                    highlight_alpha,
                    open_progress,
                );
            })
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
            self.render_dock_styled_ex(
                surface,
                items,
                drop_highlight,
                dragging_idx,
                compact_mac,
                anim_width_dip,
                0,
                0,
                0.0,
            )
        }

        pub fn render_dock_styled_ex(
            &self,
            surface: &WindowSurface,
            items: &[DockItemVisual],
            drop_highlight: bool,
            dragging_idx: Option<usize>,
            compact_mac: bool,
            anim_width_dip: Option<f32>,
            overflow_left: usize,
            overflow_right: usize,
            compact_float_t: f32,
        ) -> Result<(), GpuError> {
            if !compact_mac {
                return self.render_dock(surface, items, drop_highlight, dragging_idx, anim_width_dip, compact_float_t);
            }
            let scale = 96.0 / surface.dpi.max(96.0);
            let canvas_w = surface.width_px as f32 * scale;
            let w = anim_width_dip.unwrap_or(canvas_w).clamp(80.0, canvas_w);
            let ox = (canvas_w - w) * 0.5;
            let h = surface.height_px as f32 * scale;

            let mut flat = surface.flat.borrow_mut();
            flat.begin_dock(items.iter().position(|item| item.is_hovered), items.iter().position(|item| item.is_active));
            let palette = self.current_palette();
            unsafe {
                let dc = &self.dev.d2d_context;
                dc.SetTarget(&surface.target_bitmap);
                dc.SetDpi(surface.dpi, surface.dpi);
                dc.BeginDraw();
                dc.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));

                let cf = compact_float_t.clamp(0.0, 1.10);
                let use_cf = cf > 0.002;
                let mut cf_base_xf = Default::default();
                if use_cf {
                    dc.GetTransform(&mut cf_base_xf);
                    let dock_scale = luma_ui::edge_shelf::compact_scale(cf);
                    let dock_alpha = (1.0 - 0.38 * cf).clamp(0.55, 1.0);
                    let cx_anchor = canvas_w * 0.5;
                    let cy_anchor = h;
                    let mut m = cf_base_xf;
                    m.M11 = dock_scale;
                    m.M22 = dock_scale;
                    m.M31 = cx_anchor * (1.0 - dock_scale);
                    m.M32 = cy_anchor * (1.0 - dock_scale);
                    dc.SetTransform(&m);
                    let cf_params = D2D1_LAYER_PARAMETERS1 {
                        contentBounds: D2D_RECT_F { left: 0.0, top: 0.0, right: canvas_w, bottom: h },
                        geometricMask: std::mem::ManuallyDrop::new(None),
                        maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                        maskTransform: { let mut mt = D2D1_LAYER_PARAMETERS1::default().maskTransform; mt.M11 = 1.0; mt.M22 = 1.0; mt },
                        opacity: dock_alpha,
                        opacityBrush: std::mem::ManuallyDrop::new(None),
                        layerOptions: D2D1_LAYER_OPTIONS1_NONE,
                    };
                    dc.PushLayer(&cf_params, None);
                }

                let capsule_top = (h - COMPACT_DOCK_CAPSULE_HEIGHT_DIP).max(0.0);
                let body = luma_ui::RectF::new(ox + 0.5, capsule_top + 0.5, (w - 1.).max(1.), (h - capsule_top - 1.).max(1.));
                let body_radius = self.luma_canvas.borrow().draw_shelf_frame(body, &palette, surface.dpi, drop_highlight);

                let presences: Vec<f32> = items.iter().map(|it| it.presence.clamp(0.0, 1.0)).collect();
                let hover_lifts: Vec<f32> = items.iter().map(|it| it.hover_lift).collect();
                let offset_xs: Vec<f32> = items.iter().map(|it| it.offset_x_dip).collect();
                let visual_slots = compute_dock_visual_slots_dip(&presences, &hover_lifts, &offset_xs, canvas_w, w, h, true);

                // Render non-hovered slots first and hovered/most-lifted slots last so magnified icons
                // popping out above the Dock never get overlapped by neighbors.
                let mut draw_order: Vec<usize> = (0..items.len()).collect();
                draw_order.sort_by(|&a, &b| {
                    let ha = items[a].hover_lift;
                    let hb = items[b].hover_lift;
                    ha.partial_cmp(&hb).unwrap_or(std::cmp::Ordering::Equal)
                });

                for i in draw_order {
                    let item = &items[i];
                    let vs = visual_slots[i];
                    if !vs.visible {
                        continue;
                    }
                    let p = vs.presence;
                    let left = vs.left;
                    let right = vs.right;
                    let card_top = vs.card_top;
                    let card_bottom = vs.card_bottom;

                    // Stage F r10: When an icon is being dragged, leave its slot clean (no duplicate icon split!);
                    // the real icon floats topmost under the cursor in LumaShellDragIcon.
                    let is_dragged = dragging_idx == Some(i);
                    if is_dragged {
                        continue;
                    }
                    let slot = luma_ui::RectF::new(left, card_top, right - left, card_bottom - card_top);
                    self.luma_canvas.borrow().draw_dock_uplight(body, body_radius, slot, palette.accent,
                        flat.active(i), flat.hover(i).max(item.hover_lift), p);
                    // Magnified icon pops cleanly above the Dock capsule into transparent headroom.
                    let moving = use_cf || p < 0.999 || (0.001..0.999).contains(&item.hover_lift);
                    let (x, y, edge) = super::dock_icon_rect(vs.icon_x, vs.icon_y, vs.icon_sz, surface.dpi, moving);
                    let icon_dst = D2D_RECT_F { left: x, top: y, right: x + edge, bottom: y + edge };
                    let icon_alpha = (if item.is_minimized { 0.62 } else { 1.0 }) * p;
                    if !self.draw_cached_icon(item.icon_key, &icon_dst, icon_alpha) {
                        self.luma_canvas.borrow().draw_unknown_app(
                            luma_ui::RectF::new(x, y, edge, edge), &palette, icon_alpha);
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

                                if overflow_left > 0 {
                    let ch: Vec<u16> = "‹".encode_utf16().collect();
                    let r = D2D_RECT_F {
                        left: ox + 2.0,
                        top: capsule_top + 4.0,
                        right: ox + DOCK_PAD_X_DIP,
                        bottom: (h - 4.0).max(capsule_top + 16.0),
                    };
                    dc.DrawText(
                        &ch,
                        &self.typo.dock_format,
                        &r,
                        &self.dev.muted_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
                if overflow_right > 0 {
                    let ch: Vec<u16> = "›".encode_utf16().collect();
                    let r = D2D_RECT_F {
                        left: (ox + w - DOCK_PAD_X_DIP).max(ox + 2.0),
                        top: capsule_top + 4.0,
                        right: (ox + w - 2.0).max(ox + 4.0),
                        bottom: (h - 4.0).max(capsule_top + 16.0),
                    };
                    dc.DrawText(
                        &ch,
                        &self.typo.dock_format,
                        &r,
                        &self.dev.muted_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
                if use_cf {
                    dc.PopLayer();
                    dc.SetTransform(&cf_base_xf);
                }
                drop(flat);
                dc.EndDraw(None, None)
                    .map_err(|e| self.dev.map_present_error(e.code().0))?;
                dc.SetTarget(None);

                let hr = surface.swap_chain.Present(0, DXGI_PRESENT(0));
                if hr.is_err() {
                    return Err(self.dev.map_present_error(hr.0));
                }
                // Visual content is already bound & committed in create_window_surface / resize_surface;
                // DXGI flip-model Present notifies DWM directly without a synchronous DComp Commit stall.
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
            compact_float_t: f32,
        ) -> Result<(), GpuError> {
            let scale = 96.0 / surface.dpi.max(96.0);
            let canvas_w = surface.width_px as f32 * scale;
            let w = anim_width_dip.unwrap_or(canvas_w).clamp(100.0, canvas_w);
            let ox = (canvas_w - w) * 0.5;
            let h = surface.height_px as f32 * scale;

            let mut flat = surface.flat.borrow_mut();
            flat.begin_dock(items.iter().position(|item| item.is_hovered), items.iter().position(|item| item.is_active));
            let palette = self.current_palette();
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

                let cf = compact_float_t.clamp(0.0, 1.10);
                let use_cf = cf > 0.002;
                let mut cf_base_xf = Default::default();
                if use_cf {
                    dc.GetTransform(&mut cf_base_xf);
                    let dock_scale = luma_ui::edge_shelf::compact_scale(cf);
                    let dock_alpha = (1.0 - 0.38 * cf).clamp(0.55, 1.0);
                    let cx_anchor = canvas_w * 0.5;
                    let cy_anchor = h;
                    let mut m = cf_base_xf;
                    m.M11 = dock_scale;
                    m.M22 = dock_scale;
                    m.M31 = cx_anchor * (1.0 - dock_scale);
                    m.M32 = cy_anchor * (1.0 - dock_scale);
                    dc.SetTransform(&m);
                    let cf_params = D2D1_LAYER_PARAMETERS1 {
                        contentBounds: D2D_RECT_F { left: 0.0, top: 0.0, right: canvas_w, bottom: h },
                        geometricMask: std::mem::ManuallyDrop::new(None),
                        maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                        maskTransform: { let mut mt = D2D1_LAYER_PARAMETERS1::default().maskTransform; mt.M11 = 1.0; mt.M22 = 1.0; mt },
                        opacity: dock_alpha,
                        opacityBrush: std::mem::ManuallyDrop::new(None),
                        layerOptions: D2D1_LAYER_OPTIONS1_NONE,
                    };
                    dc.PushLayer(&cf_params, None);
                }

                let cap_top = if h > COMPACT_DOCK_CAPSULE_HEIGHT_DIP + 4. { h - COMPACT_DOCK_CAPSULE_HEIGHT_DIP } else { 0. };
                let body = luma_ui::RectF::new(ox + 0.5, cap_top + 0.5, (w - 1.).max(1.), (h - cap_top - 1.).max(1.));
                let body_radius = self.luma_canvas.borrow().draw_shelf_frame(body, &palette, surface.dpi, drop_highlight);

                if !items.is_empty() {
                    let slots = detailed_dock_slots_dip(
                        items.iter().map(|item| (item.presence, item.hover_lift)), canvas_w, w, h,
                    );
                    for (idx, (item, geometry)) in items.iter().zip(slots).enumerate() {
                        if !geometry.visible { continue; }
                        let p = geometry.presence;
                        let left = geometry.left;
                        let right = geometry.right;
                        let pill_rect = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left, top: geometry.card_top, right, bottom: geometry.card_bottom,
                            },
                            radiusX: 7.0,
                            radiusY: 7.0,
                        };
                        if dragging_idx == Some(idx) {
                            continue;
                        }
                        let slot = luma_ui::RectF::new(left, pill_rect.rect.top, right - left,
                            pill_rect.rect.bottom - pill_rect.rect.top);
                        self.luma_canvas.borrow().draw_dock_uplight(body, body_radius, slot, palette.accent,
                            flat.active(idx), flat.hover(idx).max(item.hover_lift), p);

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
                        let has_icon = geometry.icon_sz > 0.;
                        if has_icon {
                            let (x, y, edge) = super::dock_icon_rect(geometry.icon_x, geometry.icon_y,
                                geometry.icon_sz, surface.dpi, use_cf || item.presence < 0.999);
                            let icon_rect = D2D_RECT_F { left: x, top: y, right: x + edge, bottom: y + edge };
                            if !self.draw_cached_icon(item.icon_key, &icon_rect, p) {
                                self.luma_canvas.borrow().draw_unknown_app(
                                    luma_ui::RectF::new(x, y, edge, edge), &palette, p);
                            }
                        }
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

                if use_cf {
                    dc.PopLayer();
                    dc.SetTransform(&cf_base_xf);
                }

                drop(flat);
                dc.EndDraw(None, None)
                    .map_err(|e| self.dev.map_present_error(e.code().0))?;
                dc.SetTarget(None);

                let hr = surface.swap_chain.Present(0, DXGI_PRESENT(0));
                if hr.is_err() {
                    return Err(self.dev.map_present_error(hr.0));
                }
                // Visual content is already bound & committed in create_window_surface / resize_surface;
                // DXGI flip-model Present notifies DWM directly without a synchronous DComp Commit stall.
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
            tile_scroll: f32,
            tiles: &[StartMenu2TileVisual],
            file_shortcuts: &[StartMenu2FileShortcutVisual],
            power_menu_t: f32,
            power_show_hibernate: bool,
            pending_power_confirm: Option<usize>,
            user_name: &str,
            user_avatar_icon_key: Option<u64>,
            task_manager_icon_key: Option<u64>,
            tab_t: f32,
            open_progress: f32,
            slide_origin: StartMenuSlideOrigin,
            cursor_dip: Option<(f32, f32)>,
            ripples: &luma_ui::RipplePool,
            pane: &luma_ui::menu::start_frame::StartPane,
        ) -> Result<StartMenuFrame, GpuError> {
            use luma_ui::menu::start_frame::{start_tabs, START_TAB_RADIUS, START_FILE_RADIUS};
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
                    return Ok(StartMenuFrame::default());
                }

                // 180Hz screen-edge slide-in / slide-out (clipped at window edge, zero shrink-scale)
                let ease = 1.0 - (1.0 - p).powi(3);
                let sc = 1.0f32;
                let pw = w;
                let ph = h;
                let ox = 0.0f32;
                let slide_dist = h + 18.0;
                let oy = match slide_origin {
                    StartMenuSlideOrigin::BottomDock | StartMenuSlideOrigin::BottomStartButton => (1.0 - ease) * slide_dist,
                    StartMenuSlideOrigin::TopStartButton => -(1.0 - ease) * slide_dist,
                };
                let mut frame = StartMenuFrame::new(w, h, oy);
                self.luma_canvas.borrow_mut().set_proximity_reveal(cursor_dip);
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
                let ink_panel = |frame: &mut StartMenuFrame, shape: &D2D1_ROUNDED_RECT| {
                    let r = shape.rect;
                    let bounds = luma_ui::RectF::new(r.left, r.top, r.right - r.left, r.bottom - r.top);
                    frame.panel(bounds, shape.radiusX);
                    self.luma_canvas.borrow().draw_ripples_for_card(ripples, bounds, &self.current_palette(), p);
                };
                self.luma_canvas.borrow().draw_ink_layer(ripples, &self.current_palette(), p, luma_ui::RippleLayer::Base);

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
                    ink_panel(&mut frame, &rail_bg);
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
                        frame.push_rounded(StartMenu2Hit::RailAction(ri), &rrc);
                        if ri == 1 {
                            pane.draw_folder(&self.luma_canvas.borrow(),
                                luma_ui::RectF::new(ox + rl, oy + rt, rr - rl, rb - rt), &self.current_palette(), panel_alpha);
                            continue;
                        }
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
                            let pal_sm = if self.light_theme.get() {
                                luma_ui::theme::LumaPalette::light()
                            } else {
                                luma_ui::theme::LumaPalette::dark()
                            };
                            let sm_ic_col = if ract || rhov { pal_sm.text_primary } else { pal_sm.text_secondary };
                            match ri {
                                2 => {
                                    let dst = luma_ui::RectF::new(icx - 10., icy - 10., 20., 20.);
                                    if !self.draw_cached_icon(task_manager_icon_key, &dst.to_d2d(), 1.) {
                                        self.luma_canvas.borrow().draw_flat_symbol(dst, luma_ui::icons::LumaIcon::Monitor, sm_ic_col);
                                    }
                                }
                                3 => {
                                    if let Ok(ibr) = dc.CreateSolidColorBrush(&sm_ic_col.to_d2d(), None) {
                                        luma_ui::icons::d2d::draw_icon(dc, &ibr, luma_ui::icons::LumaIcon::Settings, icx, icy, 16.5, sm_ic_col);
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
                    ink_panel(&mut frame, &sr);
                    dc.DrawRoundedRectangle(
                        &sr,
                        if !query.trim().is_empty() { &self.dev.accent_brush } else { &self.dev.border_brush },
                        if !query.trim().is_empty() { 1.4 } else { 1.0 },
                        None,
                    );
                    let search_display = if query.trim().is_empty() {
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
                        if query.trim().is_empty() { &self.dev.muted_brush } else { &self.dev.text_brush },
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
                        frame.clip_to(luma_ui::RectF::new(
                            cr.rect.left - 1., sr.rect.bottom + 2., cr.rect.right - cr.rect.left + 2.,
                            clip_top_base + SM2_CLIP_H_DIP - sr.rect.bottom,
                        ));
                        let mut rx = cr.rect.right - 6.0;
                        for (i, act_lbl) in c.actions.iter().enumerate().rev() {
                            let bl = rx - btn_w;
                            let br = D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F { left: bl, top: clip_top + 4.0, right: rx, bottom: clip_top + SM2_CLIP_H_DIP - 4.0 },
                                radiusX: 6.0,
                                radiusY: 6.0,
                            };
                            frame.push_rounded(StartMenu2Hit::ClipboardAction(i), &br);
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

                    frame.reset_clip();
                    let body_top = if has_clip {
                        clip_top_base + SM2_CLIP_H_DIP + 10.0
                    } else {
                        oy + SM2_PAD_DIP + SM2_SEARCH_H_DIP + 10.0
                    };
                    let footer_top = oy + ph - 14.0;
                    let body_h = (footer_top - body_top).max(60.0);

                    if !query.trim().is_empty() {
                        let mut flat = surface.flat.borrow_mut();
                        flat.begin(match hovered_hit {
                            StartMenu2Hit::SearchResult(i) => Some(usize::MAX - i),
                            _ => None,
                        });
                        let row_h = 44.0f32;
                        for (i, row) in search_rows.iter().take(9).enumerate() {
                            let ry = body_top + (i as f32) * row_h;
                            if ry + row_h > body_top + body_h {
                                break;
                            }
                            let kind = luma_ui::flat_app::Row::Search { badge: &row.badge, detail: &row.subtitle };
                            let rect = kind.bounds(luma_ui::RectF::new(ox + SM2_LEFT_X_DIP, ry,
                                pw - SM2_PAD_DIP - SM2_LEFT_X_DIP, row_h), false);
                            frame.push(StartMenu2Hit::SearchResult(i), rect, kind.radius());
                            let pressed = hovered_hit == StartMenu2Hit::SearchResult(i) && super::shell_pointer_pressed();
                            self.luma_canvas.borrow().draw_flat_row(rect, kind, &row.title, row.is_selected,
                                &self.current_palette(), luma_ui::flat_app::Feedback::pointer(
                                    flat.hover(usize::MAX - i), pressed), 1.,
                                |dst| self.draw_cached_icon(row.icon_key, &dst.to_d2d(), 1.));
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
                        frame.clip_to(luma_ui::RectF::new(left_x, body_top, left_w, body_h));
                        dc.PushAxisAlignedClip(&left_clip, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);

                        let gt = letter_grid_t.clamp(0.0, 1.0);
                        let list_alpha = (1.0 - gt * 1.35).clamp(0.0, 1.0);
                        if list_alpha > 0.02 && !alpha_rows.is_empty() {
                            let mut flat = surface.flat.borrow_mut();
                            flat.begin(match hovered_hit {
                                StartMenu2Hit::AlphaHeader(i) | StartMenu2Hit::AlphaFolder(i)
                                    | StartMenu2Hit::AlphaApp(i) if list_alpha > 0.5 => Some(i),
                                _ => None,
                            });
                            let fallback_prefix;
                            let prefix: &[f32] = if alpha_prefix_y.len() == alpha_rows.len() + 1 {
                                alpha_prefix_y
                            } else {
                                fallback_prefix = compute_sm2_alpha_prefix_heights(alpha_rows);
                                &fallback_prefix
                            };
                            let first_idx = prefix.partition_point(|&off| off < scroll_y_dip).saturating_sub(1);
                            let projection = luma_ui::menu::start_frame::LetterList::new(
                                luma_ui::RectF::new(left_x, body_top, left_w, body_h), gt,
                                luma_ui::current_motion_budget().allows_physics_transform,
                            );
                            projection.draw(&self.luma_canvas.borrow(), || {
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
                                    use luma_ui::flat_app::{Feedback, Row};
                                    let (kind, hit) = if row.is_header {
                                        (Row::Header, StartMenu2Hit::AlphaHeader(i))
                                    } else if row.is_folder {
                                        (Row::Folder(row.folder_expanded), StartMenu2Hit::AlphaFolder(i))
                                    } else {
                                        (Row::Application, StartMenu2Hit::AlphaApp(i))
                                    };
                                    let rect = kind.bounds(luma_ui::RectF::new(left_x, cy, left_w, rh),
                                        row.indented && !row.is_folder && !row.is_header);
                                    frame.push(hit, projection.bounds(rect), kind.radius());
                                    let pressed = hovered_hit == hit && list_alpha > 0.5 && super::shell_pointer_pressed();
                                    let alpha = list_alpha * row_t;
                                    self.luma_canvas.borrow().draw_flat_row(rect, kind, &row.label, false,
                                        &self.current_palette(), Feedback::pointer(flat.hover(i), pressed), alpha,
                                        |dst| self.draw_cached_icon(row.icon_key, &dst.to_d2d(), alpha));
                                }
                            });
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

                            // 列表重新占主导时恢复命中，淡出的字母不再抢点击。
                            let grid_owns_hits = luma_ui::menu::start_frame::grid_owns_pointer(gt);
                            if grid_owns_hits { frame.begin_grid(); }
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
                                    if grid_owns_hits { frame.push_rounded(StartMenu2Hit::AlphaJumpCell(i), &cr); }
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
                        frame.reset_clip();
                        let div_x = left_x + left_w + SM2_COL_GAP_DIP * 0.5;
                        dc.FillRectangle(
                            &D2D_RECT_F { left: div_x, top: body_top + 4.0, right: div_x + 1.0, bottom: body_top + body_h - 4.0 },
                            &self.dev.border_brush,
                        );

                        // 标签和文件卡片共用当前帧的布局与反馈。
                        let right_x = left_x + left_w + SM2_COL_GAP_DIP;
                        let right_w = (ox + pw - SM2_PAD_DIP - right_x).max(120.0);
                        let tt_clamped = tab_t.clamp(0.0, 1.0);
                        let tabs = start_tabs(right_x, body_top);
                        for (i, r) in tabs.iter().copied().enumerate() {
                            frame.push(StartMenu2Hit::RightTab(i), r, START_TAB_RADIUS);
                        }
                        pane.draw_tabs(&self.luma_canvas.borrow(), tabs, tt_clamped, &self.current_palette(), panel_alpha);

                        let tile_top = body_top + SM2_RIGHT_HDR_H_DIP + 8.0;
                        let right_clip = D2D_RECT_F {
                            left: right_x - 2.0, top: tile_top - 4.0,
                            right: right_x + right_w + 2.0, bottom: body_top + body_h + 2.0,
                        };
                        dc.PushAxisAlignedClip(&right_clip, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                        frame.clip_to(luma_ui::RectF::new(
                            right_clip.left, right_clip.top, right_clip.right - right_clip.left,
                            right_clip.bottom - right_clip.top,
                        ));
                        if tt_clamped < 0.99 {
                            let tab_slide_x = -tt_clamped * (right_w + 18.0);
                            let limit = start_tile_scroll_limit(tiles, body_h);
                            let offset = tile_scroll.clamp(0., limit);
                            let rects = compute_sm2_tile_rects_dip(tiles, right_x + tab_slide_x, tile_top - offset, right_w);
                            for (i, (tile, &(tl0, tt0, tr0, tb0))) in tiles.iter().zip(rects.iter()).enumerate() {
                                if tb0 < tile_top - 4. { continue; }
                                if tt0 > body_top + body_h {
                                    break;
                                }
                                // Staggered spring unfold for Pinned Tiles (scale 0.86 -> 1.0 + 10 DIP glide)
                                let delay = ((i as f32) * 0.045).min(0.28);
                                let tp = ((p - delay) / (1.0 - delay).max(0.2)).clamp(0.0, 1.0);
                                let te = 1.0 - (1.0 - tp).powi(3);
                                if te <= 0.02 { continue; }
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
                                let hov_t = crate::luma_popups::win_luma_popups::smooth_hover(3, 500u32 + i as u32, hov);
                                let prs_t = crate::luma_popups::win_luma_popups::smooth_hover(3, 600u32 + i as u32, prs);
                                let lift = -prs_t;
                                let extra_sc = 1.0 - prs_t * 0.035;
                                let c_cx = (tl + tr) * 0.5;
                                let c_cy = (tt + tb) * 0.5 - lift;
                                let c_hw = (tr - tl) * 0.5 * extra_sc;
                                let c_hh = (tb - tt) * 0.5 * extra_sc;
                                let tl = c_cx - c_hw;
                                let tr = c_cx + c_hw;
                                let tt = c_cy - c_hh;
                                let tb = c_cy + c_hh;
                                let tile_r = luma_ui::RectF::new(tl, tt, (tr - tl).max(16.0), (tb - tt).max(16.0));
                                let pal = self.current_palette();
                                let mut lc = self.luma_canvas.borrow_mut();
                                lc.set_proximity_reveal(cursor_dip);
                                if right_tab == 0 { frame.push(StartMenu2Hit::PinnedTile(i), tile_r, 0.); }
                                lc.draw_start_tile(tile_r, &tile.title, &pal, hov_t, prs_t, te, |r| {
                                        self.draw_cached_icon(tile.icon_key, &D2D_RECT_F {
                                            left: r.x, top: r.y, right: r.right(), bottom: r.y + r.h
                                        }, te)
                                    });
                            }
                            self.luma_canvas.borrow().draw_tile_scroll(luma_ui::RectF::new(
                                right_x, tile_top, right_w + 2., body_top + body_h - tile_top
                            ), offset, limit, &self.current_palette());
                        }
                        if tt_clamped > 0.01 {
                            // Stage K r152: Embedded Luma Files quick-access & local-drive grid sliding smoothly side-by-side
                            let tab_slide_x = (1.0 - tt_clamped) * (right_w + 18.0);
                            let f_rects = compute_sm2_file_shortcut_rects_dip(file_shortcuts.len(), right_x + tab_slide_x, tile_top, right_w);
                            for (i, (sc_item, &(fl, ft, fr, fb))) in file_shortcuts.iter().zip(f_rects.iter()).enumerate() {
                                if fb > body_top + body_h {
                                    break;
                                }
                                let card = luma_ui::RectF::new(fl, ft, fr - fl, fb - ft);
                                if right_tab == 1 {
                                    frame.push(StartMenu2Hit::FileShortcut(i), card, START_FILE_RADIUS);
                                }
                                pane.draw_file(&self.luma_canvas.borrow(), i, card, &sc_item.glyph,
                                    &sc_item.title, &sc_item.subtitle, &self.current_palette(), panel_alpha);
                            }
                        }
                        dc.PopAxisAlignedClip();
                    }

                    self.luma_canvas.borrow().draw_ink_layer(ripples, &self.current_palette(), p, luma_ui::RippleLayer::Top);
                    // 4. Centered Animated Power & Session Dialog with dimmed scrim & solid opaque backdrop
                    let pt = power_menu_t.clamp(0.0, 1.0);
                    if pt > 0.02 {
                        frame.begin_power();
                        let pe = 1.0 - (1.0 - pt).powi(3);
                        if let Ok(scrim) = dc.CreateSolidColorBrush(
                            &D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.44 * pe },
                            None,
                        ) {
                            dc.FillRoundedRectangle(&panel, &scrim);
                        }
                        let ((ml, mt, mr, mb), prows) = compute_sm2_power_menu_dip(power_show_hibernate);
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
                    ink_panel(&mut frame, &pop);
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
                            let pactions = sm2_power_menu_actions(power_show_hibernate);
                            for (pi, &(rl, rt, rr, rb)) in prows.iter().enumerate() {
                                let label = match pactions.get(pi).copied() {
                                    Some(Sm2PowerAction::Sleep) => "睡眠",
                                    Some(Sm2PowerAction::Hibernate) => "休眠",
                                    Some(Sm2PowerAction::Lock) => "锁定",
                                    Some(Sm2PowerAction::Restart) => {
                                        if pending_power_confirm == Some(pi) { "再次点击确认重启" } else { "重启" }
                                    }
                                    Some(Sm2PowerAction::Shutdown) => {
                                        if pending_power_confirm == Some(pi) { "再次点击确认关机" } else { "关机" }
                                    }
                                    Some(Sm2PowerAction::RestartExplorer) => "重启资源管理器",
                                    Some(Sm2PowerAction::SafeExit) => {
                                        if pending_power_confirm == Some(pi) { "再次点击安全退出" } else { "安全退出壳层" }
                                    }
                                    None => "",
                                };
                                let rrc = D2D1_ROUNDED_RECT {
                                    rect: D2D_RECT_F { left: ox + rl, top: oy + rt + dy_p, right: ox + rr, bottom: oy + rb + dy_p },
                                    radiusX: 8.0,
                                    radiusY: 8.0,
                                };
                                frame.push_rounded(StartMenu2Hit::PowerAction(pi), &rrc);
                                let phov = hovered_hit == StartMenu2Hit::PowerAction(pi);
                                let armed = pending_power_confirm == Some(pi);
                                if armed {
                                    dc.FillRoundedRectangle(&rrc, &self.dev.pill_active_brush);
                                    dc.DrawRoundedRectangle(&rrc, &self.dev.accent_brush, 1.15, None);
                                } else if phov {
                                    dc.FillRoundedRectangle(&rrc, &self.dev.pill_active_brush);
                                }
                                self.draw_reveal_highlight(&rrc, cursor_dip, 110.0, 0.14, 0.56);
                                let pu16: Vec<u16> = label.encode_utf16().collect();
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

                    if !ripples.ripples.is_empty() {
                        let pal = self.current_palette();
                        let lc = self.luma_canvas.borrow();
                        lc.draw_ink_layer(ripples, &pal, p, luma_ui::RippleLayer::Overlay);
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
                Ok(frame)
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


        /// Stage K r230: Renders the custom right-click context menu & cascading submenu
        /// via unified `luma-ui` frosted glass shell with full spring open & collapse animation.
        #[allow(clippy::too_many_arguments)]
        pub fn render_context_menu(
            &self,
            surface: &WindowSurface,
            labels: &[String],
            hovered_idx: Option<usize>,
            highlight_y_dip: Option<f32>,
            open_progress: f32,
            fold_from_top: bool,
            fold_from_left: bool,
            scroll: Option<(&luma_ui::ScrollBar, luma_ui::ScrollMetrics)>,
        ) -> Result<(), GpuError> {
            self.render_with_luma_canvas(surface, None, |canvas, palette, w, h| {
                crate::luma_popups::win_luma_popups::render_luma_context_menu(
                    canvas,
                    palette,
                    w,
                    h,
                    labels,
                    hovered_idx,
                    highlight_y_dip,
                    open_progress,
                    fold_from_top,
                    fold_from_left,
                );
                if let Some((bar, metrics)) = scroll {
                    bar.draw_styled(canvas, metrics, palette.text_muted, palette.text_primary,
                        ((open_progress - 0.8) * 5.).clamp(0., 1.));
                }
            })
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
                                        color: self.current_palette().accent.with_alpha(0.34).to_d2d(),
                                    },
                                    D2D1_GRADIENT_STOP {
                                        position: 1.0,
                                        color: self.current_palette().accent.with_alpha(0.0).to_d2d(),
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
            closing: bool,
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
                    opacity: if closing { fade_t } else { 1. },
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
                        if closing { 1. } else { fade_t },
                        D2D1_INTERPOLATION_MODE_LINEAR,
                        None,
                        None,
                    );
                    drew_blur = true;
                }
                // Light neutral obsidian veil (0.36) so blurred desktop bright contours remain clearly visible!
                if let Ok(scrim) = dc.CreateSolidColorBrush(
                    &D2D1_COLOR_F { r: 0.05, g: 0.05, b: 0.055, a: if drew_blur { 0.24 } else { 0.60 } * if closing { 1. } else { fade_t } },
                    None,
                ) {
                    dc.FillRectangle(&D2D_RECT_F { left: 0.0, top: 0.0, right: w, bottom: h }, &scrim);
                }

                let palette = luma_ui::LumaPalette::for_dark_mode(!self.light_theme.get());
                let canvas = self.luma_canvas.borrow();
                for (i, g) in groups.iter().take(8).enumerate() {
                    let bounds = luma_ui::alt_tab::group_rect(w, groups.len(), i);
                    canvas.draw_switcher_group(bounds, &format!("{} ({})", g.app_name, g.count),
                        g.hovered, &palette, |r| self.draw_cached_icon(g.icon_key, &r.to_d2d(), 1.));
                }

                let build_3d_quad = |rect: &D2D_RECT_F, angle_rad: f32, off_x: f32, off_y: f32| {
                    let pivot_x = rect.right;
                    let cy = (rect.top + rect.bottom) * 0.5;
                    let mat = super::build_d2d_perspective_y_matrix(pivot_x, cy, angle_rad, luma_ui::alt_tab::CAMERA);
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
                    let angle_rad = -luma_ui::alt_tab::TILT * tilt;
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
                    let mut rect = self.cached_bitmap_fit_rect(item.tex_key, &inner_rc).unwrap_or(outer_rc);
                    let offset = (inner_rc.right - rect.right) * tilt;
                    rect.left += offset;
                    rect.right += offset;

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
                            let left = p_tl.X.max(p_bl.X);
                            let top = p_tl.Y.max(p_tr.Y);
                            let face = luma_ui::RectF::new(left, top, p_tr.X.min(p_br.X) - left, p_bl.Y.min(p_br.Y) - top);
                            if let Ok(bg) = dc.CreateSolidColorBrush(&palette.card_bg.with_alpha(0.97).to_d2d(), None) {
                                dc.FillGeometry(&quad, &bg, None);
                            }
                            canvas.draw_switcher_identity(face, &item.app_group, &item.title, &palette, 1.,
                                |r| self.draw_cached_icon(item.icon_key, &r.to_d2d(), 1.));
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

                // 每个窗口只绘制一次，飞行时不留空白卡片。
                for i in (0..rows.len()).rev() {
                    let item = &rows[i];
                    let slot = &slots[i];
                    if i == selected_idx || (prev_selected_idx == Some(i) && ret_progress > 0.02) {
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

                canvas.draw_switcher_status(w, h, selected_subtitle, &palette);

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

    type ClockBoost = unsafe extern "system" fn(windows::core::BOOL) -> windows::core::HRESULT;
    type ClockWait = unsafe extern "system" fn(u32, *const HANDLE, u32) -> u32;

    // 缓存系统合成时钟入口，兼容未导出时钟接口的系统。
    fn clock_api() -> Option<(ClockBoost, ClockWait)> {
        use std::sync::OnceLock;
        use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
        use windows::core::{s, w};
        static API: OnceLock<Option<(ClockBoost, ClockWait)>> = OnceLock::new();
        type Proc = unsafe extern "system" fn() -> isize;
        *API.get_or_init(|| unsafe {
            let module = GetModuleHandleW(w!("dcomp.dll")).ok()?;
            let boost = GetProcAddress(module, s!("DCompositionBoostCompositorClock"))?;
            let wait = GetProcAddress(module, s!("DCompositionWaitForCompositorClock"))?;
            Some((std::mem::transmute::<Proc, ClockBoost>(boost),
                  std::mem::transmute::<Proc, ClockWait>(wait)))
        })
    }

    pub fn boost_compositor_clock(enable: bool) -> Result<(), GpuError> {
        let Some((boost, _)) = clock_api() else { return Ok(()) };
        unsafe { boost(enable.into()) }.ok().map_err(|e| GpuError::HResult(e.code().0 as u32))
    }

    pub fn wait_compositor_clock_raw(
        cancel_handles: &[HANDLE],
        timeout_ms: u32,
    ) -> (u32, CompositorClockResult) {
        let count = cancel_handles.len() as u32;
        let raw = if let Some((_, wait)) = clock_api() {
            unsafe { wait(count, cancel_handles.as_ptr(), timeout_ms) }
        } else {
            use windows::Win32::System::Threading::WaitForMultipleObjects;
            let tick = timeout_ms.min(16);
            let status = if cancel_handles.is_empty() {
                std::thread::sleep(std::time::Duration::from_millis(tick.into()));
                0x102
            } else {
                unsafe { WaitForMultipleObjects(cancel_handles, false, tick) }.0
            };
            if status == 0x102 && timeout_ms >= 16 { count } else { status }
        };
        (raw, classify_compositor_wait(raw, count))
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
        // 12*2 + 3*132 + 2*8 = 24 + 396 + 16 = 436
        assert!((w - 436.0).abs() < 1e-3);
        assert_eq!(hit_test_dock_item(5.0, 3, w), None);
        assert_eq!(hit_test_dock_item(20.0, 3, w), Some(0));
        assert_eq!(hit_test_dock_item(160.0, 3, w), Some(1));
        assert_eq!(hit_test_dock_item(310.0, 3, w), Some(2));
        assert_eq!(hit_test_dock_item(430.0, 3, w), None);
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
        // 12*2 + 4*50 + 3*5 = 24 + 200 + 15 = 239
        assert!((w - 239.0).abs() < 1e-3);
        assert_eq!(hit_test_dock_item_styled(20.0, 4, w, true), Some(0));
        assert_eq!(hit_test_dock_item_styled(75.0, 4, w, true), Some(1));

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
        assert!((h - 134.0).abs() < 1e-3);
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
    fn tray_mixed_layout_reuses_the_rendered_module_slots_for_app_hits() {
        let modules = ["tray", "network_dual", "tray", "clock"].map(|id| TopbarModuleVisual {
            id: id.into(), label: String::new(), width_dip: if id == "tray" { 24. } else { 44. },
            active: false, badge_count: 0,
        });
        let layout = compute_topbar_right_layout_v4(1280., 36., 2, 1, 0., &modules);
        assert_eq!(layout.tray_slots, vec![layout.module_slots[0], layout.module_slots[2]]);
        for (idx, cell) in layout.module_slots.iter().enumerate() {
            let expected = if idx % 2 == 0 { TopbarControlHit::TrayIcon(idx / 2) } else { TopbarControlHit::SystemModule(idx) };
            assert_eq!(hit_test_topbar_controls_v4((cell.0 + cell.2) / 2., 10., 1280., 36., 2, 1, 0., &modules), expected);
        }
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

        // r253: overflow chevron (^) is ALWAYS at the leftmost end of the right-side cluster,
        // so geometry strictly follows overflow < screenshot < tray_slots < control_center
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
        assert!(ov.0 < shot.0);
        assert!(shot.0 < l1.tray_slots[0].0);
        assert!(l1.tray_slots[0].0 < cc.0);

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
    fn start_bar_visual_hit_and_ink_agree_even_at_nonstandard_heights() {
        for (bottom, h) in [(false, 48.), (true, 36.), (true, 48.)] {
            let (l, t, r, b) = topbar_start_pill_rect_dip(h, bottom);
            let hit = |x, y| hit_test_topbar_at(x, y, 1920., h, 0, 0, 0., &[], bottom);
            assert_eq!(hit(l - 4., 0.), TopbarControlHit::StartPill);
            assert_eq!(hit(r + 3.9, h), TopbarControlHit::StartPill);
            for x in [r + 4., 60., 80., 99.] {
                assert_eq!(hit(x, h / 2.), TopbarControlHit::None);
            }
            let (x, y, w, height, _) = topbar_hit_surface_dip(
                hit(l, t), 1920., h, 0, 0, 0., &[], bottom).unwrap();
            assert_eq!((x, y, x + w, y + height), (l, t, r, b));
        }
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

// D2D 接口按紧密行距读取，尺寸必须与完整像素缓冲区一致。
#[cfg(any(windows, test))]
fn exact_icon_buffer(width: u32, height: u32, bytes: usize) -> bool {
    width != 0 && height != 0 && width.checked_mul(4)
        .and_then(|stride| stride.checked_mul(height))
        .is_some_and(|total| total as usize == bytes)
}

#[cfg(any(windows, test))]
fn matches_icon_backing(stored: Option<&(u32, u32, Vec<u8>)>, width: u32, height: u32, pixels: &[u8]) -> bool {
    stored.is_some_and(|(w, h, data)| *w == width && *h == height && data.as_slice() == pixels)
}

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
    fn alttab_hit_testing_uses_the_selected_page_and_rendered_group_position() {
        for (w, h, n) in [(1280., 720., 52), (2560., 1440., 25), (640., 420., 17)] {
            let page = luma_ui::alt_tab::page(w, h, n, n - 1);
            let (slots, hero) = compute_alttab_fullscreen_slots(w, h, page.len());
            for (i, slot) in slots.iter().enumerate() {
                assert_eq!(hit_test_alttab_fullscreen(slot.right - 2., (slot.top + slot.bottom) / 2.,
                    w, h, 8, n, n - 1), AltTabHitTarget::WindowRow(page.start + i));
            }
            assert_eq!(hit_test_alttab_fullscreen(hero.left + 12., hero.top + 12., w, h, 8, n, n - 1),
                AltTabHitTarget::WindowRow(n - 1));
            let r = luma_ui::alt_tab::group_rect(w, 8, 7);
            assert_eq!(hit_test_alttab_fullscreen(r.x + 3., r.y + 3., w, h, 8, n, n - 1),
                AltTabHitTarget::GroupChip(7));
        }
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
    fn icon_upload_rejects_stride_mismatch_and_stale_backing() {
        assert!(exact_icon_buffer(128, 128, 65536));
        assert!(!exact_icon_buffer(32, 32, 65536));
        assert!(!exact_icon_buffer(0, 1, 0));
        assert!(!exact_icon_buffer(u32::MAX, 1, 4));
        let backing = (2, 1, vec![0; 8]);
        assert!(matches_icon_backing(Some(&backing), 2, 1, &[0; 8]));
        assert!(!matches_icon_backing(Some(&backing), 1, 2, &[0; 8]));
        assert!(!matches_icon_backing(Some(&backing), 2, 1, &[1; 8]));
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

    #[test]
    fn r176_bottom_mode_cc_volume_calendar_and_start_origin() {
        // 1. Control Center in Bottom mode: bottom-anchored + [控制]/[监视] at bottom
        let (main_h, _) = compute_cc_desktop_layout_dip(8, 2, false);
        let h = 540.0f32;
        let y_off = (h - main_h).max(0.0);
        if y_off > 10.0 {
            assert_eq!(
                hit_test_control_center_modular_ex(30.0, 5.0, CONTROL_CENTER_WIDTH_DIP, h, 0, 8, 2, false, true),
                ControlCenterAction::None
            );
        }
        assert_eq!(
            hit_test_control_center_modular_ex(30.0, h - 24.0, CONTROL_CENTER_WIDTH_DIP, h, 0, 8, 2, false, true),
            ControlCenterAction::None
        );
        assert_eq!(
            hit_test_control_center_modular_ex(CONTROL_CENTER_WIDTH_DIP - 24.0, h - 24.0, CONTROL_CENTER_WIDTH_DIP, h, 0, 8, 2, false, true),
            ControlCenterAction::ToggleEditMode
        );
        assert_eq!(
            hit_test_control_center_modular_ex(30.0, y_off + 24.0, CONTROL_CENTER_WIDTH_DIP, h, 0, 8, 2, false, true),
            ControlCenterAction::CcGridTile(0)
        );

        // 2. Volume Popup in Bottom mode: collapsed content anchored to bottom of swapchain
        let full_h = 460.0f32;
        let collapsed_h = compute_volume_popup_height_dip_v2(2, false, 0, full_h).0;
        let vol_off = (full_h - collapsed_h).max(0.0);
        assert_eq!(
            hit_test_volume_popup_v2_ex(40.0, 10.0, VOLUME_POPUP_WIDTH_DIP, full_h, 2, false, 0, 0, true),
            VolumePopupAction::None
        );
        assert_eq!(
            hit_test_volume_popup_v2_ex(40.0, full_h - 24.0, VOLUME_POPUP_WIDTH_DIP, full_h, 2, false, 0, 0, true),
            VolumePopupAction::OpenSoundSettings
        );
        assert_eq!(
            hit_test_volume_popup_v2_ex(30.0, vol_off + 70.0, VOLUME_POPUP_WIDTH_DIP, full_h, 2, false, 0, 0, true),
            VolumePopupAction::ToggleMute
        );

        // 3. Interactive Calendar hit-testing (Day / Month / Year views)
        assert_eq!(
            hit_test_clock_calendar(40.0, 46.0, CLOCK_POPUP_WIDTH_DIP, CLOCK_CALENDAR_HEIGHT_DIP, 0),
            ClockPopupAction::CalJumpToday
        );
        assert_eq!(
            hit_test_clock_calendar(40.0, 84.0, CLOCK_POPUP_WIDTH_DIP, CLOCK_CALENDAR_HEIGHT_DIP, 0),
            ClockPopupAction::CalZoomOut
        );
        assert_eq!(
            hit_test_clock_calendar(CLOCK_POPUP_WIDTH_DIP - 60.0, 84.0, CLOCK_POPUP_WIDTH_DIP, CLOCK_CALENDAR_HEIGHT_DIP, 0),
            ClockPopupAction::CalPrev
        );
        assert_eq!(
            hit_test_clock_calendar(CLOCK_POPUP_WIDTH_DIP - 24.0, 84.0, CLOCK_POPUP_WIDTH_DIP, CLOCK_CALENDAR_HEIGHT_DIP, 0),
            ClockPopupAction::CalNext
        );
        assert_eq!(
            hit_test_clock_calendar(30.0, 140.0, CLOCK_POPUP_WIDTH_DIP, CLOCK_CALENDAR_HEIGHT_DIP, 0),
            ClockPopupAction::CalCell(0)
        );
        assert_eq!(
            hit_test_clock_calendar(30.0, 130.0, CLOCK_POPUP_WIDTH_DIP, CLOCK_CALENDAR_HEIGHT_DIP, 1),
            ClockPopupAction::CalCell(0)
        );
        assert_eq!(cal_day_slot_date(2026, 12, 0), (2026, 11, 30, false));
        assert_eq!(cal_day_slot_date(2026, 12, 1), (2026, 12, 1, true));
        assert_eq!(cal_to_jdn(2026, 12, 25) - cal_to_jdn(2026, 12, 9), 16);

        // 4. StartMenuSlideOrigin::BottomStartButton left-aligned above bottom bar vs BottomDock centered
        let (bx, by) = compute_sm2_rect_for_origin(
            0, 0, 2560, 1440, 1374, 38, 12, 760, 528, StartMenuSlideOrigin::BottomStartButton,
        );
        let (dx, dy) = compute_sm2_rect_for_origin(
            0, 0, 2560, 1440, 1374, 38, 12, 760, 528, StartMenuSlideOrigin::BottomDock,
        );
        assert_eq!(bx, 12);
        assert!(dx > 800, "BottomDock should be horizontally centered");
        assert_eq!(by, dy);
    }

    #[test]
    fn dock_icon_snaps_to_monitor_pixels_only_when_settled() {
        for dpi in [96., 120., 144., 168., 192., 240.] {
            let (x, y, side) = dock_icon_rect(31.35, 8.75, 46.8, dpi, false);
            for v in [x, y, side] {
                let px = v * dpi / 96.;
                assert!((px - px.round()).abs() < 0.0001);
            }
            assert_eq!(dock_icon_rect(31.35, 8.75, 46.8, dpi, true), (31.35, 8.75, 46.8));
        }
    }

    #[test]
    fn r248_dock_icon_overflows_capsule_and_magnifies() {
        let presences = [1.0f32, 1.0, 1.0, 1.0, 1.0];
        let lifts = [0.22f32, 0.56, 1.0, 0.56, 0.22];
        let offsets = [0.0f32; 5];
        let w = compute_dock_width_dip_styled(5, 800.0, true);
        let slots = compute_dock_visual_slots_dip(
            &presences,
            &lifts,
            &offsets,
            w,
            w,
            COMPACT_DOCK_HEIGHT_DIP,
            true,
        );
        let rest_slots = compute_dock_visual_slots_dip(
            &presences,
            &[0.0; 5],
            &offsets,
            w,
            w,
            COMPACT_DOCK_HEIGHT_DIP,
            true,
        );
        let capsule_top = COMPACT_DOCK_HEIGHT_DIP - COMPACT_DOCK_CAPSULE_HEIGHT_DIP;
        assert_eq!(COMPACT_DOCK_CAPSULE_HEIGHT_DIP, 44.0);
        assert!(slots[2].icon_sz > rest_slots[2].icon_sz * 1.5, "hovered icon should magnify >50%");
        assert!(slots[2].icon_y < capsule_top, "hovered icon should pop above the Dock capsule");
        assert!(slots[2].icon_y >= 1.0, "hovered icon must not clip past window top");
        assert!(slots[1].icon_sz > rest_slots[1].icon_sz * 1.25, "immediate neighbor should magnify");
        assert!(slots[0].icon_sz > rest_slots[0].icon_sz * 1.08, "second neighbor should subtly magnify");
    }

    #[test]
    fn r178_dock_height_parity_overflow_and_corridor_budget() {
        // Bottom 3-Island mode forces 56.0 DIP height across all 3 Dock styles
        assert_eq!(dock_height_dip_for_mode(true, true), COMPACT_DOCK_HEIGHT_DIP);
        assert_eq!(dock_height_dip_for_mode(false, true), COMPACT_DOCK_HEIGHT_DIP);
        assert_eq!(dock_height_dip_for_mode(false, false), DOCK_HEIGHT_DIP);

        // Compact overflow capacity prevents crushing icons below 42 DIP
        assert_eq!(max_compact_items_for_width(300.0), 5);
        assert!(max_compact_items_for_width(120.0) >= 2);

        // Corridor budget prioritizes Primary Dock when Primary + Proxy Docks overflow
        let (pw, proxies) = allocate_bottom_corridor_widths(900, 10, 620, &[420]);
        assert_eq!(proxies.len(), 1);
        assert!(pw >= 540, "Primary Dock should keep >=60% corridor priority (pw={pw})");
        assert!(pw + proxies[0] + 10 <= 900, "Total width must stay within corridor");
    }

    #[test]
    fn cal_transition_alpha_smooth_bounds() {
        assert!((cal_transition_alpha(0.0, 1.0) - 1.0).abs() < 1e-5);
        let a_slide = cal_transition_alpha(30.0, 1.0);
        assert!(a_slide >= 0.30 && a_slide < 0.60, "slide alpha={a_slide}");
        let a_zoom = cal_transition_alpha(0.0, 0.86);
        assert!(a_zoom >= 0.30 && a_zoom < 0.60, "zoom alpha={a_zoom}");
    }

    #[test]
    fn settings_tab5_hit_test_toolbar_scope_and_exts() {
        let h0 = settings_tab_content_height_ex(5, 1, 0);
        let h5 = settings_tab_content_height_ex(5, 1, 5);
        assert!(h5 > h0 + 150.0);
        let w = SETTINGS_WIN_WIDTH_DIP;
        let h = SETTINGS_WIN_HEIGHT_DIP;
        let cx0 = SETTINGS_SIDEBAR_W_DIP + 16.0;
        let content_top = SETTINGS_HEADER_H_DIP + 46.0;
        // Toolbar sits at content_top + 74 + 6*48 + 4 = content_top + 366; scroll by 220 so it's in viewport
        let scroll = 220.0;
        let y_tools = content_top + 366.0 + 16.0 - scroll;
        assert_eq!(
            hit_test_settings_window_scrolled_ex(cx0 + 20.0, y_tools, w, h, 5, scroll, 3),
            SettingsWinAction::RescanCtxShellExts
        );
        // Scope filter bar at content_top + 366 + 42 = content_top + 408
        let y_scope = content_top + 408.0 + 18.0 - scroll;
        assert_eq!(
            hit_test_settings_window_scrolled_ex(cx0 + 20.0, y_scope, w, h, 5, scroll, 3),
            SettingsWinAction::SetCtxScopeFilter(0)
        );
        // First extension row at content_top + 408 + 68 = content_top + 476
        let scroll2 = 340.0;
        let y_ext0 = content_top + 476.0 + 18.0 - scroll2;
        assert_eq!(
            hit_test_settings_window_scrolled_ex(cx0 + 40.0, y_ext0, w, h, 5, scroll2, 3),
            SettingsWinAction::ToggleCtxShellExt(0)
        );
        assert_eq!(
            hit_test_settings_window_scrolled_ex(w - 22.0 - 80.0, y_ext0, w, h, 5, scroll2, 3),
            SettingsWinAction::DeleteCustomShellExt(0)
        );
    }

    #[test]
    fn start_pane_layout_matches_tabs_cards_and_gaps() {
        for (clips, top) in [(0, 66.), (1, 108.)] {
            let at = |x, y| hit_test_start_menu_v2_full(x, y, false, clips, false, 0.,
                &[], &[], 0., 0, 1, &[], 10, false, false);
            assert_eq!(at(378., top + 16.), StartMenu2Hit::RightTab(0));
            assert_eq!(at(490., top + 16.), StartMenu2Hit::RightTab(1));
            assert_eq!(at(430., top + 16.), StartMenu2Hit::None);
            assert_eq!(at(443., top + 66.), StartMenu2Hit::FileShortcut(0));
            assert_eq!(at(561., top + 66.), StartMenu2Hit::None);
            assert_eq!(at(678., top + 66.), StartMenu2Hit::FileShortcut(1));
            assert_eq!(at(26., 374.), StartMenu2Hit::RailAction(1));
            for hit in [StartMenu2Hit::RightTab(0), StartMenu2Hit::RightTab(1), StartMenu2Hit::FileShortcut(2)] {
                let (x, y, w, h, _) = sm2_hit_surface_dip(hit, &[], clips != 0, 0., &[], &[], false).unwrap();
                assert_eq!(at(x + w * 0.5, y + h * 0.5), hit);
            }
        }
    }

    #[test]
    fn r250_sm2_power_menu_respects_hibernate_capability() {
        let actions_no_hib = sm2_power_menu_actions(false);
        assert_eq!(actions_no_hib.len(), 6);
        assert!(!actions_no_hib.contains(&Sm2PowerAction::Hibernate));

        let actions_hib = sm2_power_menu_actions(true);
        assert_eq!(actions_hib.len(), 7);
        assert_eq!(actions_hib[0], Sm2PowerAction::Sleep);
        assert_eq!(actions_hib[1], Sm2PowerAction::Hibernate);

        let ((ml, mt, mr, mb), rows) = compute_sm2_power_menu_dip(true);
        assert_eq!(rows.len(), 7);
        assert!(mb - mt > 250.0 && mr > ml);
        let (rl, rt, rr, rb) = rows[1];
        let hit = hit_test_start_menu_v2_full(
            (rl + rr) * 0.5,
            (rt + rb) * 0.5,
            false,
            0,
            false,
            0.0,
            &[],
            &[],
            0.0,
            0,
            0,
            &[],
            0,
            true,
            true,
        );
        assert_eq!(hit, StartMenu2Hit::PowerAction(1));
    }

}

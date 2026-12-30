//! Platform OS adapter layer (`platform-win32`).

#[cfg(windows)]
mod associations;
#[cfg(windows)]
pub mod takeover;
#[cfg(windows)]
pub mod top_strip;
#[cfg(windows)]
pub mod terminal_takeover;
#[cfg(windows)]
pub mod task_takeover;
#[cfg(windows)]
pub mod open_with;
#[cfg(windows)]
pub use associations::{desktop_policy, restore_installation};
pub mod apps_index;
#[cfg(windows)]
pub mod shell_launcher;
pub mod clock;
pub mod desktop;
pub mod config;
pub mod icon_extract;
pub mod input_hooks;
pub mod input_log;
pub mod projects_index;
pub mod recovery;
pub mod registry;
pub mod quick_flyout;
pub mod telemetry;

pub mod audio;
#[cfg(windows)]
pub mod printers;
#[cfg(windows)]
pub mod hotspot;
#[cfg(windows)]
pub mod bluetooth;
pub use audio::{AppAudioSession, AudioOutputDevice};
#[cfg(windows)]
pub mod drag_overlay;
#[cfg(windows)]
pub mod shell_actions;
pub mod window_capture;
#[cfg(windows)]
pub mod win32_impl;

pub use apps_index::{scan_directory_for_apps, scan_start_menu_apps};
pub use clock::{build_calendar_month_grid, format_hhmm, ms_until_next_minute, CalendarMonthGrid};
pub use config::ConfigStore;
pub use icon_extract::{fnv1a_64, premultiply_bgra_in_place, ExtractedIcon};
pub use window_capture::{fit_capture_dimensions, luma_debug_enabled, normalize_captured_bgra_opaque, CapturedWindowTex};
pub use input_log::{input_log_path, is_input_log_enabled, log_input_event, set_input_log_enabled};
pub use input_hooks::{
    is_test_radial_enabled, SideButtonBinding, ALTTAB_EVENT_BACKTICK, ALTTAB_EVENT_CANCEL,
    ALTTAB_EVENT_CHAR, ALTTAB_EVENT_COMMIT, ALTTAB_EVENT_DELETE, ALTTAB_EVENT_TAB, GLOBAL_EVENT_LBUTTON_DOWN, GLOBAL_EVENT_LEFT_POINTER_DOWN, GLOBAL_EVENT_POINTER_DOWN, pointer_position, RADIAL_EVENT_ARM_HOLD, RADIAL_EVENT_CANCEL,
    RADIAL_EVENT_CANCEL_HOLD, RADIAL_EVENT_COMMIT, RADIAL_EVENT_STEP, RADIAL_EVENT_WHEEL,
};
pub use projects_index::{scan_default_projects, scan_directory_for_projects};
pub use recovery::{load_and_clear_layered_guard, load_and_clear_peek_recovery_guard, save_layered_guard, save_peek_recovery_guard, PeekRecoveryEntry, RecoveryStore};
pub use registry::{WindowIdRegistry, WindowIdentity};
pub use quick_flyout::{
    build_wlan_profile_xml, connect_wifi_ssid_async, connect_wifi_with_options_async, detect_active_media_label, disconnect_wifi_async, forget_wifi_profile_async, run_p1_wifi_probe_json, WifiConnectOptions, WifiConnectStatus, list_accessibility_entries,
    list_bluetooth_devices, list_bluetooth_devices_ex, list_ime_layouts, list_project_entries, list_ethernet_adapters, list_wifi_networks, probe_bluetooth_adapter_present, probe_network_adapters_summary, UpdateCheckResult, is_newer_semver, split_debugger_command_line, detect_registry_task_manager, detected_task_manager_display_name, launch_registered_task_manager_async, apply_default_file_manager_takeover, revert_default_file_manager_takeover, check_github_release_update, download_and_launch_update_async, eject_usb_drive_async, list_removable_usb_drives, toggle_show_desktop, list_wifi_adapters, list_wifi_networks_after_scan, list_wifi_networks_for_adapter, probe_ime_cn_mode, toggle_ime_cn_en_mode, list_windows_notifications,
    open_cast_flyout_async, probe_quick_settings_state, set_display_projection_async,
    active_ime_short_label, switch_ime_layout, switch_ime_layout_for_hwnd, toggle_airplane_mode_async, toggle_bluetooth_device_async, toggle_bluetooth_radio_async, toggle_dnd_async,
    toggle_color_filter_async, toggle_energy_saver_async,
    toggle_live_captions_async, toggle_magnifier_async, toggle_mono_audio_async,
    toggle_narrator_async, toggle_nearby_sharing_async, toggle_night_light_async,
    toggle_wifi_radio_async, QuickFlyoutEntry, QuickSettingsState, WindowsNotificationItem, BannerAction, NotifDedupTracker, RawWpnRow, build_notifications_from_rows,
};
pub use telemetry::{format_net_rate_compact, SystemTelemetrySampler, SystemTelemetrySnapshot};

#[cfg(windows)]
pub use apps_index::launch_app_path;
#[cfg(windows)]
pub use audio::{get_ddc_brightness, list_ddc_monitors, set_ddc_brightness, set_monitor_ddc_brightness, AudioVolumeMonitor, MonitorBrightnessInfo};
#[cfg(windows)]
pub use drag_overlay::{DropOutlineOverlay, LiveThumbSlot, ThumbnailDragOverlay, WindowFlyOverlay};
#[cfg(windows)]
pub use window_capture::{capture_monitor_backdrop_bgra, capture_window_bgra, is_system_light_theme, WindowCaptureWorker};
#[cfg(windows)]
pub use icon_extract::{extract_exe_icon_bgra, extract_hicon_bgra, extract_shell_file_icon_bgra, extract_window_icon_bgra, process_exe_name_for_pid, process_exe_path_for_pid, IconExtractorWorker, IconWorkOutcome, ReadyIconItem};
#[cfg(windows)]
pub use input_hooks::{cancel_radial_hook_state, is_any_modifier_or_extra_key_down, is_left_mouse_button_down, is_physical_lbutton_down, last_lbutton_down_ms, last_lbutton_up_ms, last_win_down_ms, last_win_up_ms, set_alttab_hook_active, trigger_win_hold_timeout, GlobalInputHooks};
#[cfg(windows)]
pub use shell_actions::{
    execute_power_action, is_hibernate_available, launch_app_as_admin, load_user_avatar_bgra, execute_system_action, open_project_code, open_project_folder, open_project_terminal,
    move_window_preserve_size, open_pen_workspace, open_privacy_settings, open_touch_keyboard, open_url_or_path, read_clipboard_text, toggle_ime_input_method, show_dock_context_menu,
    write_clipboard_text, write_clipboard_text_with_owner, DockContextMenuChoice,
};
#[cfg(windows)]
pub use win32_impl::*;

pub use desktop::{
    create_new_desktop_item, create_new_item_in_dir, execute_shell_menu_command, expand_shell_command, scan_desktop_files,
    scan_shell_context_menu_cache, set_native_desktop_hidden, user_desktop_dir,
    DesktopFileItem, ShellMenuCache, ShellMenuEntry,
};
#[cfg(windows)]
pub use desktop::open_native_explorer_context_menu;

/// Semantic UI Automation (UIA) role exposed via `WM_GETOBJECT` (`IRawElementProviderSimple`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiaWindowRole {
    TopBar,
    Dock,
    StartMenu,
    Desktop,
    ContextMenu,
    TrayOverflow,
    Files,
    Settings,
}

impl UiaWindowRole {
    /// Standard Win32 UIA ControlType ID (`UIA_*ControlTypeId`).
    pub const fn control_type_id(self) -> i32 {
        match self {
            Self::TopBar | Self::Dock => 50021,               // UIA_ToolBarControlTypeId
            Self::StartMenu | Self::Desktop | Self::TrayOverflow => 50033, // UIA_PaneControlTypeId
            Self::ContextMenu => 50009,                       // UIA_MenuControlTypeId
            Self::Files | Self::Settings => 50032,                          // UIA_WindowControlTypeId
        }
    }

    pub const fn default_name(self) -> &'static str {
        match self {
            Self::TopBar => "LumaShell TopBar",
            Self::Dock => "LumaShell Spatial Dock",
            Self::StartMenu => "LumaShell Start Menu",
            Self::Desktop => "LumaShell Desktop",
            Self::ContextMenu => "LumaShell Context Menu",
            Self::TrayOverflow => "LumaShell Tray Overflow",
            Self::Files => "Luma 文件管理器",
            Self::Settings => "LumaShell Settings",
        }
    }

    pub const fn automation_id(self) -> &'static str {
        match self {
            Self::TopBar => "LumaShell.TopBar",
            Self::Dock => "LumaShell.SpatialDock",
            Self::StartMenu => "LumaShell.StartMenu",
            Self::Desktop => "LumaShell.Desktop",
            Self::ContextMenu => "LumaShell.ContextMenu",
            Self::TrayOverflow => "LumaShell.TrayOverflow",
            Self::Files => "LumaShell.Files",
            Self::Settings => "LumaShell.Settings",
        }
    }

    pub const fn localized_control_type(self) -> &'static str {
        match self {
            Self::TopBar => "工具栏",
            Self::Dock => "程序坞",
            Self::StartMenu => "开始菜单",
            Self::Desktop => "桌面",
            Self::ContextMenu => "上下文菜单",
            Self::TrayOverflow => "系统托盘溢出",
            Self::Files => "文件管理器窗口",
            Self::Settings => "设置窗口",
        }
    }

    pub const fn is_keyboard_focusable(self) -> bool {
        matches!(
            self,
            Self::StartMenu | Self::Desktop | Self::ContextMenu | Self::TrayOverflow | Self::Files | Self::Settings
        )
    }
}

#[cfg(test)]
mod uia_role_tests {
    use super::UiaWindowRole;
    use std::collections::HashSet;

    #[test]
    fn uia_window_role_metadata_is_complete_and_unique() {
        let all = [
            UiaWindowRole::TopBar,
            UiaWindowRole::Dock,
            UiaWindowRole::StartMenu,
            UiaWindowRole::Desktop,
            UiaWindowRole::ContextMenu,
            UiaWindowRole::TrayOverflow,
            UiaWindowRole::Settings,
            UiaWindowRole::Files,
        ];
        let mut ids = HashSet::new();
        for role in all {
            assert!(!role.default_name().is_empty());
            assert!(!role.localized_control_type().is_empty());
            assert!(ids.insert(role.automation_id()), "duplicate automation_id for {role:?}");
            assert!((50000..=50041).contains(&role.control_type_id()));
        }
        assert!(UiaWindowRole::StartMenu.is_keyboard_focusable());
        assert!(UiaWindowRole::ContextMenu.is_keyboard_focusable());
        assert!(!UiaWindowRole::TopBar.is_keyboard_focusable());
    }
}


/// Pure cross-platform classifier for Windows native notification toast popup windows.
/// Matches ONLY `ShellExperienceHost.exe` `Windows.UI.Core.CoreWindow` toast popups while
/// excluding Action Center, Quick Settings, Start Menu, Emoji/Clipboard, and normal apps.
pub fn is_native_toast_window_match(
    class_name: &str,
    exe_name: &str,
    title: &str,
    is_topmost_noactivate: bool,
    width_dip: f32,
    height_dip: f32,
) -> bool {
    if class_name != "Windows.UI.Core.CoreWindow"
        || !exe_name.eq_ignore_ascii_case("shellexperiencehost.exe")
    {
        return false;
    }
    let t = title.trim().to_lowercase();
    if matches!(
        t.as_str(),
        "notification center"
            | "通知中心"
            | "quick settings"
            | "快速设置"
            | "action center"
            | "操作中心"
            | "calendar"
            | "日历"
    ) {
        return false;
    }
    if matches!(
        t.as_str(),
        "new notification"
            | "新通知"
            | "新的通知"
            | "新訊息通知"
            | "新しい通知"
            | "새 알림"
            | "neue benachrichtigung"
            | "nouvelle notification"
            | "nueva notificación"
            | "nuova notifica"
            | "новое уведомление"
            | "notification"
    ) {
        return true;
    }
    is_topmost_noactivate
        && width_dip > 0.0
        && width_dip <= 560.0
        && height_dip > 0.0
        && height_dip <= 480.0
}

#[cfg(test)]
mod native_toast_match_tests {
    use super::is_native_toast_window_match;

    #[test]
    fn matches_native_toast_and_excludes_action_center_and_other_hosts() {
        assert!(is_native_toast_window_match(
            "Windows.UI.Core.CoreWindow",
            "ShellExperienceHost.exe",
            "New notification",
            true,
            396.0,
            132.0
        ));
        assert!(is_native_toast_window_match(
            "Windows.UI.Core.CoreWindow",
            "shellexperiencehost.exe",
            "新通知",
            true,
            396.0,
            132.0
        ));
        assert!(is_native_toast_window_match(
            "Windows.UI.Core.CoreWindow",
            "ShellExperienceHost.exe",
            "新しい通知",
            false,
            396.0,
            132.0
        ));
        assert!(is_native_toast_window_match(
            "Windows.UI.Core.CoreWindow",
            "ShellExperienceHost.exe",
            "",
            true,
            380.0,
            160.0
        ));
        assert!(!is_native_toast_window_match(
            "Windows.UI.Core.CoreWindow",
            "ShellExperienceHost.exe",
            "通知中心",
            true,
            400.0,
            720.0
        ));
        assert!(!is_native_toast_window_match(
            "Windows.UI.Core.CoreWindow",
            "ShellExperienceHost.exe",
            "Quick settings",
            true,
            360.0,
            420.0
        ));
        assert!(!is_native_toast_window_match(
            "Windows.UI.Core.CoreWindow",
            "StartMenuExperienceHost.exe",
            "Start",
            true,
            640.0,
            720.0
        ));
        assert!(!is_native_toast_window_match(
            "Windows.UI.Core.CoreWindow",
            "TextInputHost.exe",
            "",
            true,
            340.0,
            400.0
        ));
    }
}

//! `luma-ui` — Shared motion-first native Windows UI component library for the LumaShell suite.
//!
//! Designed to unify `shell-host`, `luma-files`, `luma-settings`, `luma-taskmgr`, and `luma-ui-studio`
//! under one cohesive Apple HIG × Fluent Design visual language, physics engine,
//! parametric animated vector icons, adaptive Flyouts, unified Context Menus,
//! standard Tab Bars, schema-driven multi-column ListViews, Command Toolbars,
//! Drag-Reorder Tile Grids, Date/Clock widgets, TreeViews, SplitPanes,
//! Modal Dialogs, Tooltips, Toast Stacks, Unified TitleBars, and Real-Time Sparklines.

#[cfg(windows)]
pub mod edge_shelf;
pub mod menu_viewport;
pub mod alt_tab;
pub mod calendar_clock;
pub mod chart;
pub mod click_feedback;
pub mod control_center;
pub mod monitor;
pub mod media_transport;
#[cfg(windows)]
pub mod control_panel;
pub mod dialog;
pub mod dock_hover;
pub mod flat_app;
pub mod start_tiles;
pub mod flyout;
pub mod suggestion_flyout;
pub mod preference_group;
pub mod icons;
pub mod list_view;
pub mod menu;
pub mod menu_aim;
pub mod file_grid;
pub mod device_grid;
pub mod drag_capsule;
pub mod grid_resize;
pub mod open_with;
#[cfg(windows)]
mod type_layout;
pub mod column_chooser;
pub mod details_header;
pub mod file_menu;
pub mod file_tags;
pub mod motion;
pub mod nav_rail;
pub mod notification_center;
pub mod popover;
#[cfg(windows)]
pub mod region_select;
#[cfg(windows)]
pub mod snip_editor;
#[cfg(windows)]
pub mod snip_save;
pub mod scheme_picker;
pub mod scrollbar;
pub mod settings;
pub mod file_inspector;
pub mod side_nav;
pub mod split_pane;
pub mod tab_bar;
pub mod taskmgr_widgets;
pub mod terminal_blocks;
pub mod terminal_emblem;
#[cfg(windows)]
pub mod terminal_fonts;
pub mod text_input;
pub mod color_picker;
pub mod theme;
#[cfg(windows)]
pub mod setup;
#[cfg(windows)]
pub mod document;
#[cfg(windows)]
pub mod sheet_grid;
pub mod tile_grid;
pub mod title_bar;
pub mod toast;
pub mod toolbar;
pub mod tooltip;
#[cfg(windows)]
pub mod touch;
pub mod tray_drag;
pub mod tree_view;
pub mod widgets;
#[cfg(windows)]
mod window_icons;
#[cfg(windows)]
pub use window_icons::{APP_ICON_RESOURCE, application_icon, set_window_icons};

pub use calendar_clock::{
    CalendarHit, CalendarHitKind, LumaCalendar, LumaClockTime, days_in_month, is_leap_year,
    weekday_monday_zero,
};
pub use chart::{LumaMemoryCompositionBar, LumaMemorySegment, LumaPerfSidebarItem, LumaSparkline};
pub use click_feedback::spawn_click_halo;
pub use dialog::{DialogHit, DialogTone, LumaDialog};
pub use flyout::{FlyoutContainer, FlyoutDirection};
pub use list_view::{
    ListCellTone, ListRowIcon, ListSortKey, ListViewHit, ListViewHitKind, LumaListCell,
    LumaListColumn, LumaListRow, LumaListView, LumaListVisualTokens, compute_column_widths,
};
pub use menu::{LumaMenu, LumaMenuItem, LumaMenuVisualTokens, MenuClickResult, MenuItemKind};
pub use motion::{
    ClickEffectStyle, ClickRipple, FramePacer, HoverDeck, PageTransition, Particle, ParticleBurst, RippleLayer,
    RipplePool, SlideIndicator, SpringScroll, SpringValue, StaggerWave, ToggleSpring,
    current_motion_budget, effective_motion_level, global_motion_level, set_global_motion_level,
    set_os_reduce_motion,
};
pub use notification_center::{LumaNotificationCenter, NotifCardHit, NotifEvent, NotifItem, NotifTone};
pub use popover::{LumaPopover, PopoverAction, PopoverContent};
pub use nav_rail::{LumaNavRail, NavRailHit, NavRailItem};
pub use scrollbar::{LumaScrollBar, ScrollBar, ScrollMetrics, ScrollOrientation};
pub use side_nav::{
    SIDE_NAV_ROW_HEIGHT, SIDE_NAV_ROW_RADIUS, SIDE_NAV_ROW_STRIDE, SideNavRow, SideNavRowSpec,
};
pub use split_pane::{LumaSplitPane, SplitOrientation, SplitPaneLayout};
pub use tab_bar::{
    LumaTabBar, LumaTabItem, LumaTabVisualTokens, TabBarHit, TabBarHitKind, TabIconKind,
    TabStripLayout, compute_tab_strip_layout,
};
pub use taskmgr_widgets::{
    LumaCheckGrid, LumaKeyValueGrid, LumaKeyValueItem, LumaSettingHit, LumaSettingItem, LumaSettingKind,
    LumaSettingList,
};
pub use terminal_blocks::TerminalBlock;
pub use text_input::TextFieldState;
pub use theme::{LumaPalette, Rgba};
pub use tile_grid::{LumaReorderBoard, LumaTileItem, TileDragState};
pub use title_bar::{LumaTitleBar, TitleBarButton, TitleBarLayout};
pub use toast::{LumaToast, LumaToastStack, ToastHit, ToastHitKind, ToastTone};
pub use toolbar::{LumaToolbarItem, ToolbarHit, ToolbarIcon, layout_toolbar_items};
pub use tooltip::LumaTooltip;
pub use tree_view::{FlattenedTreeRow, LumaTreeNode, LumaTreeView, TreeHit, TreeHitKind, TreeNodeIcon};
pub use widgets::{
    BannerTone, ButtonTone, DEFAULT_REVEAL_INTENSITY, DEFAULT_REVEAL_RADIUS, REVEAL_INTENSITY_MAX,
    REVEAL_RADIUS_MAX, REVEAL_RADIUS_MIN, RectF, TextStyle,
};

#[cfg(windows)]
pub use click_feedback::draw_click_halos;
#[cfg(windows)]
pub use widgets::d2d::LumaCanvas;

pub use icons::LumaIcon;

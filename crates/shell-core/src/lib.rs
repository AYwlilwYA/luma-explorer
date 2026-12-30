//! Platform-independent shell core state machine (`shell-core`).
//! Zero `windows` crate dependencies; verified with unit tests and `loom`.

pub mod alt_tab;
pub mod anim;
pub mod desktop_grid;
pub mod fullscreen;
pub mod inbox;
pub mod launcher;
pub mod start_menu;
pub mod suite_apps;
pub mod state;
pub mod waker;
pub mod win_key;

pub use alt_tab::{AltTabState, AltTabViewMode, AppGroupBucket, SwitcherWindowItem, ALIAS_PRESETS};
pub use anim::SpringValue;
pub use desktop_grid::{DesktopDragSession, DesktopFolderInput, DesktopGridMetrics, DesktopGridState, DesktopHit, DesktopItemInput, DesktopNode, FolderResizeDrag};
pub use fullscreen::FullscreenDetector;
pub use inbox::EventInbox;
pub use launcher::{AppEntry, LauncherState};
pub use start_menu::{
    app_alpha_bucket, AlphaListRow, ALPHA_JUMP_SLOTS,
    eval_simple_math, ClipboardIntent, MenuTab, ProjectEntry, StartMenuAction, StartMenuRow,
    StartMenuState, SystemActionKind, SYSTEM_ACTIONS,
};
pub use state::ShellState;
pub use waker::{UiWaker, WakeChannel, WakerBackend};
pub use win_key::{WinKeyDecision, WinKeyStateMachine, VK_LWIN, VK_RWIN};

/// 由控件目录决定快捷磁贴数量。
pub const CC_TILE_COUNT: usize = shell_protocol::CC_CATALOG.len();

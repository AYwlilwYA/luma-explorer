//! 统一设置命令行与窗口切页消息使用的页面编号。

pub const SYSTEM: usize = 1;
pub const APPLICATIONS: usize = 2;
pub const PERSONALIZATION: usize = 3;
pub const DEVICES: usize = 6;
pub const NETWORK: usize = 7;

pub const HOME: usize = 8;
pub const SOUND: usize = 9;
pub const DISPLAY: usize = 10;
pub const STARTUP: usize = 11;
pub const APPS: usize = 12;
pub const OUTPUT: usize = 13;
pub const MIC: usize = 14;
pub const MIXER: usize = 15;
pub const PROXY: usize = 16;
pub const BLUETOOTH: usize = 17;
pub const WIFI: usize = 18;
pub const MOUSE: usize = 19;
pub const KEYBOARD: usize = 20;
pub const DOCK: usize = 21;
pub const PLAN: usize = 22;
pub const SLEEP: usize = 23;
pub const FILES: usize = 24;
pub const THEME: usize = 25;
pub const MENU: usize = 26;
pub const TAKEOVER: usize = 27;
pub const LAST: usize = TAKEOVER;

// 追加类别编号，保留原有子页范围。
pub const ACCOUNT: usize = LAST + 1;
pub const TIME: usize = ACCOUNT + 1;
pub const GAMING: usize = TIME + 1;
pub const ACCESS: usize = GAMING + 1;
pub const PRIVACY: usize = ACCESS + 1;
pub const UPDATE: usize = PRIVACY + 1;
pub const SAVED_WIFI: usize = UPDATE + 1;

pub const PRINTERS: usize = SAVED_WIFI + 1;
pub const ABOUT: usize = PRINTERS + 1;
pub const STATS: usize = ABOUT + 1;
pub const DESKTOP_MODE: usize = STATS + 1;
pub const UPDATE_STATUS: usize = DESKTOP_MODE + 1;
pub const UPDATE_HISTORY: usize = UPDATE_STATUS + 1;
pub const LAST_ROUTE: usize = UPDATE_HISTORY;
pub const PAGE_QUERY: &str = "LumaShell.SettingsPageVisible.v1";

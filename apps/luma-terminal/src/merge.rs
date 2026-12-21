use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Distinct `WM_COPYDATA` `dwData` magic tag for cross-window tab merge.
pub const MERGE_TAB_MAGIC: usize = 0x4C54_4D35;
pub const MERGE_PAYLOAD_LIMIT: usize = 16384;

pub const MERGE_RESULT_FAILED: isize = 0;
pub const MERGE_RESULT_FALLBACK: isize = 1;
pub const MERGE_RESULT_CLAIMED: isize = 2;

/// Height (in DIP) of the top tab bar hit band on a target `luma-terminal` window.
pub const TAB_BAR_BAND_DIP: f32 = 56.0;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MergePaneInfo {
    pub bridge_id: Option<u64>,
    pub cmd: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MergeSplitInfo {
    pub other: MergePaneInfo,
    pub rows: bool,
    pub ratio: f32,
    pub second: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MergeTabPayload {
    pub host_id: u32,
    pub primary: MergePaneInfo,
    pub split: Option<MergeSplitInfo>,
    pub cwd: PathBuf,
    pub title: Option<String>,
    pub color: Option<usize>,
}

impl MergeTabPayload {
    pub fn to_bytes(&self) -> Option<Vec<u8>> {
        let bytes = serde_json::to_vec(self).ok()?;
        (bytes.len() <= MERGE_PAYLOAD_LIMIT).then_some(bytes)
    }

    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        if bytes.len() > MERGE_PAYLOAD_LIMIT {
            return None;
        }
        serde_json::from_slice(bytes).ok()
    }
}

/// Checks whether screen point `(sx, sy)` falls inside the top tab bar band of a window
/// whose screen rectangle is `[left, top, right, bottom)` at the given `dpi`.
pub fn point_in_tab_bar_band(
    sx: i32,
    sy: i32,
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    dpi: u32,
) -> bool {
    if right <= left || bottom <= top {
        return false;
    }
    let scale = dpi.max(96) as f32 / 96.0;
    let band_h = ((TAB_BAR_BAND_DIP * scale).round() as i32)
        .min(bottom - top)
        .max(1);
    sx >= left && sx < right && sy >= top && sy < top + band_h
}

#[cfg(windows)]
mod win {
    use super::*;
    use windows::{
        Win32::{
            Foundation::*,
            System::DataExchange::COPYDATASTRUCT,
            UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
        },
        core::BOOL,
    };

    pub fn current_host_id() -> u32 {
        std::env::var("LUMA_WINDOW_ID")
            .ok()
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(0)
    }

    struct MergeTargetQuery {
        self_hwnd: HWND,
        sx: i32,
        sy: i32,
        found: Option<HWND>,
    }

    unsafe extern "system" fn find_merge_target_cb(hwnd: HWND, data: LPARAM) -> BOOL {
        unsafe {
            let query = &mut *(data.0 as *mut MergeTargetQuery);
            if hwnd == query.self_hwnd
                || !IsWindowVisible(hwnd).as_bool()
                || IsIconic(hwnd).as_bool()
            {
                return BOOL(1);
            }
            let mut buf = [0u16; 64];
            let n = GetClassNameW(hwnd, &mut buf) as usize;
            if !buf[..n]
                .iter()
                .copied()
                .eq("LumaTerminalWindow".encode_utf16())
            {
                return BOOL(1);
            }
            let mut rect = RECT::default();
            if GetWindowRect(hwnd, &mut rect).is_err() {
                return BOOL(1);
            }
            let dpi = GetDpiForWindow(hwnd).max(96);
            if point_in_tab_bar_band(
                query.sx,
                query.sy,
                rect.left,
                rect.top,
                rect.right,
                rect.bottom,
                dpi,
            ) {
                query.found = Some(hwnd);
                return BOOL(0);
            }
        }
        BOOL(1)
    }

    /// Finds the topmost visible, non-minimized `luma-terminal` window (excluding `self_hwnd`)
    /// whose top tab bar band contains screen point `(sx, sy)`.
    pub fn find_merge_target_window(self_hwnd: HWND, sx: i32, sy: i32) -> Option<HWND> {
        let mut query = MergeTargetQuery {
            self_hwnd,
            sx,
            sy,
            found: None,
        };
        unsafe {
            let _ = EnumWindows(
                Some(find_merge_target_cb),
                LPARAM(std::ptr::from_mut(&mut query) as isize),
            );
        }
        query.found
    }

    /// Sends a cross-window tab merge payload to `target_hwnd` via `WM_COPYDATA`.
    pub fn send_merge_tab(target_hwnd: HWND, payload: &MergeTabPayload) -> isize {
        let Some(mut bytes) = payload.to_bytes() else {
            return MERGE_RESULT_FAILED;
        };
        let data = COPYDATASTRUCT {
            dwData: MERGE_TAB_MAGIC,
            cbData: bytes.len() as u32,
            lpData: bytes.as_mut_ptr().cast(),
        };
        let mut answer = 0usize;
        let ok = unsafe {
            SendMessageTimeoutW(
                target_hwnd,
                WM_COPYDATA,
                WPARAM(0),
                LPARAM(std::ptr::from_ref(&data) as isize),
                SMTO_ABORTIFHUNG | SMTO_BLOCK | SMTO_ERRORONEXIT,
                2500,
                Some(&mut answer),
            )
            .0 != 0
        };
        if ok {
            answer as isize
        } else {
            MERGE_RESULT_FAILED
        }
    }
}

#[cfg(windows)]
pub use win::{current_host_id, find_merge_target_window, send_merge_tab};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_payload_roundtrip_single_and_split() {
        let single = MergeTabPayload {
            host_id: 4242,
            primary: MergePaneInfo {
                bridge_id: Some(7),
                cmd: false,
            },
            split: None,
            cwd: PathBuf::from(r"C:\Users\dev\project"),
            title: Some("构建任务".into()),
            color: Some(3),
        };
        let bytes = single.to_bytes().expect("single payload serializes");
        assert_eq!(MergeTabPayload::from_bytes(&bytes), Some(single));

        let split = MergeTabPayload {
            host_id: 9001,
            primary: MergePaneInfo {
                bridge_id: Some(100_001),
                cmd: true,
            },
            split: Some(MergeSplitInfo {
                other: MergePaneInfo {
                    bridge_id: Some(100_002),
                    cmd: false,
                },
                rows: true,
                ratio: 0.45,
                second: true,
            }),
            cwd: PathBuf::from(r"D:\work"),
            title: None,
            color: None,
        };
        let bytes = split.to_bytes().expect("split payload serializes");
        assert_eq!(MergeTabPayload::from_bytes(&bytes), Some(split));

        let fallback = MergeTabPayload {
            host_id: 0,
            primary: MergePaneInfo {
                bridge_id: None,
                cmd: true,
            },
            split: None,
            cwd: PathBuf::from(r"C:\"),
            title: Some("命令提示符".into()),
            color: None,
        };
        let bytes = fallback.to_bytes().expect("fallback payload serializes");
        assert_eq!(MergeTabPayload::from_bytes(&bytes), Some(fallback));
    }

    #[test]
    fn merge_payload_rejects_invalid_and_oversized() {
        assert_eq!(MergeTabPayload::from_bytes(b"not-json"), None);
        let huge = MergeTabPayload {
            host_id: 1,
            primary: MergePaneInfo {
                bridge_id: Some(1),
                cmd: false,
            },
            split: None,
            cwd: PathBuf::from("a".repeat(MERGE_PAYLOAD_LIMIT + 32)),
            title: None,
            color: None,
        };
        assert!(huge.to_bytes().is_none());
        let oversized = vec![b' '; MERGE_PAYLOAD_LIMIT + 1];
        assert_eq!(MergeTabPayload::from_bytes(&oversized), None);
    }

    #[test]
    fn tab_bar_band_hit_test_scales_with_dpi() {
        // 96 DPI -> 56px band: [100, 200) x [50, 106)
        assert!(point_in_tab_bar_band(100, 50, 100, 50, 900, 600, 96));
        assert!(point_in_tab_bar_band(500, 105, 100, 50, 900, 600, 96));
        assert!(!point_in_tab_bar_band(500, 106, 100, 50, 900, 600, 96));
        assert!(!point_in_tab_bar_band(99, 70, 100, 50, 900, 600, 96));
        assert!(!point_in_tab_bar_band(900, 70, 100, 50, 900, 600, 96));

        // 144 DPI (150%) -> 84px band: [100, 900) x [50, 134)
        assert!(point_in_tab_bar_band(500, 133, 100, 50, 900, 600, 144));
        assert!(!point_in_tab_bar_band(500, 134, 100, 50, 900, 600, 144));

        // 192 DPI (200%) -> 112px band
        assert!(point_in_tab_bar_band(500, 161, 100, 50, 900, 600, 192));
        assert!(!point_in_tab_bar_band(500, 162, 100, 50, 900, 600, 192));

        // Degenerate / tiny window rects
        assert!(!point_in_tab_bar_band(100, 50, 100, 50, 100, 600, 96));
        assert!(point_in_tab_bar_band(150, 70, 100, 50, 900, 80, 144));
        assert!(!point_in_tab_bar_band(150, 80, 100, 50, 900, 80, 144));
    }
}

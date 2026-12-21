//! Lossless `OriginalShellState` persistence for idempotent desktop recovery.
//! Cross-platform file logic so it is unit-tested on both Linux and Windows.

use shell_protocol::OriginalShellState;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct RecoverySnapshot {
    #[serde(flatten)]
    pub original: OriginalShellState,
    #[serde(default = "legacy_enabled")]
    pub taskbar: bool,
    #[serde(default = "legacy_enabled")]
    pub desktop: bool,
}

fn legacy_enabled() -> bool { true }

#[derive(Debug, Clone)]
pub struct RecoveryStore {
    path: PathBuf,
}

impl RecoveryStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn default_path() -> PathBuf {
        let base = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        base.join("my-shell").join("recovery_state.json")
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Atomically persists the snapshot via temp-file + rename so a sudden crash
    /// never leaves a half-written JSON file.
    pub fn save(&self, state: &OriginalShellState) -> io::Result<()> {
        self.save_scoped(&RecoverySnapshot { original: state.clone(), taskbar: true, desktop: true })
    }

    pub fn save_scoped(&self, state: &RecoverySnapshot) -> io::Result<()> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let tmp_path = self.path.with_extension("json.tmp");
        let mut document = serde_json::to_value(state).map_err(io::Error::other)?;
        if let Ok(exe) = std::env::current_exe() {
            document["luma_recovery_owner"] = serde_json::json!(exe);
        }
        let payload = serde_json::to_vec_pretty(&document)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        fs::write(&tmp_path, payload)?;
        fs::rename(&tmp_path, &self.path)?;
        Ok(())
    }

    pub fn owned_by(&self, host: &Path) -> io::Result<bool> {
        let bytes = match fs::read(&self.path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
            other => other?,
        };
        let value: serde_json::Value = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
        Ok(value["luma_recovery_owner"].as_str().map(Path::new) == Some(host))
    }

    pub fn load(&self) -> io::Result<Option<OriginalShellState>> {
        Ok(self.load_scoped()?.map(|s| s.original))
    }

    pub fn recover_before_start(&self, restore: impl FnOnce(&RecoverySnapshot) -> bool) -> io::Result<()> {
        if let Some(state) = self.load_scoped()? {
            if !restore(&state) {
                return Err(io::Error::other("旧桌面状态未完全恢复"));
            }
            self.clear()?;
        }
        Ok(())
    }

    pub fn load_scoped(&self) -> io::Result<Option<RecoverySnapshot>> {
        match fs::read(&self.path) {
            Ok(bytes) => {
                let state = serde_json::from_slice(&bytes)
                    .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
                Ok(Some(state))
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Idempotently removes the recovery marker after a clean shutdown.
    pub fn clear(&self) -> io::Result<()> {
        match fs::remove_file(&self.path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        }
    }
}

/// Crash-recovery record for any window temporarily hidden or dimmed during Aero Peek / transitions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PeekRecoveryEntry {
    pub hwnd: isize,
    #[serde(default)]
    pub pid: u32,
    #[serde(default)]
    pub orig_ex: isize,
    #[serde(default)]
    pub orig_alpha: Option<u8>,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub z_prev_hwnd: isize,
}

/// Sidecar path storing any windows currently hidden or holding temporary `WS_EX_LAYERED` alpha
/// so `shell-watchdog` restores them losslessly even on `Ctrl+Alt+Q` or hard crash (P1 ① / r246).
pub fn layered_guard_path() -> PathBuf {
    RecoveryStore::default_path()
        .parent()
        .map(|p| p.join("layered_recovery.json"))
        .unwrap_or_else(|| PathBuf::from("layered_recovery.json"))
}

pub fn save_peek_recovery_guard_at(path: &Path, entries: &[PeekRecoveryEntry]) {
    if entries.is_empty() {
        let _ = fs::remove_file(path);
        return;
    }
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let tmp = path.with_extension("json.tmp");
    if let Ok(payload) = serde_json::to_vec(entries)
        && fs::write(&tmp, payload).is_ok()
    {
        let _ = fs::rename(&tmp, path);
    }
}

pub fn load_and_clear_peek_recovery_guard_at(path: &Path) -> Vec<PeekRecoveryEntry> {
    let res = fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .and_then(|val| {
            let arr = val.as_array()?;
            if arr.first().is_some_and(|v| v.is_array()) {
                serde_json::from_value::<Vec<(isize, isize)>>(val).ok().map(|legacy| {
                    legacy
                        .into_iter()
                        .map(|(hwnd, orig_ex)| PeekRecoveryEntry {
                            hwnd,
                            pid: 0,
                            orig_ex,
                            orig_alpha: None,
                            hidden: false,
                            z_prev_hwnd: 0,
                        })
                        .collect()
                })
            } else {
                serde_json::from_value::<Vec<PeekRecoveryEntry>>(val).ok()
            }
        })
        .unwrap_or_default();
    let _ = fs::remove_file(path);
    res
}

pub fn save_peek_recovery_guard(entries: &[PeekRecoveryEntry]) {
    let path = layered_guard_path();
    save_peek_recovery_guard_at(&path, entries);
}

pub fn load_and_clear_peek_recovery_guard() -> Vec<PeekRecoveryEntry> {
    let path = layered_guard_path();
    load_and_clear_peek_recovery_guard_at(&path)
}

pub fn save_layered_guard(entries: &[(isize, isize)]) {
    let converted: Vec<PeekRecoveryEntry> = entries
        .iter()
        .map(|&(hwnd, orig_ex)| PeekRecoveryEntry {
            hwnd,
            pid: 0,
            orig_ex,
            orig_alpha: None,
            hidden: false,
            z_prev_hwnd: 0,
        })
        .collect();
    save_peek_recovery_guard(&converted);
}

pub fn load_and_clear_layered_guard() -> Vec<(isize, isize)> {
    load_and_clear_peek_recovery_guard()
        .into_iter()
        .map(|e| (e.hwnd, e.orig_ex))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use shell_protocol::{MonitorWorkAreaSnapshot, Rect, ShellHostMode};

    #[test]
    fn recovery_store_atomic_save_load_clear() {
        let dir = std::env::temp_dir().join(format!(
            "my_shell_recovery_test_{}",
            std::process::id()
        ));
        let store = RecoveryStore::new(dir.join("recovery_state.json"));
        assert_eq!(store.load().unwrap(), None);

        let snap = OriginalShellState {
            schema_version: 1,
            mode: ShellHostMode::Hybrid,
            explorer_was_running: true,
            primary_taskbar_visible: true,
            secondary_taskbars_visible: vec![true],
            secondary_taskbars_by_device: vec![],
            native_desktop_was_visible: true,
            taskbar_auto_hide: false,
            monitor_work_areas: vec![MonitorWorkAreaSnapshot {
                device_name: r"\\.\DISPLAY1".to_string(),
                original_work_area: Rect {
                    left: 0,
                    top: 0,
                    right: 1920,
                    bottom: 1040,
                },
            }],
            consecutive_pure_boot_failures: 0,
            original_taskman_hwnd: 0,
        };

        store.save(&snap).unwrap();
        assert_eq!(store.load().unwrap(), Some(snap));
        store.clear().unwrap();
        // Second clear must be idempotent.
        store.clear().unwrap();
        assert_eq!(store.load().unwrap(), None);
        let _ = fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
#[test]
fn recovery_failure_preserves_original_bytes_and_scope() {
    let store = RecoveryStore::new(std::env::temp_dir().join(format!("scope-{}.json", std::process::id())));
    let original = OriginalShellState::default();
    let legacy = serde_json::to_vec(&original).unwrap();
    let old: RecoverySnapshot = serde_json::from_slice(&legacy).unwrap();
    assert!(old.desktop && old.taskbar);
    store.save_scoped(&RecoverySnapshot { original, desktop: false, taskbar: true }).unwrap();
    let bytes = fs::read(store.path()).unwrap();
    assert!(store.recover_before_start(|s| { assert!(!s.desktop && s.taskbar); false }).is_err());
    assert_eq!(bytes, fs::read(store.path()).unwrap());
    store.recover_before_start(|_| true).unwrap();
    assert!(store.load().unwrap().is_none());
}

#[cfg(test)]
#[test]
fn peek_recovery_guard_roundtrip_and_legacy_fallback() {
    let path = std::env::temp_dir().join(format!("peek-guard-test-{}.json", std::process::id()));
    let entries = vec![
        PeekRecoveryEntry {
            hwnd: 0x1234,
            pid: 4242,
            orig_ex: 0x100,
            orig_alpha: None,
            hidden: true,
            z_prev_hwnd: 0x5678,
        },
        PeekRecoveryEntry {
            hwnd: 0x9999,
            pid: 7777,
            orig_ex: 0x0008_0000,
            orig_alpha: Some(210),
            hidden: false,
            z_prev_hwnd: 0,
        },
    ];
    save_peek_recovery_guard_at(&path, &entries);
    assert_eq!(load_and_clear_peek_recovery_guard_at(&path), entries);
    assert!(load_and_clear_peek_recovery_guard_at(&path).is_empty());

    // Legacy Vec<(isize, isize)> format must still load cleanly.
    let legacy = serde_json::to_vec(&vec![(0x1111isize, 0x2222isize)]).unwrap();
    fs::write(&path, legacy).unwrap();
    let loaded = load_and_clear_peek_recovery_guard_at(&path);
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].hwnd, 0x1111);
    assert_eq!(loaded[0].orig_ex, 0x2222);
    assert!(!loaded[0].hidden);
    assert_eq!(loaded[0].pid, 0);
}

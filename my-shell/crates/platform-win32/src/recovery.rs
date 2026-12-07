//! Lossless `OriginalShellState` persistence for idempotent desktop recovery.
//! Cross-platform file logic so it is unit-tested on both Linux and Windows.

use shell_protocol::OriginalShellState;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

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
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let tmp_path = self.path.with_extension("json.tmp");
        let payload = serde_json::to_vec_pretty(state)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        fs::write(&tmp_path, payload)?;
        fs::rename(&tmp_path, &self.path)?;
        Ok(())
    }

    pub fn load(&self) -> io::Result<Option<OriginalShellState>> {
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

/// Sidecar path storing any windows currently holding temporary `WS_EX_LAYERED` alpha
/// so `shell-watchdog` restores them losslessly even on `Ctrl+Alt+Q` or hard crash (P1 ①).
pub fn layered_guard_path() -> PathBuf {
    RecoveryStore::default_path()
        .parent()
        .map(|p| p.join("layered_recovery.json"))
        .unwrap_or_else(|| PathBuf::from("layered_recovery.json"))
}

pub fn save_layered_guard(entries: &[(isize, isize)]) {
    let path = layered_guard_path();
    if entries.is_empty() {
        let _ = fs::remove_file(&path);
        return;
    }
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let tmp = path.with_extension("json.tmp");
    if let Ok(payload) = serde_json::to_vec(entries)
        && fs::write(&tmp, payload).is_ok()
    {
        let _ = fs::rename(&tmp, &path);
    }
}

pub fn load_and_clear_layered_guard() -> Vec<(isize, isize)> {
    let path = layered_guard_path();
    let res = fs::read(&path)
        .ok()
        .and_then(|b| serde_json::from_slice::<Vec<(isize, isize)>>(&b).ok())
        .unwrap_or_default();
    let _ = fs::remove_file(&path);
    res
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

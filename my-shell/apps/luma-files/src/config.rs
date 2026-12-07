#![allow(dead_code)]
//! Persistent user preferences for Luma Files stored in `%LOCALAPPDATA%\LumaShell\luma-files-config.json`.

use crate::state::{DetailsColumnWidths, GroupByField, MotionLevel, ViewStyle, VisibleColumns};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;


#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ContextMenuConfig {
    pub load_shell_extensions: bool,
    pub show_open_with: bool,
    pub show_copy_path: bool,
    pub show_zip: bool,
    pub show_new_tab: bool,
    pub show_sendto: bool,
    pub show_tags_row: bool,
    pub item_order: Vec<String>,
    pub disabled_shell_ext_ids: Vec<String>,
}

impl Default for ContextMenuConfig {
    fn default() -> Self {
        Self {
            load_shell_extensions: true,
            show_open_with: true,
            show_copy_path: true,
            show_zip: true,
            show_new_tab: true,
            show_sendto: true,
            show_tags_row: true,
            item_order: vec![
                "open".into(),
                "open_with".into(),
                "open_new_tab".into(),
                "cut".into(),
                "copy".into(),
                "copy_path".into(),
                "rename".into(),
                "zip".into(),
                "sendto".into(),
                "delete".into(),
                "properties".into(),
            ],
            disabled_shell_ext_ids: Vec::new(),
        }
    }
}

impl ContextMenuConfig {
    pub fn is_ext_enabled(&self, id: &str) -> bool {
        self.load_shell_extensions && !self.disabled_shell_ext_ids.iter().any(|x| x == id)
    }

    pub fn toggle_ext(&mut self, id: &str) {
        if let Some(pos) = self.disabled_shell_ext_ids.iter().position(|x| x == id) {
            self.disabled_shell_ext_ids.remove(pos);
        } else {
            self.disabled_shell_ext_ids.push(id.to_string());
        }
    }

    pub fn move_item(&mut self, key: &str, delta: isize) {
        if let Some(pos) = self.item_order.iter().position(|x| x == key) {
            let next = (pos as isize + delta).clamp(0, (self.item_order.len().saturating_sub(1)) as isize) as usize;
            if next != pos {
                let item = self.item_order.remove(pos);
                self.item_order.insert(next, item);
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedTabSession {
    pub left_path: String,
    pub right_path: String,
    pub dual_pane: bool,
}

impl Default for SavedTabSession {
    fn default() -> Self {
        Self {
            left_path: "shell:ThisPc".to_string(),
            right_path: "shell:ThisPc".to_string(),
            dual_pane: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct LumaFilesConfig {
    pub show_nav_pane: bool,
    pub compact_rows: bool,
    pub show_checkboxes: bool,
    pub show_extensions: bool,
    pub show_hidden: bool,
    pub show_system: bool,
    pub preview_open: bool,
    pub default_view: ViewStyle,
    pub visible_cols: VisibleColumns,
    pub col_widths: DetailsColumnWidths,
    pub group_by: GroupByField,
    pub motion_level: MotionLevel,
    pub context_menu: ContextMenuConfig,
    pub restore_tabs_on_startup: bool,
    pub saved_tabs: Vec<SavedTabSession>,
    pub saved_active_tab: usize,
}

impl Default for LumaFilesConfig {
    fn default() -> Self {
        Self {
            show_nav_pane: true,
            compact_rows: true,
            show_checkboxes: false,
            show_extensions: true,
            show_hidden: false,
            show_system: false,
            preview_open: true,
            default_view: ViewStyle::Details,
            visible_cols: VisibleColumns::default(),
            col_widths: DetailsColumnWidths::default(),
            group_by: GroupByField::None,
            motion_level: MotionLevel::Full,
            context_menu: ContextMenuConfig::default(),
            restore_tabs_on_startup: true,
            saved_tabs: Vec::new(),
            saved_active_tab: 0,
        }
    }
}

pub fn config_path() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let dir = base.join("LumaShell");
    let _ = std::fs::create_dir_all(&dir);
    dir.join("luma-files-config.json")
}

pub fn load_config() -> LumaFilesConfig {
    let path = config_path();
    std::fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

pub fn shared_context_menu_config_path() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let dir = base.join("LumaShell");
    let _ = std::fs::create_dir_all(&dir);
    dir.join("context-menu-config.json")
}

pub fn save_config(cfg: &LumaFilesConfig) {
    let path = config_path();
    let _ = with_file_lock(&path, || {
        if let Ok(json) = serde_json::to_string_pretty(cfg) {
            let _ = write_json_atomic(&path, &json);
        }
    });
    let cm_path = shared_context_menu_config_path();
    let _ = with_file_lock(&cm_path, || {
        if let Ok(cm_json) = serde_json::to_string_pretty(&cfg.context_menu) {
            let _ = write_json_atomic(&cm_path, &cm_json);
        }
    });
}

/// Atomically updates ONLY the mutated preference field(s) on the latest on-disk
/// `luma-files-config.json` under a cross-process lock, returning `false` if the lock
/// cannot be acquired (never writing through a held lock or overwriting sibling preferences).
pub fn update_config_field_atomic(mutate: impl FnOnce(&mut LumaFilesConfig)) -> bool {
    let path = config_path();
    with_file_lock(&path, || {
        let mut disk = load_config();
        mutate(&mut disk);
        if let Ok(json) = serde_json::to_string_pretty(&disk) {
            let _ = write_json_atomic(&path, &json);
        }
        true
    })
    .unwrap_or(false)
}


/// Centralized per-folder view memory (Shell Bags style) + custom file/folder aliases (注释/别名),
/// persisted to `%LOCALAPPDATA%\LumaShell\folder-views.json` without polluting target directories.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FolderViewsStore {
    #[serde(default)]
    pub views: std::collections::HashMap<String, ViewStyle>,
    #[serde(default)]
    pub aliases: std::collections::HashMap<String, String>,
}

pub fn folder_views_path() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let dir = base.join("LumaShell");
    let _ = std::fs::create_dir_all(&dir);
    dir.join("folder-views.json")
}

pub fn load_folder_views() -> FolderViewsStore {
    let path = folder_views_path();
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<FolderViewsStore>(&s).ok())
        .unwrap_or_default()
}

static WRITE_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn with_file_lock<T>(target: &std::path::Path, f: impl FnOnce() -> T) -> Option<T> {
    let lock_path = target.with_extension("lock");
    let mut acquired = false;
    for attempt in 0..40u32 {
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&lock_path)
        {
            Ok(_) => {
                acquired = true;
                break;
            }
            Err(_) => {
                // Recover stale lock older than 15 seconds from a crashed process
                if let Ok(meta) = std::fs::metadata(&lock_path)
                    && let Ok(modified) = meta.modified()
                    && modified.elapsed().is_ok_and(|d| d.as_secs() >= 15)
                {
                    let _ = std::fs::remove_file(&lock_path);
                    continue;
                }
                std::thread::sleep(std::time::Duration::from_millis(5 + (attempt as u64).min(20)));
            }
        }
    }
    if !acquired {
        return None;
    }
    let out = f();
    let _ = std::fs::remove_file(&lock_path);
    Some(out)
}

fn write_json_atomic(path: &std::path::Path, json: &str) -> bool {
    let seq = WRITE_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let pid = std::process::id();
    let file_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("store.json");
    let tmp = path.with_file_name(format!("{file_name}.{pid}.{seq}.tmp"));
    if std::fs::write(&tmp, json).is_err() {
        return false;
    }
    #[cfg(windows)]
    {
        use windows::core::HSTRING;
        use windows::Win32::Storage::FileSystem::{
            MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
        };
        let src_w = HSTRING::from(tmp.to_string_lossy().as_ref());
        let dst_w = HSTRING::from(path.to_string_lossy().as_ref());
        let ok = unsafe {
            MoveFileExW(&src_w, &dst_w, MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH).is_ok()
        };
        if !ok {
            let _ = std::fs::remove_file(&tmp);
        }
        return ok;
    }
    #[cfg(not(windows))]
    {
        let ok = std::fs::rename(&tmp, path).is_ok();
        if !ok {
            let _ = std::fs::remove_file(&tmp);
        }
        ok
    }
}

pub fn save_folder_views(store: &FolderViewsStore) {
    let path = folder_views_path();
    let _ = with_file_lock(&path, || {
        let mut merged = load_folder_views();
        for (k, v) in &store.views {
            merged.views.insert(k.clone(), *v);
        }
        for (k, v) in &store.aliases {
            merged.aliases.entry(k.clone()).or_insert_with(|| v.clone());
        }
        if merged.views.len() > 3000 {
            let keep_keys: Vec<String> = merged.views.keys().take(3000).cloned().collect();
            merged.views.retain(|k, _| keep_keys.contains(k));
        }
        if let Ok(json) = serde_json::to_string_pretty(&merged) {
            let _ = write_json_atomic(&path, &json);
        }
    });
}

pub fn update_folder_view_atomic(key: &str, view: ViewStyle) {
    let path = folder_views_path();
    let _ = with_file_lock(&path, || {
        let mut merged = load_folder_views();
        merged.views.insert(key.to_string(), view);
        if merged.views.len() > 3000 {
            let keep_keys: Vec<String> = merged.views.keys().take(3000).cloned().collect();
            merged.views.retain(|k, _| keep_keys.contains(k));
        }
        if let Ok(json) = serde_json::to_string_pretty(&merged) {
            let _ = write_json_atomic(&path, &json);
        }
    });
}

pub fn update_folder_alias_atomic(key: &str, alias: Option<String>) {
    let path = folder_views_path();
    let _ = with_file_lock(&path, || {
        let mut merged = load_folder_views();
        match alias {
            Some(a) if !a.is_empty() => {
                merged.aliases.insert(key.to_string(), a);
            }
            _ => {
                merged.aliases.remove(key);
            }
        }
        if let Ok(json) = serde_json::to_string_pretty(&merged) {
            let _ = write_json_atomic(&path, &json);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_window_view_save_never_reverts_newer_alias() {
        let item = r"f:\fixture\r79_replay_item.txt";
        update_folder_alias_atomic(item, Some("original".into()));
        let mut stale_window = load_folder_views();
        update_folder_alias_atomic(item, Some("new".into()));
        stale_window.views.insert(r"f:\fixture\r79_dir".into(), ViewStyle::LargeIcons);
        save_folder_views(&stale_window);
        let after = load_folder_views();
        assert_eq!(after.aliases.get(item).map(String::as_str), Some("new"));
        // Clean up test keys
        update_folder_alias_atomic(item, None);
    }

    #[test]
    fn single_field_config_update_preserves_other_window_preference() {
        assert!(update_config_field_atomic(|c| {
            c.show_hidden = true;
            c.show_extensions = true;
        }));
        assert!(update_config_field_atomic(|c| {
            c.show_extensions = false;
        }));
        let after = load_config();
        assert!(after.show_hidden);
        assert!(!after.show_extensions);
    }

    #[test]
    fn saved_tab_session_roundtrip_and_backcompat() {
        // Legacy JSON without saved_tabs deserializes cleanly with restore_tabs_on_startup=true
        let legacy: LumaFilesConfig = serde_json::from_str(r#"{"show_nav_pane":false}"#).unwrap();
        assert!(!legacy.show_nav_pane);
        assert!(legacy.restore_tabs_on_startup);
        assert!(legacy.saved_tabs.is_empty());

        let mut cfg = LumaFilesConfig::default();
        cfg.saved_tabs = vec![
            SavedTabSession {
                left_path: "C:\\Users".into(),
                right_path: "D:\\Work".into(),
                dual_pane: true,
            },
            SavedTabSession {
                left_path: "E:\\Media".into(),
                right_path: "E:\\Media".into(),
                dual_pane: false,
            },
        ];
        cfg.saved_active_tab = 1;
        let json = serde_json::to_string(&cfg).unwrap();
        let back: LumaFilesConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(back.saved_tabs, cfg.saved_tabs);
        assert_eq!(back.saved_active_tab, 1);
    }
}

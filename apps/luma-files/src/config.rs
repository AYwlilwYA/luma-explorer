#![allow(dead_code)]
//! Persistent user preferences for Luma Files stored in `%LOCALAPPDATA%\LumaShell\luma-files-config.json`.

use crate::state::{DetailsColumnWidths, GroupByField, MotionLevel, ViewStyle, VisibleColumns};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;


#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomShellExt {
    pub id: String,
    pub label: String,
    pub command: String,
    /// "all" | "file" | "dir" | "bg"
    pub scope: String,
    pub enabled: bool,
}

impl Default for CustomShellExt {
    fn default() -> Self {
        Self {
            id: String::new(),
            label: String::new(),
            command: String::new(),
            scope: "all".to_string(),
            enabled: true,
        }
    }
}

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
    pub extension_layout: String,
    pub extension_anchors: std::collections::HashMap<String, String>,
    pub extension_order: Vec<String>,
    pub item_order: Vec<String>,
    pub disabled_shell_ext_ids: Vec<String>,
    pub custom_shell_exts: Vec<CustomShellExt>,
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
            extension_layout: "system".into(),
            extension_anchors: Default::default(),
            extension_order: Vec::new(),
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
            custom_shell_exts: Vec::new(),
        }
    }
}

impl ContextMenuConfig {
    pub fn arrange(&self, builtins: &[(&str, bool)], extensions: &[(String, shell_protocol::menu_policy::MenuPlacement)]) -> Vec<(bool, usize, bool)> {
        shell_protocol::menu_policy::arrange_menu(builtins, extensions, &self.extension_layout, &self.extension_order, &self.extension_anchors)
    }

    pub fn is_ext_enabled(&self, id: &str) -> bool {
        self.load_shell_extensions
            && !self.disabled_shell_ext_ids.iter().any(|x| x.eq_ignore_ascii_case(id))
    }

    /// Checks whether a Shell extension is enabled by matching either its exact `id`
    /// or its shared label-based identifier (`ext:<scope>:<label_lower>` / `<label_lower>`).
    pub fn is_ext_enabled_for(&self, id: &str, label: &str, scope_tag: &str) -> bool {
        if !self.load_shell_extensions {
            return false;
        }
        let opt = shell_protocol::menu_policy::MenuOption::new(scope_tag, label, id);
        !self.disabled_shell_ext_ids.iter().any(|x| opt.matches(x) || x.eq_ignore_ascii_case(id))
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
    pub single_click:bool,
    pub hover_select:bool,
    pub hide_recent: bool,
    pub icons_only: bool,
    pub show_extensions: bool,
    pub show_hidden: bool,
    pub show_system: bool,
    pub preview_open: bool,
    pub details_mode: bool,
    pub startup: u8,
    pub default_view: ViewStyle,
    pub open_with_grid: bool,
    pub visible_cols: VisibleColumns,
    pub col_widths: DetailsColumnWidths,
    pub column_order: Vec<String>,
    pub extra_columns: Vec<String>,
    pub extra_col_widths: std::collections::HashMap<String, f32>,
    pub preload_folder_sizes: bool,
    pub recursive_folder_sizes: bool,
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
            single_click:false,
            hover_select:false,
            hide_recent: false,
            icons_only: false,
            show_extensions: true,
            show_hidden: false,
            show_system: false,
            preview_open: true,
            details_mode: false,
            startup: 0,
            default_view: ViewStyle::Details,
            open_with_grid: false,
            visible_cols: VisibleColumns::default(),
            col_widths: DetailsColumnWidths::default(),
            column_order: Vec::new(),
            extra_columns: Vec::new(),
            extra_col_widths: std::collections::HashMap::new(),
            preload_folder_sizes: true,
            recursive_folder_sizes: false,
            group_by: GroupByField::None,
            motion_level: MotionLevel::Full,
            context_menu: ContextMenuConfig::default(),
            restore_tabs_on_startup: true,
            saved_tabs: Vec::new(),
            saved_active_tab: 0,
        }
    }
}

pub(crate) fn store_dir() -> PathBuf {
    #[cfg(not(test))]
    let dir = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("LumaShell");
    #[cfg(test)]
    let dir = {
        thread_local! {
            static TEST_ROOT: PathBuf = std::env::temp_dir().join(format!(
                "luma-files-{}-{:?}-{}", std::process::id(), std::thread::current().id(),
                std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos()
            ));
        }
        TEST_ROOT.with(Clone::clone)
    };
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn config_path() -> PathBuf {
    let dir = store_dir();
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
    let dir = store_dir();
    dir.join("context-menu-config.json")
}

// 先锁主配置，再同步桌面菜单镜像。
pub fn update_context_menu(mutate: impl FnOnce(&mut ContextMenuConfig)) -> Option<ContextMenuConfig> {
    let path = config_path();
    with_file_lock(&path, || {
        let mut disk: LumaFilesConfig = match std::fs::read_to_string(&path) {
            Ok(raw) => serde_json::from_str(&raw).ok()?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => LumaFilesConfig::default(),
            Err(_) => return None,
        };
        mutate(&mut disk.context_menu);
        let json = serde_json::to_string_pretty(&disk).ok()?;
        if !write_json_atomic(&path, &json) { return None; }
        let mirror = shared_context_menu_config_path();
        if with_file_lock(&mirror, || {
            serde_json::to_string_pretty(&disk.context_menu).is_ok_and(|raw| write_json_atomic(&mirror, &raw))
        }) != Some(true) {
            tracing::warn!("右键菜单镜像写入失败");
        }
        Some(disk.context_menu)
    }).flatten()
}

/// Atomically updates ONLY the mutated preference field(s) on the latest on-disk
/// `luma-files-config.json` under a cross-process lock, returning `false` if the lock
/// cannot be acquired (never writing through a held lock or overwriting sibling preferences).
pub fn update_config_field_atomic(mutate: impl FnOnce(&mut LumaFilesConfig)) -> bool {
    let path = config_path();
    with_file_lock(&path, || {
        let mut disk = match std::fs::read_to_string(&path) {
            Ok(raw) => match serde_json::from_str(&raw) {
                Ok(value) => value,
                Err(_) => return false,
            },
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => LumaFilesConfig::default(),
            Err(_) => return false,
        };
        mutate(&mut disk);
        serde_json::to_string_pretty(&disk).is_ok_and(|json| write_json_atomic(&path, &json))
    })
    .unwrap_or(false)
}


/// Centralized per-folder view memory (Shell Bags style) + custom file/folder aliases (注释/别名),
/// persisted to `%LOCALAPPDATA%\LumaShell\folder-views.json` without polluting target directories.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FolderViewsStore {
    #[serde(default)]
    pub layouts: std::collections::HashMap<String,crate::daily::Layout>,
    #[serde(default)]
    pub layouts_by_type: std::collections::HashMap<crate::state::FolderTemplate,crate::daily::Layout>,
    #[serde(default)]
    pub quick: crate::daily::QuickConfig,
    #[serde(default)]
    pub template_views: std::collections::HashMap<crate::state::FolderTemplate, ViewStyle>,
    #[serde(default)]
    device_grid_version: u8,
    #[serde(default)]
    pub templates: std::collections::HashMap<String, crate::state::FolderTemplate>,
    #[serde(default)]
    pub views: std::collections::HashMap<String, ViewStyle>,
    #[serde(default)]
    pub aliases: std::collections::HashMap<String, String>,
}

impl FolderViewsStore {
    fn migrate_device_view(&mut self) {
        if self.device_grid_version != 0 { return; }
        self.views.remove(&crate::state::normalize_path_key("shell:ThisPc"));
        self.device_grid_version = 1;
        tracing::debug!(target: "luma_files::template", "使用设备分栏模板");
    }
}

pub fn folder_views_path() -> PathBuf {
    let dir = store_dir();
    dir.join("folder-views.json")
}

pub fn load_folder_views() -> FolderViewsStore {
    let path = folder_views_path();
    let mut store = std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<FolderViewsStore>(&s).ok())
        .unwrap_or_default();
    store.migrate_device_view();
    store
}

static WRITE_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

pub(crate) fn with_file_lock<T>(target: &std::path::Path, f: impl FnOnce() -> T) -> Option<T> {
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

pub(crate) fn write_json_atomic(path: &std::path::Path, json: &str) -> bool {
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

pub(crate) fn update_views(mutate: impl FnOnce(&mut FolderViewsStore)) -> bool {
    let path = folder_views_path();
    with_file_lock(&path, || {
        let mut merged = match std::fs::read_to_string(&path) {
            Ok(raw) => match serde_json::from_str(&raw) {
                Ok(value) => value,
                Err(_) => return false,
            },
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => FolderViewsStore::default(),
            Err(_) => return false,
        };
        merged.migrate_device_view();
        mutate(&mut merged);
        serde_json::to_string_pretty(&merged).is_ok_and(|json| write_json_atomic(&path, &json))
    }).unwrap_or(false)
}

pub fn set_template_view(key: &str, template: crate::state::FolderTemplate, view: Option<ViewStyle>, layout: crate::daily::Layout) -> bool {
    update_views(|store| {
        if view.is_some() {
            store.views.remove(key);
            store.layouts.remove(key);
        }
        if view.is_some(){ store.layouts_by_type.insert(template,layout); } else { store.layouts_by_type.remove(&template); }
        if let Some(v) = view { store.template_views.insert(template, v); }
        else { store.template_views.remove(&template); }
    })
}

pub fn update_folder_template(key: &str, template: Option<crate::state::FolderTemplate>) -> bool {
    update_views(|store| {
        store.views.remove(key);
        store.layouts.remove(key);
        if let Some(t) = template { store.templates.insert(key.to_owned(), t); }
        else { store.templates.remove(key); }
    })
}

pub fn update_folder_view_atomic(key: &str, view: ViewStyle) -> bool {
    update_views(|merged| {
        if merged.views.len() >= 3000 && !merged.views.contains_key(key)
            && let Some(old) = merged.views.keys().next().cloned()
        {
            merged.views.remove(&old);
        }
        merged.views.insert(key.to_owned(), view);
    })
}

pub fn update_folder_alias_atomic(key: &str, alias: Option<String>) -> bool {
    update_views(|merged| {
        if let Some(value) = alias.filter(|value| !value.is_empty()) {
            merged.aliases.insert(key.to_owned(), value);
        } else {
            merged.aliases.remove(key);
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_this_pc_override_resets_once_without_changing_other_views() {
        let mut store: FolderViewsStore = serde_json::from_str(
            r#"{"views":{"shell:thispc":"Details","dir":"List"},"aliases":{"dir":"foo"}}"#,
        ).unwrap();
        store.migrate_device_view();
        assert!(!store.views.contains_key("shell:thispc"));
        assert_eq!(store.views["dir"], ViewStyle::List);
        assert_eq!(store.aliases["dir"], "foo");
        store.views.insert("shell:thispc".into(), ViewStyle::Details);
        let mut reopened: FolderViewsStore = serde_json::from_str(&serde_json::to_string(&store).unwrap()).unwrap();
        reopened.migrate_device_view();
        assert_eq!(reopened.views["shell:thispc"], ViewStyle::Details);
    }

    #[test]
    fn templates_are_optional_and_round_trip_alongside_view_memory() {
        let old = r#"{"views":{"dir":"List"},"aliases":{"a":"b"}}"#;
        let mut store: FolderViewsStore = serde_json::from_str(old).unwrap();
        assert!(store.templates.is_empty());
        store.templates.insert("dir".into(), crate::state::FolderTemplate::Music);
        let raw = serde_json::to_string(&store).unwrap();
        let decoded: FolderViewsStore = serde_json::from_str(&raw).unwrap();
        assert_eq!(decoded.templates, store.templates);
        assert_eq!(decoded.views, store.views);
        assert_eq!(decoded.aliases, store.aliases);
    }

    #[test]
    fn malformed_config_is_preserved_on_update() {
        let path = config_path();
        std::fs::write(&path, "{").unwrap();
        assert!(!update_config_field_atomic(|cfg| cfg.show_extensions = true));
        assert_eq!(std::fs::read_to_string(path).unwrap(), "{");
    }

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

    #[test]
    fn extension_layout_survives_other_menu_edits() {
        let legacy: ContextMenuConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(legacy.extension_layout, "system");
        update_context_menu(|c| {
            c.extension_layout = "custom".into();
            c.extension_order.push("menu:file:verb:zip".into());
            c.extension_anchors.insert("menu:file:verb:zip".into(), "cut".into());
        }).unwrap();
        update_context_menu(|c| c.show_tags_row = false).unwrap();
        let mirror: ContextMenuConfig = serde_json::from_slice(&std::fs::read(shared_context_menu_config_path()).unwrap()).unwrap();
        for cfg in [load_config().context_menu, mirror] {
            assert_eq!(cfg.extension_layout, "custom");
            assert_eq!(cfg.extension_order, ["menu:file:verb:zip"]);
            assert_eq!(cfg.extension_anchors["menu:file:verb:zip"], "cut");
            assert!(!cfg.show_tags_row);
        }
    }

    #[test]
    fn d18_and_d4_config_defaults_and_roundtrip() {
        let legacy: LumaFilesConfig = serde_json::from_str(r#"{"show_nav_pane":true}"#).unwrap();
        assert!(legacy.preload_folder_sizes, "preload_folder_sizes must default to true");
        assert!(!legacy.recursive_folder_sizes);
        let old: LumaFilesConfig = serde_json::from_str(r#"{"preload_folder_sizes":true}"#).unwrap();
        assert!(!old.recursive_folder_sizes);
        assert!(legacy.extra_columns.is_empty());
        assert!(legacy.extra_col_widths.is_empty());

        let mut cfg = LumaFilesConfig::default();
        cfg.preload_folder_sizes = false;
        cfg.recursive_folder_sizes = true;
        cfg.column_order = vec!["System.ItemNameDisplay".into(),"System.Author".into(),"System.Size".into()];
        cfg.extra_columns = vec!["System.Author".into(), "System.Photo.CameraModel".into()];
        cfg.extra_col_widths.insert("System.Author".into(), 180.0);
        let json = serde_json::to_string(&cfg).unwrap();
        let back: LumaFilesConfig = serde_json::from_str(&json).unwrap();
        assert!(!back.preload_folder_sizes);
        assert!(back.recursive_folder_sizes);
        assert_eq!(back.extra_columns, cfg.extra_columns);
        assert_eq!(back.column_order, cfg.column_order);
        assert_eq!(back.extra_col_widths.get("System.Author").copied(), Some(180.0));
    }
}

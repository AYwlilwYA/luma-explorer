//! 右键菜单统一目标快照与命令模型。
#![allow(dead_code)]

use crate::config::ContextMenuConfig;
use crate::renderer::win::HitTarget;
use crate::shell_ext::{ShellExtEntry, ShellExtSubItem};
use crate::state::{
    ActivePopup, BlankSubmenu, FileCtxSubmenu, GroupByField, LumaFilesState, PaneId, PaneState,
    SortField, ViewStyle, is_archive_virtual_path, normalize_path_key,
};
use shell_protocol::menu_policy::MenuOption;
use std::collections::HashSet;

const EXT_PAGE_SIZE: usize = 24;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TargetItem {
    pub path: String,
    pub is_dir: bool,
    pub size_bytes: Option<u64>,
    pub modified_epoch: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuTarget {
    pub session: u64,
    pub tab: u64,
    pub pane: PaneId,
    pub request: u64,
    pub directory: String,
    pub primary: String,
    pub primary_is_dir: bool,
    pub items: Vec<TargetItem>,
    pub scope: &'static str,
    pub modifiers: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandSource {
    Core,
    Object,
    ShellVerb,
    ThirdParty,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MenuCommand {
    pub id: String,
    pub source: CommandSource,
    pub label: String,
    pub hint: String,
    pub enabled: bool,
    pub checked: bool,
    pub danger: bool,
    pub separator_before: bool,
    pub children: Vec<MenuCommand>,
    pub exec: HitTarget,
}

#[derive(Debug, Clone, Default)]
pub struct CommandMenu {
    pub commands: Vec<MenuCommand>,
    pub children: Vec<MenuCommand>,
    pub fixed_rows: usize,
}

fn is_virtual_target_path(path: &str) -> bool {
    is_archive_virtual_path(path)
        || path
            .get(..6)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("shell:"))
}

fn is_recycle_item_path(path: &str) -> bool {
    path.to_ascii_lowercase().contains("\\$recycle.bin\\")
}

fn path_eq(left: &str, right: &str) -> bool {
    left == right || normalize_path_key(left) == normalize_path_key(right)
}

fn row_matches_path(row: &crate::state::FileRow, path: &str) -> bool {
    row.full_path.to_str().is_some_and(|row_path| path_eq(row_path, path))
}

fn row_for_path<'a>(pane: &'a PaneState, path: &str) -> Option<&'a crate::state::FileRow> {
    pane.entries.iter().find(|row| row_matches_path(row, path))
}

impl MenuTarget {
    pub fn capture(
        state: &LumaFilesState,
        pane: PaneId,
        primary_dir: bool,
        modifiers: u8,
    ) -> Option<Self> {
        let tab = state.current_tab();
        let p = tab.pane(pane);
        let session = state.ctx_menu_session_id;
        let primary = p.primary_selected.clone();

        let mut selected: Vec<String> = if !p.selected_paths.is_empty() {
            p.selected_paths.iter().cloned().collect()
        } else {
            primary.clone().into_iter().collect()
        };

        if selected.is_empty() {
            return Some(Self {
                session,
                tab: tab.id,
                pane,
                request: p.active_request_id,
                directory: p.current_path.clone(),
                primary: String::new(),
                primary_is_dir: false,
                items: Vec::new(),
                scope: "bg",
                modifiers,
            });
        }

        let primary = primary?;
        if !selected.iter().any(|path| path == &primary) {
            return None;
        }
        selected.sort();
        let selected_set: HashSet<&str> = selected.iter().map(String::as_str).collect();

        let mut items = Vec::with_capacity(selected.len());
        let primary_row = row_for_path(p, &primary);
        items.push(TargetItem {
            path: primary.clone(),
            is_dir: primary_dir,
            size_bytes: primary_row.and_then(|row| row.size_bytes),
            modified_epoch: primary_row.map_or(0, |row| row.modified_epoch),
        });
        items[0].is_dir = primary_dir;
        let mut added: HashSet<String> = HashSet::new();
        added.insert(primary.clone());

        for row in &p.entries {
            let Some(path) = row.full_path.to_str() else {
                continue;
            };
            if added.contains(path) || !selected_set.contains(path) {
                continue;
            }
            items.push(TargetItem {
                path: path.to_owned(),
                is_dir: row.is_dir,
                size_bytes: row.size_bytes,
                modified_epoch: row.modified_epoch,
            });
            added.insert(path.to_owned());
        }

        let mut missing: Vec<String> = selected
            .iter()
            .filter(|path| !added.contains(path.as_str()))
            .cloned()
            .collect();
        missing.sort();
        for path in missing {
            items.push(TargetItem {
                path,
                is_dir: false,
                size_bytes: None,
                modified_epoch: 0,
            });
        }

        let paths: Vec<String> = items.iter().map(|item| item.path.clone()).collect();
        let dirs: Vec<bool> = items.iter().map(|item| item.is_dir).collect();
        let scope = crate::shell_ext::menu_scope(&paths, &dirs);
        Some(Self {
            session,
            tab: tab.id,
            pane,
            request: p.active_request_id,
            directory: p.current_path.clone(),
            primary,
            primary_is_dir: primary_dir,
            items,
            scope,
            modifiers,
        })
    }

    pub fn matches_state(&self, state: &LumaFilesState) -> bool {
        if state.closing_ctx_menu {
            return false;
        }
        if state.ctx_menu_session_id != self.session {
            return false;
        }
        let tab = state.current_tab();
        if tab.id != self.tab || tab.active_pane != self.pane {
            return false;
        }
        let p = tab.pane(self.pane);
        if p.active_request_id != self.request {
            return false;
        }
        if normalize_path_key(&p.current_path) != normalize_path_key(&self.directory) {
            return false;
        }

        let background = self.scope == "bg" || (self.items.is_empty() && self.primary.is_empty());
        if background {
            if !matches!(
                state.active_popup,
                ActivePopup::BlankContextMenu { pane, .. } if pane == self.pane
            ) {
                return false;
            }
            return p.primary_selected.is_none() && p.selected_paths.is_empty();
        }

        if !matches!(
            state.active_popup,
            ActivePopup::ContextMenu { pane, .. } if pane == self.pane
        ) {
            return false;
        }
        if self.items.is_empty()
            || self.primary.is_empty()
            || self.items[0].path != self.primary
            || self.items[0].is_dir != self.primary_is_dir
        {
            return false;
        }
        if p.primary_selected.as_deref() != Some(self.primary.as_str()) {
            return false;
        }
        if p.selected_paths.is_empty() {
            if p.primary_selected.is_none() || self.items.len() != 1 {
                return false;
            }
            return p.primary_selected.as_deref() == Some(self.items[0].path.as_str());
        }
        if p.selected_paths.len() != self.items.len() {
            return false;
        }
        let mut seen = HashSet::with_capacity(self.items.len());
        for item in &self.items {
            if !seen.insert(item.path.as_str()) || !p.selected_paths.contains(&item.path) {
                return false;
            }
        }
        true
    }

    pub fn files_match_disk(&self) -> bool {
        if self.items.is_empty() {
            return self.scope == "bg" && self.primary.is_empty();
        }
        if self.primary.is_empty()
            || self.items[0].path != self.primary
            || self.items[0].is_dir != self.primary_is_dir
        {
            return false;
        }
        let mut seen = HashSet::with_capacity(self.items.len());
        for item in &self.items {
            if item.path.is_empty() || !seen.insert(item.path.as_str()) {
                return false;
            }
        }
        if self
            .items
            .iter()
            .any(|item| is_virtual_target_path(&item.path))
        {
            return true;
        }
        for item in &self.items {
            let Ok(meta) = std::fs::metadata(&item.path) else {
                return false;
            };
            if meta.is_dir() != item.is_dir {
                return false;
            }
            // 回收站行显示删除时间与原始大小，不能与 $R 实际元数据直接比较。
            if item.is_dir || is_recycle_item_path(&item.path) {
                continue;
            }
            if item.size_bytes != Some(meta.len()) {
                return false;
            }
            let Ok(modified) = meta.modified() else {
                return false;
            };
            let Ok(modified) = modified.duration_since(std::time::UNIX_EPOCH) else {
                return false;
            };
            if modified.as_secs() as i64 != item.modified_epoch {
                return false;
            }
        }
        true
    }
}

impl MenuCommand {
    pub fn find_by_id(&self, id: &str) -> Option<&MenuCommand> {
        if self.id == id {
            return Some(self);
        }
        self.children.iter().find_map(|child| child.find_by_id(id))
    }

    pub fn contains_enabled(&self, target: &HitTarget) -> bool {
        if !self.enabled {
            return false;
        }
        if &self.exec == target {
            return true;
        }
        self.children
            .iter()
            .any(|child| child.contains_enabled(target))
    }

    pub fn contains_enabled_id(&self, id: &str) -> bool {
        if !self.enabled {
            return false;
        }
        if self.id == id {
            return true;
        }
        self.children
            .iter()
            .any(|child| child.contains_enabled_id(id))
    }
}

impl CommandMenu {
    pub fn find_by_id(&self, id: &str) -> Option<&MenuCommand> {
        self.commands
            .iter()
            .find_map(|command| command.find_by_id(id))
            .or_else(|| self.children.iter().find_map(|command| command.find_by_id(id)))
    }

    pub fn contains_enabled(&self, target: &HitTarget) -> bool {
        self.commands
            .iter()
            .any(|command| command.contains_enabled(target))
            || self
                .children
                .iter()
                .any(|command| command.contains_enabled(target))
    }

    pub fn contains_enabled_id(&self, id: &str) -> bool {
        self.commands
            .iter()
            .any(|command| command.contains_enabled_id(id))
            || self
                .children
                .iter()
                .any(|command| command.contains_enabled_id(id))
    }
}

fn is_blank_separator(command: &MenuCommand) -> bool {
    command.id.is_empty() && command.label.is_empty() && command.children.is_empty()
}

pub fn sanitize_commands(commands: &mut Vec<MenuCommand>) {
    let mut cleaned = Vec::with_capacity(commands.len());
    let mut pending_separator = false;
    for mut command in commands.drain(..) {
        sanitize_commands(&mut command.children);
        if is_blank_separator(&command) {
            pending_separator = true;
            continue;
        }
        if pending_separator {
            command.separator_before = true;
            pending_separator = false;
        }
        if cleaned.is_empty() || cleaned.last().is_some_and(|prev: &MenuCommand| prev.separator_before) {
            command.separator_before = false;
        }
        cleaned.push(command);
    }
    *commands = cleaned;
}

fn dedupe_commands(commands: &mut Vec<MenuCommand>) {
    let mut kept: Vec<MenuCommand> = Vec::with_capacity(commands.len());
    for mut command in commands.drain(..) {
        dedupe_commands(&mut command.children);
        let duplicate_id = !command.id.is_empty()
            && kept.iter().any(|existing| existing.id == command.id);
        let duplicate_exec = kept.iter().any(|existing| existing.exec == command.exec);
        if duplicate_id || duplicate_exec {
            continue;
        }
        kept.push(command);
    }
    *commands = kept;
}

fn extension_source(command: &str) -> CommandSource {
    if command.starts_with("shellex:")
        || command.starts_with("registry:")
        || command.starts_with("ext:")
    {
        CommandSource::ThirdParty
    } else {
        CommandSource::ShellVerb
    }
}

fn extension_base(entry: &ShellExtEntry) -> String {
    let raw = if !entry.id.trim().is_empty() {
        entry.id.trim()
    } else {
        entry.command.trim()
    };
    raw.to_owned()
}

fn extension_id(entry: &ShellExtEntry) -> String {
    format!("ext:{}", extension_base(entry))
}

fn extension_child_id(entry: &ShellExtEntry, sub: &ShellExtSubItem) -> String {
    format!("ext:{}:{}", extension_base(entry), sub.command.trim())
}

fn extension_enabled(cfg: &ContextMenuConfig, scope: &str, entry: &ShellExtEntry) -> bool {
    cfg.load_shell_extensions && cfg.is_ext_enabled_for(&entry.id, &entry.label, scope)
}

fn extension_children(
    cfg: &ContextMenuConfig,
    scope: &str,
    entry: &ShellExtEntry,
    parent_enabled: bool,
) -> Vec<MenuCommand> {
    let parent = MenuOption::new(scope, &entry.label, &entry.id);
    let mut children = Vec::new();
    for sub in &entry.sub_items {
        if sub.command.trim().is_empty() {
            continue;
        }
        let child = parent.child(&sub.label);
        let child_enabled = !cfg
            .disabled_shell_ext_ids
            .iter()
            .any(|id| child.matches(id) || id.eq_ignore_ascii_case(sub.command.trim()));
        children.push(MenuCommand {
            id: extension_child_id(entry, sub),
            source: extension_source(&sub.command),
            label: crate::shell_ext::display_label(&sub.label).to_owned(),
            hint: String::new(),
            enabled: parent_enabled && child_enabled,
            checked: false,
            danger: false,
            separator_before: sub.separator_before,
            children: Vec::new(),
            exec: HitTarget::CtxRunShellExt(sub.command.clone()),
        });
    }
    children
}

fn build_item_ext_entry(
    state: &LumaFilesState,
    scope: &str,
    entry: &ShellExtEntry,
    index: usize,
    submenu: Option<FileCtxSubmenu>,
) -> Option<(String, MenuCommand)> {
    let cfg = &state.ctx_menu_cfg;
    let has_sub = !entry.sub_items.is_empty() || entry.label.ends_with(" ▸");
    if !has_sub && entry.command.trim().is_empty() {
        return None;
    }
    let enabled = extension_enabled(cfg, scope, entry);
    let children = extension_children(cfg, scope, entry, enabled);
    if !entry.sub_items.is_empty() && children.is_empty() {
        return None;
    }
    let id = extension_id(entry);
    let command = MenuCommand {
        id: id.clone(),
        source: extension_source(&entry.command),
        label: crate::shell_ext::display_label(&entry.label).to_owned(),
        hint: if has_sub { "▸".to_owned() } else { String::new() },
        enabled,
        checked: matches!(submenu, Some(FileCtxSubmenu::ExtSub(active)) if active == index),
        danger: false,
        separator_before: false,
        children,
        exec: HitTarget::CtxRunShellExt(entry.command.clone()),
    };
    Some((id, command))
}

fn build_background_ext_entry(
    state: &LumaFilesState,
    entry: &ShellExtEntry,
    index: usize,
    submenu: Option<BlankSubmenu>,
) -> Option<(String, MenuCommand)> {
    let cfg = &state.ctx_menu_cfg;
    let has_sub = !entry.sub_items.is_empty();
    if !has_sub && entry.command.trim().is_empty() {
        return None;
    }
    let enabled = extension_enabled(cfg, "bg", entry);
    let children = extension_children(cfg, "bg", entry, enabled);
    if !entry.sub_items.is_empty() && children.is_empty() {
        return None;
    }
    let id = extension_id(entry);
    let command = MenuCommand {
        id: id.clone(),
        source: extension_source(&entry.command),
        label: entry.label.clone(),
        hint: if has_sub { "▸".to_owned() } else { String::new() },
        enabled,
        checked: matches!(submenu, Some(BlankSubmenu::Extension(active)) if active == index),
        danger: false,
        separator_before: false,
        children,
        exec: if has_sub {
            HitTarget::BlankGroup(index)
        } else {
            HitTarget::CtxRunShellExt(entry.command.clone())
        },
    };
    Some((id, command))
}

fn core_command(
    action: &'static str,
    label: impl Into<String>,
    hint: &str,
    separator_before: bool,
    source: CommandSource,
    exec: HitTarget,
) -> MenuCommand {
    MenuCommand {
        id: format!("core:{action}"),
        source,
        label: label.into(),
        hint: hint.to_owned(),
        enabled: true,
        checked: false,
        danger: false,
        separator_before,
        children: Vec::new(),
        exec,
    }
}

fn is_recycle_path(path: &str) -> bool {
    path.eq_ignore_ascii_case("shell:RecycleBinFolder")
        || path.eq_ignore_ascii_case("shell:RecycleBin")
}

fn shift_is_held(state: &LumaFilesState) -> bool {
    if let Some(target) = &state.ctx_menu_target {
        return target.modifiers & 1 != 0;
    }
    #[cfg(windows)]
    {
        use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_SHIFT};
        unsafe { (GetKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0 }
    }
    #[cfg(not(windows))]
    {
        false
    }
}

fn item_scope(state: &LumaFilesState, selected: &[String], primary_is_dir: bool) -> &'static str {
    if let Some(target) = state.ctx_menu_target.as_ref().filter(|target| target.scope != "bg") {
        return target.scope;
    }
    if !selected.is_empty() && selected.iter().all(|path| crate::shell_ext::is_drive_root(path)) {
        return "drive";
    }
    let p = state.current_tab().active();
    let all_dirs = !selected.is_empty()
        && selected.iter().all(|path| {
            row_for_path(p, path).map_or(false, |row| row.is_dir)
        });
    if all_dirs || (selected.is_empty() && primary_is_dir) {
        "dir"
    } else {
        "file"
    }
}

pub fn build_item_menu(
    state: &LumaFilesState,
    pane: PaneId,
    submenu: Option<FileCtxSubmenu>,
) -> CommandMenu {
    let p = state.current_tab().pane(pane);
    let target = state.ctx_menu_target.as_ref();
    let selected: Vec<String> = match target {
        Some(target) if !target.items.is_empty() => target
            .items
            .iter()
            .map(|item| item.path.clone())
            .collect(),
        _ => {
            if p.selected_paths.is_empty() {
                p.primary_selected.clone().into_iter().collect()
            } else {
                p.selected_paths.iter().cloned().collect()
            }
        }
    };
    if crate::state::portable_path(&p.current_path) {
        let mut menu=CommandMenu::default();
        let mut add=|action,label|menu.commands.push(core_command(action,label,"",false,CommandSource::Object,HitTarget::CtxAction(action)));
        if selected.len()==1{add("open","打开");}
        if p.current_path!="shell:Devices" && !selected.is_empty() && selected.iter().all(|v|crate::engine_worker::win::portable::can_transfer(v)){
            if state.current_tab().dual_pane {add("device_copy","复制到另一窗格");}
            add("device_delete","从设备删除…");
        }
        return menu;
    }
    let sel_cnt = selected.len();
    let primary_path = target
        .map(|target| target.primary.clone())
        .or_else(|| p.primary_selected.clone());
    let primary_is_dir = target
        .map(|target| target.primary_is_dir)
        .unwrap_or(state.ctx_menu_primary_is_dir);
    let primary_ext = primary_path
        .as_deref()
        .and_then(|path| std::path::Path::new(path).extension())
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.to_ascii_lowercase())
        .unwrap_or_default();
    let cfg = &state.ctx_menu_cfg;
    let scope = item_scope(state, &selected, primary_is_dir);
    let has_sendto = cfg.show_sendto && !state.shell_ext_catalog.send_to.is_empty();
    let drives = sel_cnt > 0
        && selected
            .iter()
            .all(|path| crate::shell_ext::is_drive_root(path));
    let active_path = state.current_tab().active().current_path.as_str();
    let in_recycle = is_recycle_path(active_path);
    let shift = shift_is_held(state);
    let classic = target.is_some_and(|target| target.modifiers & 2 != 0);

    let sendto_children: Vec<MenuCommand> = state
        .shell_ext_catalog
        .send_to
        .iter()
        .enumerate()
        .filter_map(|(index, item)| {
            let target_path = item.target_path.to_string_lossy();
            if target_path.is_empty() {
                return None;
            }
            Some(MenuCommand {
                id: format!("core:sendto:{}", normalize_path_key(&target_path)),
                source: CommandSource::ShellVerb,
                label: item.label.clone(),
                hint: String::new(),
                enabled: true,
                checked: false,
                danger: false,
                separator_before: false,
                children: Vec::new(),
                exec: HitTarget::CtxRunSendTo(index),
            })
        })
        .collect();

    let mut core: Vec<MenuCommand> = Vec::new();
    let mut builtin_keys: Vec<(&'static str, bool)> = Vec::new();
    let mut push = |action: &'static str,
                    label: String,
                    hint: &str,
                    separator: bool,
                    source: CommandSource| {
        builtin_keys.push((action, separator));
        core.push(core_command(
            action,
            label,
            hint,
            separator,
            source,
            HitTarget::CtxAction(action),
        ));
    };

    if drives {
        push(
            if sel_cnt > 1 { "open_drives" } else { "open" },
            "打开".into(),
            "",
            false,
            if sel_cnt > 1 { CommandSource::Object } else { CommandSource::Core },
        );
        push(
            "open_drive_windows",
            "在新窗口中打开".into(),
            "",
            false,
            CommandSource::Object,
        );
        if sel_cnt == 1 && cfg.show_new_tab {
            push(
                "open_new_tab",
                "在新标签页中打开".into(),
                "",
                false,
                CommandSource::Object,
            );
        }
        if sel_cnt == 1 {
            if let Some(row)=p.entries.iter().find(|r|r.id.eq_ignore_ascii_case(&selected[0])) {
                if matches!(row.file_type.as_str(),"可移动磁盘"|"光驱") {
                    push("drive_eject","弹出".into(),"",true,CommandSource::Object);
                }
                if row.file_type=="可移动磁盘" {push("drive_format","格式化…".into(),"",false,CommandSource::Object);}
            }
            push("drive_properties", "系统驱动器属性…".into(), "", true, CommandSource::Core);
            push("optimize", "优化驱动器…".into(), "", false, CommandSource::Core);
            push("bitlocker", "管理 BitLocker…".into(), "", false, CommandSource::Core);
        }
        push("properties", "属性".into(), "Alt+Enter", false, CommandSource::Core);
    }

    for key in cfg.item_order.iter().filter(|_| !drives) {
        match key.as_str() {
            "open" if sel_cnt <= 1 => push("open", "打开".into(), "", false, CommandSource::Core),
            "open_with" if sel_cnt <= 1 && !primary_is_dir && cfg.show_open_with => push(
                "open_with",
                "打开方式…".into(),
                "",
                false,
                CommandSource::Core,
            ),
            "open_new_tab" if sel_cnt <= 1 && primary_is_dir && cfg.show_new_tab => push(
                "open_new_tab",
                "在新标签页中打开".into(),
                "",
                false,
                CommandSource::Core,
            ),
            "cut" => push(
                "cut",
                if sel_cnt > 1 {
                    format!("剪切 ({sel_cnt} 项)")
                } else {
                    "剪切".into()
                },
                "Ctrl+X",
                true,
                CommandSource::Core,
            ),
            "copy" => push(
                "copy",
                if sel_cnt > 1 {
                    format!("复制 ({sel_cnt} 项)")
                } else {
                    "复制".into()
                },
                "Ctrl+C",
                true,
                CommandSource::Core,
            ),
            "copy_path" if cfg.show_copy_path => push(
                "copy_path",
                if sel_cnt > 1 {
                    "复制所有路径".into()
                } else {
                    "复制路径".into()
                },
                "",
                false,
                CommandSource::Core,
            ),
            "rename" if sel_cnt > 1 => push("rename", format!("批量重命名（{sel_cnt} 项）"), "F2", true, CommandSource::Core),
            "rename" if sel_cnt <= 1 => {
                if let Some(path) = primary_path.as_deref().filter(|path| std::path::Path::new(path).is_absolute()) {
                    let caption = match (state.is_pinned(path),primary_is_dir) {
                        (true,true)=>"从快速访问取消固定", (true,false)=>"取消收藏",
                        (false,true)=>"固定到快速访问", (false,false)=>"添加到收藏",
                    };
                    push("pin_quick",caption.into(),"",true,CommandSource::Core);
                }
                push("rename", "重命名".into(), "F2", true, CommandSource::Core);
                push(
                    "set_alias",
                    "设置别名 / 注释…".into(),
                    "",
                    false,
                    CommandSource::Core,
                );
            }
            "zip" if cfg.show_zip => push("zip", "压缩为 ZIP".into(), "", false, CommandSource::Core),
            "sendto" if has_sendto => push(
                "sendto",
                "发送到".into(),
                "▸",
                true,
                CommandSource::Core,
            ),
            "delete" => {
                let force_del = shift || in_recycle;
                let label = if force_del {
                    if sel_cnt > 1 {
                        format!("永久删除 ({sel_cnt} 项)")
                    } else {
                        "永久删除".into()
                    }
                } else if sel_cnt > 1 {
                    format!("删除 ({sel_cnt} 项)")
                } else {
                    "删除".into()
                };
                let hint = if force_del { "Shift+Del" } else { "Del" };
                push(if force_del { "delete_permanent" } else { "delete" }, label, hint, true, CommandSource::Core);
            }
            "properties" => push("properties", "属性".into(), "Alt+Enter", true, CommandSource::Core),
            _ => {}
        }
    }

    if in_recycle {
        let restore_label = if sel_cnt > 1 {
            format!("还原 ({sel_cnt} 项)")
        } else {
            "还原".into()
        };
        let insert_core = |core: &mut Vec<MenuCommand>,
                           keys: &mut Vec<(&'static str, bool)>,
                           index: usize,
                           action: &'static str,
                           label: String,
                           source: CommandSource| {
            let pos = index.min(core.len());
            keys.insert(pos, (action, false));
            core.insert(
                pos,
                core_command(action, label, "", false, source, HitTarget::CtxAction(action)),
            );
        };
        insert_core(
            &mut core,
            &mut builtin_keys,
            0,
            "restore_recycle",
            restore_label,
            CommandSource::Object,
        );
        insert_core(
            &mut core,
            &mut builtin_keys,
            1,
            "empty_recycle_here",
            "清空回收站…".into(),
            CommandSource::Object,
        );
    }

    if !drives && !in_recycle && sel_cnt == 1 {
        let mut specials: Vec<(&'static str, &'static str, CommandSource)> = Vec::new();
        if !is_archive_virtual_path(active_path) && std::path::Path::new(&selected[0]).is_absolute() {
            if primary_is_dir {
                specials.push(("folder_sharing","共享与权限…",CommandSource::Object));
            }else if matches!(primary_ext.as_str(),"iso"|"vhd"|"vhdx") {
                specials.push(("image_mount","只读挂载",CommandSource::Object));
                specials.push(("image_unmount","卸载映像",CommandSource::Object));
            }
        }
        if active_path.eq_ignore_ascii_case("shell:Home") && !primary_is_dir && !state.quick.config.file(&selected[0]) {
            specials.push(("recent_hide","从最近记录中隐藏",CommandSource::Object));
        }
        if p.search_active && std::path::Path::new(&selected[0]).is_absolute() {
            specials.push(("search_location", "打开所在文件夹", CommandSource::Object));
        }
        if primary_is_dir {
            if selected[0].as_bytes().get(1)==Some(&b':') {
                specials.push(if state.quick.config.has_gallery_root(&selected[0]) {
                    ("gallery_remove", "从图库来源移除", CommandSource::Object)
                } else {
                    ("gallery_add", "添加到图库", CommandSource::Object)
                });
            }
            specials.push(("open_in_terminal", "在终端中打开", CommandSource::Object));
            specials.push(("new_window", "在新窗口中打开", CommandSource::Object));
        } else if matches!(primary_ext.as_str(), "png" | "jpg" | "jpeg" | "bmp" | "webp") {
            specials.push(("set_wallpaper", "设置为桌面背景", CommandSource::Object));
        } else if primary_ext == "zip" {
            if !is_archive_virtual_path(active_path) {
                specials.push(("unzip_here", "提取到同名新文件夹", CommandSource::Object));
                specials.push(("unzip_merge", "解压到当前位置…", CommandSource::Object));
                if state.current_tab().dual_pane {specials.push(("unzip_other","解压到另一窗格…",CommandSource::Object));}
            }
        } else if matches!(primary_ext.as_str(), "exe" | "msi" | "bat" | "cmd" | "ps1" | "lnk") {
            specials.push(("run_as_admin", "以管理员身份运行", CommandSource::Object));
            if shift {
                specials.push(("run_as_user", "以其他用户身份运行", CommandSource::Object));
            }
        }
        for (offset, (action, label, source)) in specials.into_iter().enumerate() {
            let pos = (1 + offset).min(core.len());
            builtin_keys.insert(pos, (action, false));
            core.insert(
                pos,
                core_command(action, label, "", false, source, HitTarget::CtxAction(action)),
            );
        }
    }

    if !drives && !in_recycle && !is_archive_virtual_path(active_path) {
        let (keep,release)=crate::cloud::options(&p.entries,&selected);
        for (allowed,action,label) in [(release,"cloud_release","释放空间"),(keep,"cloud_keep","始终保留在此设备上")] {
            if allowed {
                let pos=1.min(core.len());
                builtin_keys.insert(pos,(action,false));
                core.insert(pos,core_command(action,label,"",false,CommandSource::Object,HitTarget::CtxAction(action)));
            }
        }
    }

    // 项目菜单的发送到子项始终挂在发送到命令上。
    for command in &mut core {
        if command.id == "core:zip" && !in_recycle && !is_archive_virtual_path(active_path)
            && selected.iter().all(|path| std::path::Path::new(path).parent() == Some(std::path::Path::new(active_path))) {
            command.label = "压缩为".into();
            command.exec = HitTarget::CtxAction("pack_menu");
            command.checked = submenu == Some(FileCtxSubmenu::Pack);
            command.hint = "▸".into();
            command.children = [
                ("zip", "ZIP 压缩包", false), ("tar_create", "TAR 归档", false),
                ("seven_create", "7z · 标准", true), ("seven_fast", "7z · 快速", false),
                ("seven_ultra", "7z · 极限", false),
            ].into_iter().map(|(key, label, sep)| {
                let mut child = core_command(key, label, "", sep, CommandSource::Core, HitTarget::CtxAction(key));
                if key == "zip" { child.id = "core:zip:default".into(); }
                child
            }).collect();
        }
        if command.id == "core:sendto" {
            command.children = sendto_children.clone();
            command.checked = submenu == Some(FileCtxSubmenu::SendTo);
        }
        if command.id == "core:delete" {
            command.enabled = true;
        }
    }

    let builtin_rows: Vec<(&str, bool)> = builtin_keys.iter().map(|(key, sep)| (*key, *sep)).collect();
    let (order, fixed_rows) = state.arranged_menu(&builtin_rows);
    let mut ordered: Vec<MenuCommand> = Vec::with_capacity(order.len());
    let mut all_ext: Vec<MenuCommand> = Vec::new();
    let mut ext_ids: Vec<(usize, String)> = Vec::new();
    let mut seen_ext: HashSet<usize> = HashSet::new();
    let mut shown_ext = 0usize;

    for (is_ext, index, separator) in order {
        if is_ext {
            if !cfg.load_shell_extensions {
                continue;
            }
            let Some(entry) = state.active_ext_verbs.get(index) else {
                continue;
            };
            seen_ext.insert(index);
            if let Some((id, mut command)) =
                build_item_ext_entry(state, scope, entry, index, submenu)
            {
                command.separator_before = separator;
                ext_ids.push((index, id));
                if shown_ext < EXT_PAGE_SIZE {
                    shown_ext += 1;
                    ordered.push(command.clone());
                }
                all_ext.push(command);
            }
        } else if let Some(mut command) = core.get(index).cloned() {
            command.separator_before = separator;
            ordered.push(command);
        }
    }

    if cfg.load_shell_extensions {
        for index in 0..state.active_ext_verbs.len() {
            if seen_ext.contains(&index) {
                continue;
            }
            let entry = &state.active_ext_verbs[index];
            if let Some((id, mut command)) =
                build_item_ext_entry(state, scope, entry, index, submenu)
            {
                command.separator_before = !ordered.is_empty();
                ext_ids.push((index, id));
                if shown_ext < EXT_PAGE_SIZE {
                    shown_ext += 1;
                    ordered.push(command.clone());
                }
                all_ext.push(command);
            }
        }
    }

    if cfg.load_shell_extensions && !drives && !in_recycle {
        if all_ext.len() > EXT_PAGE_SIZE {
            ordered.push(core_command(
                "more_ext",
                "显示更多扩展",
                "▸",
                true,
                CommandSource::Core,
                HitTarget::CtxAction("more_ext"),
            ));
        }
        if !classic {
            ordered.push(core_command(
                "show_more_options",
                "显示更多选项",
                "",
                true,
                CommandSource::Core,
                HitTarget::CtxAction("show_more_options"),
            ));
        }
    }

    dedupe_commands(&mut ordered);
    sanitize_commands(&mut ordered);
    let mut menu = CommandMenu {
        commands: ordered,
        children: Vec::new(),
        fixed_rows,
    };
    match submenu {
        Some(FileCtxSubmenu::Pack) => {
            if let Some(command) = menu.find_by_id("core:zip") {
                menu.children = command.children.clone();
            }
        }
        Some(FileCtxSubmenu::SendTo) => {
            if let Some(command) = menu.find_by_id("core:sendto") {
                menu.children = command.children.clone();
            }
        }
        Some(FileCtxSubmenu::MoreExt) => {
            let start = EXT_PAGE_SIZE.saturating_mul(state.ctx_more_ext_page.saturating_add(1));
            if start < all_ext.len() {
                let end = (start + EXT_PAGE_SIZE).min(all_ext.len());
                menu.children.extend_from_slice(&all_ext[start..end]);
                if end < all_ext.len() {
                    menu.children.push(core_command(
                        "more_ext_next_page",
                        "下一页",
                        "▸",
                        true,
                        CommandSource::Core,
                        HitTarget::CtxAction("more_ext_next_page"),
                    ));
                }
            }
        }
        Some(FileCtxSubmenu::ExtSub(index)) => {
            if let Some(id) = ext_ids
                .iter()
                .find(|(active, _)| *active == index)
                .map(|(_, id)| id.clone())
                && let Some(command) = all_ext.iter().find(|command| command.id == id)
            {
                menu.children = command.children.clone();
            }
        }
        _ => {}
    }
    sanitize_commands(&mut menu.children);
    if std::env::var_os("LUMA_MENU_DIAG").is_some() {
        let has_label = |needles: &[&str]| {
            menu.commands.iter().any(|command| {
                let label = command.label.to_ascii_lowercase();
                needles.iter().any(|needle| {
                    if !needle.is_ascii() {
                        return label.contains(needle);
                    }
                    label.match_indices(needle).any(|(start, _)| {
                        let before = label[..start].chars().next_back();
                        let after = label[start + needle.len()..].chars().next();
                        before.is_none_or(|c| !c.is_ascii_alphabetic())
                            && after.is_none_or(|c| !c.is_ascii_alphabetic())
                    })
                })
            })
        };
        let ext_verbs = all_ext.iter().map(|command| match &command.exec {
            HitTarget::CtxRunShellExt(raw) if raw.starts_with("icom:") => raw
                .split_once('\u{1f}')
                .map(|(_, verb)| verb.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-')).take(48).collect::<String>())
                .unwrap_or_default(),
            _ => String::new(),
        }).collect::<Vec<_>>().join(",");
        tracing::info!(
            target: "luma_files::menu",
            context = if submenu.is_some() { "sub" } else { "main" },
            ext_verbs = %ext_verbs,
            classic,
            extended = target.is_some_and(|t| t.modifiers & 3 == 3),
            modifiers = target.map_or(0, |t| t.modifiers),
            total = menu.commands.len(),
            children = menu.children.len(),
            ext_total = all_ext.len(),
            show_more = menu.commands.iter().any(|command| command.id == "core:show_more_options"),
            more_ext = menu.commands.iter().any(|command| command.id == "core:more_ext"),
            more_next = menu.children.iter().any(|command| command.id == "core:more_ext_next_page"),
            run_admin = menu.commands.iter().any(|command| command.id == "core:run_as_admin"),
            run_user = menu.commands.iter().any(|command| command.id == "core:run_as_user"),
            new_window = menu.commands.iter().any(|command| command.id == "core:new_window"),
            wallpaper = menu.commands.iter().any(|command| command.id == "core:set_wallpaper"),
            print = has_label(&["print", "打印"]),
            rotate = has_label(&["rotate", "旋转"]),
            edit = has_label(&["edit", "编辑"]),
            play = has_label(&["play", "播放"]),
            cast = has_label(&["cast", "投送", "投射"]),
            "menu diag"
        );
    }
    menu
}

fn view_key(style: ViewStyle) -> &'static str {
    match style {
        ViewStyle::ExtraLargeIcons => "extra_large_icons",
        ViewStyle::LargeIcons => "large_icons",
        ViewStyle::MediumIcons => "medium_icons",
        ViewStyle::SmallIcons => "small_icons",
        ViewStyle::List => "list",
        ViewStyle::Details => "details",
        ViewStyle::Tiles => "tiles",
        ViewStyle::Content => "content",
        ViewStyle::Columns => "columns",
    }
}

fn sort_key(field: SortField) -> &'static str {
    match field {
        SortField::Name => "name",
        SortField::Modified => "modified",
        SortField::FileType => "file_type",
        SortField::Size => "size",
        SortField::Tag => "tag",
    }
}

fn group_key(field: GroupByField) -> &'static str {
    match field {
        GroupByField::None => "none",
        GroupByField::Name => "name",
        GroupByField::Modified => "modified",
        GroupByField::FileType => "file_type",
        GroupByField::Size => "size",
        GroupByField::Tag => "tag",
    }
}

pub fn build_background_menu(
    state: &LumaFilesState,
    pane: PaneId,
    submenu: Option<BlankSubmenu>,
) -> CommandMenu {
    let p = state.current_tab().pane(pane);
    let path = p.current_path.clone();
    let computer = path.eq_ignore_ascii_case("shell:ThisPc");
    let recycle = is_recycle_path(&path);
    let archive = is_archive_virtual_path(&path);
    let shell_virtual = path
        .get(..6)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("shell:"));
    let other_shell = shell_virtual && !computer && !recycle;
    let ordinary = !computer
        && !recycle
        && !archive
        && !shell_virtual
        && std::path::Path::new(&path).is_absolute();
    let has_clip = !state.clipboard_paths.is_empty() || state.system_clipboard_has_files;
    let cfg = &state.ctx_menu_cfg;
    let allow_extensions = state.background_supports_extensions(pane);

    let mut core: Vec<MenuCommand> = Vec::new();
    let mut builtin_keys: Vec<(&'static str, bool)> = Vec::new();
    let mut push = |action: &'static str,
                    label: String,
                    hint: &str,
                    separator: bool,
                    enabled: bool| {
        builtin_keys.push((action, separator));
        let mut command = core_command(
            action,
            label,
            hint,
            separator,
            CommandSource::Core,
            HitTarget::BlankAction(action),
        );
        command.enabled = enabled;
        core.push(command);
    };

    push("view", "查看".into(), "▸", false, true);
    push("sort", "排序方式".into(), "▸", false, true);
    push("group_by", "分组依据".into(), "▸", false, true);
    push("refresh", "刷新".into(), "F5", false, true);

    if computer {
        push("paste", "粘贴".into(), "Ctrl+V", true, false);
        if let Some(label) = &state.last_undo_label {
            push("undo", format!("撤销 {label}"), "Ctrl+Z", false, true);
        }
        push("add_network", "添加一个网络位置".into(), "", true, true);
        push("disk_management", "磁盘管理…".into(), "", false, true);
        push("sync_center", "同步中心…".into(), "", false, true);
        push("computer_properties", "属性".into(), "Alt+Enter", true, true);
    } else if recycle {
        push("recycle_properties", "回收站属性…".into(), "", true, true);
    } else if archive || other_shell || !ordinary {
        push("select_all", "全选".into(), "Ctrl+A", true, true);
        push("invert_sel", "反选".into(), "", false, true);
    } else {
        push("new_menu", "新建".into(), "▸", true, true);
        push("paste", "粘贴".into(), "Ctrl+V", false, has_clip);
        push("paste_shortcut", "粘贴快捷方式".into(), "", false, has_clip);
        push("open_terminal", "在终端中打开".into(), "", false, true);
        push("select_all", "全选".into(), "Ctrl+A", true, true);
        push("invert_sel", "反选".into(), "", false, true);
        push("properties", "属性".into(), "Alt+Enter", true, true);
    }

    let view_children: Vec<MenuCommand> = ViewStyle::ALL
        .iter()
        .map(|&style| MenuCommand {
            id: format!("core:view:{}", view_key(style)),
            source: CommandSource::Core,
            label: style.label().to_owned(),
            hint: String::new(),
            enabled: true,
            checked: state.active_view() == style,
            danger: false,
            separator_before: false,
            children: Vec::new(),
            exec: HitTarget::ViewPick(style),
        })
        .collect();
    let sort_children: Vec<MenuCommand> = [
        (SortField::Name, "名称"),
        (SortField::Modified, "修改日期"),
        (SortField::FileType, "类型"),
        (SortField::Size, "大小"),
        (SortField::Tag, "标记"),
    ]
    .into_iter()
    .map(|(field, label)| {
        let hint = if state.sort_field != field {
            ""
        } else if state.sort_asc {
            "↑"
        } else {
            "↓"
        };
        MenuCommand {
            id: format!("core:sort:{}", sort_key(field)),
            source: CommandSource::Core,
            label: label.to_owned(),
            hint: hint.to_owned(),
            enabled: true,
            checked: state.sort_field == field,
            danger: false,
            separator_before: false,
            children: Vec::new(),
            exec: HitTarget::SortPick(field),
        }
    })
    .collect();
    let group_children: Vec<MenuCommand> = GroupByField::ALL
        .iter()
        .map(|&field| MenuCommand {
            id: format!("core:group_by:{}", group_key(field)),
            source: CommandSource::Core,
            label: field.label().to_owned(),
            hint: String::new(),
            enabled: true,
            checked: state.group_by == field,
            danger: false,
            separator_before: false,
            children: Vec::new(),
            exec: HitTarget::GroupByPick(field),
        })
        .collect();
    let new_children: Vec<MenuCommand> = [
        ("文件夹", "folder"),
        ("文本文档 (.txt)", "txt"),
        ("Markdown 文档 (.md)", "md"),
        ("JSON 文件 (.json)", "json"),
        ("快捷方式 (.url)", "url"),
        ("ZIP 压缩包 (.zip)", "zip"),
    ]
    .into_iter()
    .map(|(label, kind)| MenuCommand {
        id: format!("core:new:{kind}"),
        source: CommandSource::Core,
        label: label.to_owned(),
        hint: String::new(),
        enabled: true,
        checked: false,
        danger: false,
        separator_before: false,
        children: Vec::new(),
        exec: HitTarget::NewItem(kind),
    })
    .collect();

    for command in &mut core {
        match command.id.as_str() {
            "core:view" => {
                command.children = view_children.clone();
                command.checked = submenu == Some(BlankSubmenu::View);
            }
            "core:sort" => {
                command.children = sort_children.clone();
                command.checked = submenu == Some(BlankSubmenu::Sort);
            }
            "core:group_by" => {
                command.children = group_children.clone();
                command.checked = submenu == Some(BlankSubmenu::GroupBy);
            }
            "core:new_menu" => {
                command.children = new_children.clone();
                command.checked = submenu == Some(BlankSubmenu::New);
            }
            _ => {}
        }
    }

    let builtin_rows: Vec<(&str, bool)> = builtin_keys.iter().map(|(key, sep)| (*key, *sep)).collect();
    let (order, fixed_rows) = state.arranged_menu(&builtin_rows);
    let mut ordered: Vec<MenuCommand> = Vec::with_capacity(order.len());
    let mut ext_ids: Vec<(usize, String)> = Vec::new();
    let mut seen_ext: HashSet<usize> = HashSet::new();

    for (is_ext, index, separator) in order {
        if is_ext {
            if !allow_extensions || !cfg.load_shell_extensions {
                continue;
            }
            let Some(entry) = state.active_ext_verbs.get(index) else {
                continue;
            };
            seen_ext.insert(index);
            if let Some((id, mut command)) = build_background_ext_entry(state, entry, index, submenu)
            {
                command.separator_before = separator;
                ext_ids.push((index, id));
                ordered.push(command);
            }
        } else if let Some(mut command) = core.get(index).cloned() {
            command.separator_before = separator;
            ordered.push(command);
        }
    }

    if allow_extensions && cfg.load_shell_extensions {
        for index in 0..state.active_ext_verbs.len() {
            if seen_ext.contains(&index) {
                continue;
            }
            let entry = &state.active_ext_verbs[index];
            if let Some((id, mut command)) = build_background_ext_entry(state, entry, index, submenu)
            {
                command.separator_before = !ordered.is_empty();
                ext_ids.push((index, id));
                ordered.push(command);
            }
        }
    }

    dedupe_commands(&mut ordered);
    sanitize_commands(&mut ordered);
    let mut menu = CommandMenu {
        commands: ordered,
        children: Vec::new(),
        fixed_rows,
    };
    match submenu {
        Some(BlankSubmenu::View) => {
            if let Some(command) = menu.find_by_id("core:view") {
                menu.children = command.children.clone();
            }
        }
        Some(BlankSubmenu::Sort) => {
            if let Some(command) = menu.find_by_id("core:sort") {
                menu.children = command.children.clone();
            }
        }
        Some(BlankSubmenu::GroupBy) => {
            if let Some(command) = menu.find_by_id("core:group_by") {
                menu.children = command.children.clone();
            }
        }
        Some(BlankSubmenu::New) => {
            if let Some(command) = menu.find_by_id("core:new_menu") {
                menu.children = command.children.clone();
            }
        }
        Some(BlankSubmenu::Extension(index)) => {
            if let Some(id) = ext_ids
                .iter()
                .find(|(active, _)| *active == index)
                .map(|(_, id)| id.clone())
                && let Some(command) = menu.find_by_id(&id)
            {
                menu.children = command.children.clone();
            }
        }
        None => {}
    }
    sanitize_commands(&mut menu.children);
    menu
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell_ext::{ShellExtScope, ShellExtSubItem};
    use crate::state::FileRow;
    use shell_protocol::menu_policy::MenuPlacement;
    use std::path::PathBuf;

    fn mk_row_named(path: &str, is_dir: bool, size: u64, modified: i64) -> FileRow {
        let name = std::path::Path::new(path)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(path)
            .to_owned();
        FileRow {
            id: name.clone(),
            name,
            full_path: PathBuf::from(path),
            is_dir,
            file_type: if is_dir { "文件夹" } else { "文件" }.to_owned(),
            size_bytes: if is_dir { None } else { Some(size) },
            size_display: format!("{size} B"),
            modified_epoch: modified,
            modified_display: "2026-12-04".to_owned(),
            created_display: "2026-12-01".to_owned(),
            cloud: None,
            cloud_placeholder: false,
            drive_used_ratio: None,
            tag: None,
        }
    }

    #[test]
    fn cloud_options_require_every_real_target_and_ignore_labels() {
        let mut rows = [mk_row_named(r"C:\x.txt",false,1,1),mk_row_named(r"C:\y.txt",false,1,1)];
        let targets = vec![r"C:\x.txt".into(),r"C:\y.txt".into()];
        rows[0].file_type = "文件 · 联机占位".into();
        let options = crate::cloud::options;
        assert_eq!(options(&rows,&targets[..1]),(false,false));
        rows[0].cloud=crate::cloud::classify(0x400400,0x9000001a);
        assert_eq!(options(&rows,&targets[..1]),(true,false));
        assert_eq!(options(&rows,&targets),(false,false));
        rows[1].cloud=rows[0].cloud;
        assert_eq!(options(&rows,&targets),(true,false));
        assert_eq!(options(&rows[..1],&targets),(false,false));
        rows[1].is_dir=true;
        assert_eq!(options(&rows,&targets),(false,false));
    }

    fn ext_entry(id: &str, label: &str, command: &str) -> ShellExtEntry {
        ShellExtEntry {
            placement: MenuPlacement::default(),
            id: id.to_owned(),
            label: label.to_owned(),
            command: command.to_owned(),
            scope: ShellExtScope::File,
            icon_bgra: None,
            sub_items: Vec::new(),
        }
    }

    fn item_state() -> LumaFilesState {
        let mut st = LumaFilesState::new(r"F:\test".into());
        let p = &mut st.current_tab_mut().left;
        p.entries = vec![
            mk_row_named(r"F:\test\a.txt", false, 10, 100),
            mk_row_named(r"F:\test\dir", true, 0, 90),
        ];
        p.selected_paths.insert(r"F:\test\a.txt".into());
        p.primary_selected = Some(r"F:\test\a.txt".into());
        st.ctx_menu_session_id = 7;
        st.ctx_menu_target_path = Some(r"F:\test\a.txt".into());
        st.active_popup = ActivePopup::ContextMenu {
            x: 10,
            y: 20,
            pane: PaneId::Left,
            submenu: None,
        };
        st
    }

    fn ids(menu: &CommandMenu) -> Vec<&str> {
        menu.commands.iter().map(|command| command.id.as_str()).collect()
    }

    #[test]
    fn item_and_background_menus_do_not_mix_commands() {
        let st = item_state();
        let item = build_item_menu(&st, PaneId::Left, None);
        assert!(item.find_by_id("core:open").is_some());
        assert!(item.find_by_id("core:delete").is_some());
        assert!(item.find_by_id("core:view").is_none());
        assert!(item.find_by_id("core:new_menu").is_none());
        assert!(item.find_by_id("core:refresh").is_none());

        let background = build_background_menu(&st, PaneId::Left, None);
        assert!(background.find_by_id("core:view").is_some());
        assert!(background.find_by_id("core:new_menu").is_some());
        assert!(background.find_by_id("core:properties").is_some());
        assert!(background.find_by_id("core:open").is_none());
        assert!(background.find_by_id("core:cut").is_none());
        assert!(background.find_by_id("core:delete").is_none());
    }

    fn marker() -> MenuCommand {
        MenuCommand {
            id: String::new(),
            source: CommandSource::Core,
            label: String::new(),
            hint: String::new(),
            enabled: true,
            checked: false,
            danger: false,
            separator_before: false,
            children: Vec::new(),
            exec: HitTarget::CtxAction("separator"),
        }
    }

    fn command(id: &str, separator_before: bool) -> MenuCommand {
        MenuCommand {
            id: id.to_owned(),
            source: CommandSource::Core,
            label: id.to_owned(),
            hint: String::new(),
            enabled: true,
            checked: false,
            danger: false,
            separator_before,
            children: Vec::new(),
            exec: HitTarget::CtxAction("test"),
        }
    }

    #[test]
    fn sanitize_removes_leading_trailing_and_consecutive_separators() {
        let mut commands = vec![
            marker(),
            command("a", true),
            marker(),
            marker(),
            command("b", false),
            command("c", true),
            marker(),
        ];
        sanitize_commands(&mut commands);
        assert_eq!(ids(&CommandMenu { commands: commands.clone(), ..Default::default() }), ["a", "b", "c"]);
        assert!(!commands[0].separator_before);
        assert!(commands[1].separator_before);
        assert!(!commands[2].separator_before);

        let mut leading = vec![command("only", true), marker()];
        sanitize_commands(&mut leading);
        assert_eq!(leading.len(), 1);
        assert!(!leading[0].separator_before);
    }

    #[test]
    fn same_label_different_exec_kept_and_duplicate_identity_removed() {
        let mut st = item_state();
        st.ctx_menu_cfg.load_shell_extensions = true;
        st.active_ext_verbs = vec![
            ext_entry("a", "同名", "cmd1"),
            ext_entry("b", "同名", "cmd2"),
            ext_entry("c", "同名", "cmd1"),
            ext_entry("a", "另一项", "cmd3"),
        ];
        let menu = build_item_menu(&st, PaneId::Left, None);
        let same: Vec<_> = menu
            .commands
            .iter()
            .filter(|command| command.label == "同名")
            .collect();
        assert_eq!(same.len(), 2);
        assert_ne!(same[0].exec, same[1].exec);
        assert_eq!(same[0].id, "ext:a");
        assert_eq!(same[1].id, "ext:b");
        assert!(menu.find_by_id("ext:c").is_none());
        assert!(menu.commands.iter().all(|command| command.label != "另一项"));
    }

    #[test]
    fn anchors_keep_top_bottom_before_and_after_positions() {
        let mut st = item_state();
        st.ctx_menu_cfg.extension_layout = "system".into();
        let items = vec![
            ShellExtEntry {
                placement: MenuPlacement { anchor: "top".into(), ..Default::default() },
                ..ext_entry("top", "Top", "cmdt")
            },
            ShellExtEntry {
                placement: MenuPlacement { anchor: "bottom".into(), ..Default::default() },
                ..ext_entry("bottom", "Bottom", "cmdb")
            },
            ShellExtEntry {
                placement: MenuPlacement {
                    anchor: "copy".into(),
                    before: true,
                    ..Default::default()
                },
                ..ext_entry("beforecopy", "BeforeCopy", "cmdc")
            },
            ShellExtEntry {
                placement: MenuPlacement {
                    anchor: "cut".into(),
                    after: true,
                    ..Default::default()
                },
                ..ext_entry("aftercut", "AfterCut", "cmdd")
            },
        ];
        st.begin_menu_extensions("file", items);
        let menu = build_item_menu(&st, PaneId::Left, None);
        let pos = |id: &str| {
            menu.commands
                .iter()
                .position(|command| command.id == id)
                .unwrap_or_else(|| panic!("missing {id}: {:?}", ids(&menu)))
        };
        assert_eq!(pos("ext:top"), 0);
        assert_eq!(pos("ext:bottom"), menu.commands.len() - 2);
        assert_eq!(menu.commands.last().map(|command| command.id.as_str()), Some("core:show_more_options"));
        assert_eq!(pos("ext:beforecopy") + 1, pos("core:copy"));
        assert!(menu.commands[pos("ext:beforecopy")].separator_before);
        assert_eq!(pos("ext:aftercut") + 1, pos("core:cut"));
        assert!(menu.commands[pos("ext:aftercut")].separator_before);
    }

    #[test]
    fn disabled_parent_or_switch_blocks_every_child_execution() {
        let mut st = item_state();
        let mut parent = ext_entry("p", "Parent", "icmd");
        parent.sub_items = vec![
            ShellExtSubItem {
                separator_before: false,
                label: "Child".into(),
                command: "cchild".into(),
            },
            ShellExtSubItem {
                separator_before: true,
                label: "Other".into(),
                command: "cother".into(),
            },
        ];
        st.active_ext_verbs = vec![parent];

        st.ctx_menu_cfg.disabled_shell_ext_ids = vec!["menu:file:p".into()];
        let menu = build_item_menu(&st, PaneId::Left, None);
        let parent_cmd = menu.find_by_id("ext:p").expect("disabled parent remains visible");
        assert!(!parent_cmd.enabled);
        assert!(parent_cmd.children.iter().all(|child| !child.enabled));
        assert!(!menu.contains_enabled(&HitTarget::CtxRunShellExt("cchild".into())));
        assert!(!menu.contains_enabled_id("ext:p:cchild"));

        st.ctx_menu_cfg.disabled_shell_ext_ids = vec!["menu:file:p\tchild".into()];
        let menu = build_item_menu(&st, PaneId::Left, Some(FileCtxSubmenu::ExtSub(0)));
        let parent_cmd = menu.find_by_id("ext:p").expect("parent");
        assert!(parent_cmd.enabled);
        assert!(!parent_cmd.children[0].enabled);
        assert!(parent_cmd.children[1].enabled);
        assert!(!menu.contains_enabled(&HitTarget::CtxRunShellExt("cchild".into())));
        assert!(menu.contains_enabled(&HitTarget::CtxRunShellExt("cother".into())));
        assert!(menu.contains_enabled_id("ext:p:cother"));
    }

    #[test]
    fn disabled_preset_commands_are_explicitly_disabled() {
        let mut st = item_state();
        let bg = build_background_menu(&st, PaneId::Left, None);
        let paste = bg.find_by_id("core:paste").expect("paste exists");
        assert!(!paste.enabled);
        st.clipboard_paths.push(PathBuf::from(r"F:\test\a.txt"));
        let bg = build_background_menu(&st, PaneId::Left, None);
        assert!(bg.find_by_id("core:paste").expect("paste exists").enabled);

        st.current_tab_mut().left.current_path = "shell:ThisPc".into();
        let this_pc = build_background_menu(&st, PaneId::Left, None);
        assert!(!this_pc.find_by_id("core:paste").expect("paste exists").enabled);
    }

    #[test]
    fn pack_menu_resolves_format_commands() {
        let st = item_state();
        let menu = build_item_menu(&st, PaneId::Left, FileCtxSubmenu::hover("pack_menu", None));
        assert_eq!(menu.children.len(), 5);
        assert_eq!(menu.children[0].exec, HitTarget::CtxAction("zip"));
        assert_eq!(menu.children[1].exec, HitTarget::CtxAction("tar_create"));
    }

    #[test]
    fn system_drive_tools_require_single_root() {
        let mut st = item_state();
        for count in 0..=2 {
            let p = &mut st.current_tab_mut().left;
            if count > 0 {
                p.selected_paths = [r"C:\", r"D:\"].into_iter().take(count).map(String::from).collect();
                p.primary_selected = Some(r"C:\".into());
                st.ctx_menu_target_path = Some(r"C:\".into());
            }
            let menu = build_item_menu(&st, PaneId::Left, None);
            for key in ["core:drive_properties", "core:bitlocker", "core:optimize"] {
                assert_eq!(menu.find_by_id(key).is_some(), count == 1, "{key}");
            }
        }
    }

    #[test]
    fn container_menus_only_offer_applicable_commands() {
        let mut st = item_state();
        st.current_tab_mut().left.current_path = "shell:ThisPc".into();
        st.active_ext_verbs = vec![ext_entry("bgonly", "BgOnly", "cmd-bg")];
        let this_pc = build_background_menu(&st, PaneId::Left, None);
        assert!(this_pc.find_by_id("core:view").is_some());
        assert!(this_pc.find_by_id("core:new_menu").is_none());
        assert!(this_pc.find_by_id("core:open_terminal").is_none());
        assert!(this_pc.find_by_id("ext:bgonly").is_none());
        assert!(this_pc.find_by_id("core:add_network").is_some());
        assert!(this_pc.find_by_id("core:computer_properties").is_some());

        st.current_tab_mut().left.current_path = "shell:RecycleBinFolder".into();
        let recycle = build_background_menu(&st, PaneId::Left, None);
        assert_eq!(
            ids(&recycle),
            ["core:view", "core:sort", "core:group_by", "core:refresh", "core:recycle_properties"]
        );

        st.current_tab_mut().left.current_path = r"archive://C:\x.zip!/".into();
        let archive = build_background_menu(&st, PaneId::Left, None);
        assert!(archive.find_by_id("core:view").is_some());
        assert!(archive.find_by_id("core:refresh").is_some());
        assert!(archive.find_by_id("core:new_menu").is_none());
        assert!(archive.find_by_id("core:paste").is_none());
        assert!(archive.find_by_id("core:open_terminal").is_none());
        assert!(archive.find_by_id("core:properties").is_none());
        assert!(archive.find_by_id("ext:bgonly").is_none());
    }

    #[test]
    fn background_submenu_uses_stable_ids_and_checked_state() {
        let mut st = item_state();
        st.default_view = ViewStyle::Details;
        st.sort_field = SortField::Size;
        st.sort_asc = false;
        st.group_by = GroupByField::FileType;
        let menu = build_background_menu(&st, PaneId::Left, Some(BlankSubmenu::Sort));
        assert!(menu.commands.iter().all(|command| command.id != "core:sort:size"));
        let size = menu
            .children
            .iter()
            .find(|command| command.id == "core:sort:size")
            .expect("size sort child");
        assert!(size.checked);
        assert_eq!(size.hint, "↓");
        let view = build_background_menu(&st, PaneId::Left, Some(BlankSubmenu::View));
        let details = view
            .children
            .iter()
            .find(|command| command.id == "core:view:details")
            .expect("details child");
        assert!(details.checked);
        let grouped = build_background_menu(&st, PaneId::Left, Some(BlankSubmenu::GroupBy));
        assert!(grouped
            .children
            .iter()
            .find(|command| command.id == "core:group_by:file_type")
            .is_some_and(|command| command.checked));
    }

    #[test]
    fn target_snapshot_rejects_stale_state_and_changed_files() {
        let mut st = item_state();
        let pane = PaneId::Left;
        st.ctx_menu_session_id = 11;
        let target = st.capture_menu_target(pane, false, 0).expect("snapshot");
        assert_eq!(target.session, 11);
        assert!(target.matches_state(&st));

        // 会话、标签页、窗格、请求代次任一变化都使快照过期。
        st.ctx_menu_session_id = 12;
        assert!(!target.matches_state(&st));
        st.ctx_menu_session_id = 11;
        assert!(target.matches_state(&st));
        st.closing_ctx_menu = true;
        assert!(!target.matches_state(&st));
        st.closing_ctx_menu = false;
        st.active_popup = ActivePopup::BlankContextMenu { x: 0, y: 0, pane, submenu: None };
        assert!(!target.matches_state(&st));
        st.active_popup = ActivePopup::ContextMenu { x: 10, y: 20, pane, submenu: None };
        assert!(target.matches_state(&st));

        // 选中集合变化后快照不再匹配。
        st.current_tab_mut().left.selected_paths.insert(r"F:\test\dir".into());
        assert!(!target.matches_state(&st));
        st.current_tab_mut().left.selected_paths.remove(r"F:\test\dir");
        assert!(target.matches_state(&st));

        // 磁盘上的大小或时间戳变化后执行前校验必须失败。
        let root = std::env::temp_dir().join(format!(
            "luma-menu-target-{}-{}", std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos()
        ));
        let file = root.join("a.txt");
        std::fs::create_dir_all(&root).expect("temp dir");
        std::fs::write(&file, b"alpha one").expect("write fixture");
        let meta = std::fs::metadata(&file).expect("meta");
        let modified = meta.modified().expect("modified")
            .duration_since(std::time::UNIX_EPOCH).expect("epoch").as_secs() as i64;
        let mut st = LumaFilesState::new(root.to_string_lossy().into_owned());
        let path = file.to_string_lossy().into_owned();
        let p = &mut st.current_tab_mut().left;
        p.entries = vec![mk_row_named(&path, false, meta.len(), modified)];
        p.selected_paths.insert(path.clone());
        p.primary_selected = Some(path.clone());
        st.ctx_menu_session_id = 3;
        st.active_popup = ActivePopup::ContextMenu { x: 1, y: 2, pane, submenu: None };
        let target = st.capture_menu_target(pane, false, 0).expect("disk snapshot");
        assert!(target.files_match_disk());
        std::fs::write(&file, b"changed content").expect("rewrite");
        assert!(!target.files_match_disk());
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn recycle_item_ignores_displayed_deletion_time_in_disk_check() {
        let root = std::env::temp_dir().join(format!(
            "luma-menu-recycle-{}-{}", std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos()
        ));
        let sb = root.join("$Recycle.Bin").join("S-1-5-21-test");
        std::fs::create_dir_all(&sb).expect("recycle dir");
        let file = sb.join("$Rabcde.txt");
        std::fs::write(&file, b"bin sample").expect("write fixture");
        let path = file.to_string_lossy().into_owned();
        let mut st = LumaFilesState::new("shell:RecycleBinFolder".into());
        let pane = PaneId::Left;
        let p = &mut st.current_tab_mut().left;
        p.current_path = "shell:RecycleBinFolder".into();
        p.entries = vec![mk_row_named(&path, false, 10, 1)];
        p.selected_paths.insert(path.clone());
        p.primary_selected = Some(path.clone());
        st.ctx_menu_session_id = 3;
        st.active_popup = ActivePopup::ContextMenu { x: 1, y: 2, pane, submenu: None };
        let target = st.capture_menu_target(pane, false, 0).expect("recycle snapshot");
        assert!(target.files_match_disk());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn show_more_options_only_in_modern_menu() {
        let mut st = item_state();
        let modern = build_item_menu(&st, PaneId::Left, None);
        assert!(modern.find_by_id("core:show_more_options").is_some());
        let target = st.capture_menu_target(PaneId::Left, false, 2).expect("classic target");
        assert_eq!(target.modifiers, 2);
        let classic = build_item_menu(&st, PaneId::Left, None);
        assert!(classic.find_by_id("core:show_more_options").is_none());
        st.ctx_menu_target.as_mut().unwrap().modifiers = 3;
        let shift_classic = build_item_menu(&st, PaneId::Left, None);
        assert!(shift_classic.find_by_id("core:show_more_options").is_none());
    }

    #[test]
    fn classic_menu_still_pages_when_extensions_exceed_limit() {
        let mut st = item_state();
        st.ctx_menu_cfg.load_shell_extensions = true;
        st.active_ext_verbs = (0..30)
            .map(|i| ext_entry(&format!("c{i}"), &format!("Ext{i}"), &format!("cmdc{i}")))
            .collect();
        st.capture_menu_target(PaneId::Left, false, 2).expect("classic target");
        let menu = build_item_menu(&st, PaneId::Left, None);
        assert!(menu.find_by_id("core:more_ext").is_some());
        assert!(menu.find_by_id("core:show_more_options").is_none());
    }

    #[test]
    fn more_extensions_pages_and_keeps_remaining_entries_reachable() {
        let mut st = item_state();
        st.ctx_menu_cfg.load_shell_extensions = true;
        st.active_ext_verbs = (0..55)
            .map(|i| ext_entry(&format!("e{i}"), &format!("Ext{i}"), &format!("cmd{i}")))
            .collect();
        let main = build_item_menu(&st, PaneId::Left, None);
        let shown = main.commands.iter().filter(|c| c.id.starts_with("ext:")).count();
        assert_eq!(shown, EXT_PAGE_SIZE);
        assert!(main.find_by_id("core:more_ext").is_some());
        assert!(main.find_by_id("core:show_more_options").is_some());
        st.ctx_more_ext_page = 0;
        let page0 = build_item_menu(&st, PaneId::Left, Some(FileCtxSubmenu::MoreExt));
        assert_eq!(page0.children.len(), EXT_PAGE_SIZE + 1);
        assert_eq!(page0.children[0].id, format!("ext:e{EXT_PAGE_SIZE}"));
        assert_eq!(page0.children.last().unwrap().id, "core:more_ext_next_page");
        st.ctx_more_ext_page = 1;
        let page1 = build_item_menu(&st, PaneId::Left, Some(FileCtxSubmenu::MoreExt));
        assert_eq!(page1.children.len(), 55 - EXT_PAGE_SIZE * 2);
        assert!(page1.children.iter().all(|c| c.id != "core:more_ext_next_page"));
    }

    #[test]
    fn shortcut_launchers_offer_admin_and_other_user_only_with_shift() {
        let mut st = item_state();
        let lnk = r"F:\test\app.lnk";
        let p = &mut st.current_tab_mut().left;
        p.entries = vec![mk_row_named(lnk, false, 10, 100)];
        p.selected_paths.clear();
        p.selected_paths.insert(lnk.into());
        p.primary_selected = Some(lnk.into());
        let menu = build_item_menu(&st, PaneId::Left, None);
        assert!(menu.find_by_id("core:run_as_admin").is_some());
        assert!(menu.find_by_id("core:run_as_user").is_none());
        st.capture_menu_target(PaneId::Left, false, 3).expect("shift target");
        let shifted = build_item_menu(&st, PaneId::Left, None);
        assert!(shifted.find_by_id("core:run_as_admin").is_some());
        assert!(shifted.find_by_id("core:run_as_user").is_some());
        assert!(shifted.find_by_id("core:show_more_options").is_none());
    }

    #[test]
    fn search_location_needs_one_search_result() {
        let mut st = item_state();
        let has = |st: &LumaFilesState| build_item_menu(st, PaneId::Left, None)
            .find_by_id("core:search_location").is_some();
        assert!(!has(&st));
        let p = &mut st.current_tab_mut().left;
        p.search_active = true;
        p.selected_paths.clear();
        p.selected_paths.insert(r"F:\test\doc.pdf".into());
        p.primary_selected = Some(r"F:\test\doc.pdf".into());
        assert!(has(&st));
        st.current_tab_mut().left.selected_paths.insert(r"F:\test\more.pdf".into());
        assert!(!has(&st));
    }

    #[test]
    fn directory_menu_offers_terminal_and_new_window() {
        let mut st = item_state();
        let dir = r"F:\test\dir";
        let p = &mut st.current_tab_mut().left;
        p.selected_paths.clear();
        p.selected_paths.insert(dir.into());
        p.primary_selected = Some(dir.into());
        st.ctx_menu_primary_is_dir = true;
        let menu = build_item_menu(&st, PaneId::Left, None);
        assert!(menu.find_by_id("core:open_in_terminal").is_some());
        assert!(menu.find_by_id("core:new_window").is_some());
        assert!(menu.find_by_id("core:set_wallpaper").is_none());
    }
}

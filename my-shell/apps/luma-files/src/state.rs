#![allow(dead_code)]
use crate::config::ContextMenuConfig;
use crate::shell_ext::{ShellExtCatalog, ShellExtEntry};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

/// Formats byte counts with adaptive human-readable units (B / KB / MB / GB / TB).
pub fn format_bytes_adaptive(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    const TB: f64 = GB * 1024.0;
    let b = bytes as f64;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if b < MB {
        format!("{:.1} KB", b / KB)
    } else if b < GB {
        format!("{:.2} MB", b / MB)
    } else if b < TB {
        format!("{:.2} GB", b / GB)
    } else {
        format!("{:.2} TB", b / TB)
    }
}

/// Normalizes Windows paths for consistent comparison across sidebar drives, tags, and selection.
pub fn normalize_path_key(raw: &str) -> String {
    let trimmed = raw.trim().replace('/', "\\");
    let lower = trimmed.to_ascii_lowercase();
    let stripped = lower.trim_end_matches('\\');
    if stripped.is_empty() {
        lower
    } else {
        stripped.to_string()
    }
}

/// All 8 Windows 11 native display styles + macOS Finder Miller Columns.
/// Windows Explorer FolderType templates (mirrors HKLM\...\Explorer\FolderTypes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderTemplate {
    Generic,
    Downloads,
    Documents,
    Pictures,
    Music,
    Videos,
    RecycleBin,
}

impl FolderTemplate {
    pub fn default_view_style(self) -> ViewStyle {
        match self {
            Self::Pictures | Self::Videos => ViewStyle::LargeIcons,
            Self::Generic | Self::Downloads | Self::Documents | Self::Music | Self::RecycleBin => {
                ViewStyle::Details
            }
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Generic => "常规项目",
            Self::Downloads => "下载（按日期分组）",
            Self::Documents => "文档",
            Self::Pictures => "图片",
            Self::Music => "音乐",
            Self::Videos => "视频",
            Self::RecycleBin => "回收站",
        }
    }
}

/// Detects the Windows FolderType template from known folder path or file-type sniffing.
pub fn detect_folder_template(path: &str, entries: &[FileRow]) -> FolderTemplate {
    let low = path.trim_end_matches(['\\', '/']).to_ascii_lowercase();
    if low == "shell:recyclebinfolder" {
        return FolderTemplate::RecycleBin;
    }
    if low.ends_with("\\downloads") || low.ends_with("/downloads") || low.ends_with("\\下载") {
        return FolderTemplate::Downloads;
    }
    if low.ends_with("\\music") || low.ends_with("/music") || low.ends_with("\\音乐") {
        return FolderTemplate::Music;
    }
    if low.ends_with("\\pictures") || low.ends_with("/pictures") || low.ends_with("\\图片") || low.ends_with("\\screenshots") {
        return FolderTemplate::Pictures;
    }
    if low.ends_with("\\videos") || low.ends_with("/videos") || low.ends_with("\\视频") {
        return FolderTemplate::Videos;
    }
    if low.ends_with("\\documents") || low.ends_with("/documents") || low.ends_with("\\文档") {
        return FolderTemplate::Documents;
    }
    if low.starts_with("shell:") {
        return FolderTemplate::Generic;
    }

    let mut total_files = 0usize;
    let mut img = 0usize;
    let mut vid = 0usize;
    let mut mus = 0usize;
    let mut doc = 0usize;
    for r in entries {
        if r.is_dir {
            continue;
        }
        total_files += 1;
        let ext = r
            .full_path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "heic" | "svg" | "ico") {
            img += 1;
        } else if matches!(ext.as_str(), "mp4" | "mkv" | "mov" | "avi" | "wmv" | "webm" | "flv" | "m4v") {
            vid += 1;
        } else if matches!(ext.as_str(), "mp3" | "flac" | "wav" | "m4a" | "ogg" | "aac" | "wma" | "opus") {
            mus += 1;
        } else if matches!(ext.as_str(), "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "txt" | "md" | "rtf") {
            doc += 1;
        }
    }
    if total_files >= 3 {
        if mus * 2 >= total_files {
            return FolderTemplate::Music;
        }
        if vid * 2 >= total_files {
            return FolderTemplate::Videos;
        }
        if img * 2 >= total_files || (img + vid) * 2 >= total_files {
            return FolderTemplate::Pictures;
        }
        if doc * 2 >= total_files {
            return FolderTemplate::Documents;
        }
    }
    FolderTemplate::Generic
}

/// Computes Windows Explorer Downloads-style relative date group label.
pub fn date_group_bucket(modified_epoch: i64, now_epoch: i64) -> &'static str {
    if modified_epoch <= 0 || now_epoch <= 0 {
        return "更早";
    }
    let delta = now_epoch.saturating_sub(modified_epoch);
    if delta < 86_400 {
        "今天"
    } else if delta < 2 * 86_400 {
        "昨天"
    } else if delta < 7 * 86_400 {
        "本周早些时候"
    } else if delta < 14 * 86_400 {
        "上周"
    } else if delta < 30 * 86_400 {
        "本月早些时候"
    } else if delta < 365 * 86_400 {
        "今年早些时候"
    } else {
        "很久以前"
    }
}

/// Extracts artist hints from common `"Artist - Title.mp3"` filenames for Music template columns.
pub fn parse_music_artist_hint(name: &str) -> String {
    let stem = name.rsplit_once('.').map(|(s, _)| s).unwrap_or(name);
    if let Some((artist, _)) = stem.split_once(" - ") {
        let a = artist.trim();
        if !a.is_empty() {
            return a.to_string();
        }
    }
    "—".to_string()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ViewStyle {
    ExtraLargeIcons,
    LargeIcons,
    MediumIcons,
    SmallIcons,
    List,
    Details,
    Tiles,
    Content,
    Columns,
}

impl ViewStyle {
    pub fn step_zoom(self, zoom_in: bool) -> Self {
        const ORDER: [ViewStyle; 6] = [
            ViewStyle::Details,
            ViewStyle::List,
            ViewStyle::SmallIcons,
            ViewStyle::MediumIcons,
            ViewStyle::LargeIcons,
            ViewStyle::ExtraLargeIcons,
        ];
        let idx = ORDER.iter().position(|&v| v == self).unwrap_or(0);
        let next = if zoom_in {
            (idx + 1).min(ORDER.len() - 1)
        } else {
            idx.saturating_sub(1)
        };
        ORDER[next]
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::ExtraLargeIcons => "超大图标",
            Self::LargeIcons => "大图标",
            Self::MediumIcons => "中图标",
            Self::SmallIcons => "小图标",
            Self::List => "列表",
            Self::Details => "详细信息",
            Self::Tiles => "平铺",
            Self::Content => "内容",
            Self::Columns => "分栏",
        }
    }

    pub const ALL: [ViewStyle; 9] = [
        Self::ExtraLargeIcons,
        Self::LargeIcons,
        Self::MediumIcons,
        Self::SmallIcons,
        Self::List,
        Self::Details,
        Self::Tiles,
        Self::Content,
        Self::Columns,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SortField {
    Name,
    Modified,
    FileType,
    Size,
    Tag,
}

impl SortField {
    pub fn label(self) -> &'static str {
        match self {
            Self::Name => "名称",
            Self::Modified => "日期",
            Self::FileType => "类型",
            Self::Size => "大小",
            Self::Tag => "标记",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct VisibleColumns {
    pub modified: bool,
    pub file_type: bool,
    pub size: bool,
    pub tag: bool,
    pub created: bool,
    pub extension: bool,
}

impl Default for VisibleColumns {
    fn default() -> Self {
        Self {
            modified: true,
            file_type: true,
            size: true,
            tag: true,
            created: true,
            extension: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DetailsColKind {
    Name,
    Modified,
    Created,
    FileType,
    Extension,
    Size,
    Tag,
}

/// User-resizable Details-view column widths (persisted atomically in `luma-files-config.json`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DetailsColumnWidths {
    pub name: Option<f32>,
    pub modified: f32,
    pub created: f32,
    pub file_type: f32,
    pub extension: f32,
    pub size: f32,
    pub tag: f32,
}

impl Default for DetailsColumnWidths {
    fn default() -> Self {
        Self {
            name: None,
            modified: 118.0,
            created: 118.0,
            file_type: 86.0,
            extension: 64.0,
            size: 74.0,
            tag: 58.0,
        }
    }
}

impl DetailsColumnWidths {
    pub fn set_clamped(&mut self, col: DetailsColKind, width: f32) {
        let w = width.round();
        match col {
            DetailsColKind::Name => self.name = Some(w.clamp(100.0, 900.0)),
            DetailsColKind::Modified => self.modified = w.clamp(60.0, 420.0),
            DetailsColKind::Created => self.created = w.clamp(60.0, 420.0),
            DetailsColKind::FileType => self.file_type = w.clamp(48.0, 360.0),
            DetailsColKind::Extension => self.extension = w.clamp(44.0, 220.0),
            DetailsColKind::Size => self.size = w.clamp(50.0, 260.0),
            DetailsColKind::Tag => self.tag = w.clamp(44.0, 240.0),
        }
    }

    pub fn reset_col(&mut self, col: DetailsColKind) {
        let def = Self::default();
        match col {
            DetailsColKind::Name => self.name = def.name,
            DetailsColKind::Modified => self.modified = def.modified,
            DetailsColKind::Created => self.created = def.created,
            DetailsColKind::FileType => self.file_type = def.file_type,
            DetailsColKind::Extension => self.extension = def.extension,
            DetailsColKind::Size => self.size = def.size,
            DetailsColKind::Tag => self.tag = def.tag,
        }
    }
}

/// 3-tier motion & animation intensity (`关闭 / 弱 / 全部`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum MotionLevel {
    Off,
    Reduced,
    #[default]
    Full,
}

impl MotionLevel {
    pub const ALL: [MotionLevel; 3] = [Self::Off, Self::Reduced, Self::Full];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Off => "关闭",
            Self::Reduced => "弱",
            Self::Full => "全部",
        }
    }

    /// Exponential smoothing factor per 8ms (~120Hz) frame for Flutter-style inertial scroll.
    pub const fn scroll_lerp_alpha(self) -> f32 {
        match self {
            Self::Off => 1.0,
            Self::Reduced => 0.42,
            Self::Full => 0.22,
        }
    }
}

/// Advances a scalar scroll position toward `target` by one 8ms frame.
/// Returns `(next_value, still_animating)`.
pub fn step_inertial_scroll(current: f32, target: f32, level: MotionLevel) -> (f32, bool) {
    if level == MotionLevel::Off || (target - current).abs() <= 0.45 {
        return (target, false);
    }
    let next = current + (target - current) * level.scroll_lerp_alpha();
    if (target - next).abs() <= 0.45 {
        (target, false)
    } else {
        (next, true)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum GroupByField {
    #[default]
    None,
    Name,
    Modified,
    FileType,
    Size,
    Tag,
}

impl GroupByField {
    pub const ALL: [GroupByField; 6] = [
        Self::None,
        Self::Name,
        Self::Modified,
        Self::FileType,
        Self::Size,
        Self::Tag,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "无",
            Self::Name => "名称",
            Self::Modified => "修改日期",
            Self::FileType => "类型",
            Self::Size => "大小",
            Self::Tag => "标记",
        }
    }
}

/// Computes `(group_sort_rank, display_label)` for Windows Explorer-style Details grouping.
pub fn compute_group_bucket(
    row: &FileRow,
    group_by: GroupByField,
    now_epoch: i64,
    tag: Option<FileTag>,
) -> (i32, String) {
    match group_by {
        GroupByField::None => (0, String::new()),
        GroupByField::Name => {
            let first = row.name.chars().next().unwrap_or(' ');
            let up = first.to_ascii_uppercase();
            if up.is_ascii_digit() {
                (0, "0 - 9".to_string())
            } else if ('A'..='H').contains(&up) {
                (1, "A - H".to_string())
            } else if ('I'..='P').contains(&up) {
                (2, "I - P".to_string())
            } else if ('Q'..='Z').contains(&up) {
                (3, "Q - Z".to_string())
            } else {
                (4, "中文及其他".to_string())
            }
        }
        GroupByField::Modified => {
            let lbl = date_group_bucket(row.modified_epoch, now_epoch);
            let rank = match lbl {
                "今天" => 0,
                "昨天" => 1,
                "本周早些时候" => 2,
                "上周" => 3,
                "本月早些时候" => 4,
                "今年早些时候" => 5,
                "很久以前" => 6,
                _ => 7,
            };
            (rank, lbl.to_string())
        }
        GroupByField::FileType => {
            if row.is_dir {
                (0, "文件夹".to_string())
            } else {
                let ft = row.file_type.trim();
                (1, if ft.is_empty() { "文件".to_string() } else { ft.to_string() })
            }
        }
        GroupByField::Size => {
            if row.is_dir {
                (0, "文件夹".to_string())
            } else {
                let sz = row.size_bytes.unwrap_or(0);
                if sz == 0 {
                    (1, "空 (0 KB)".to_string())
                } else if sz <= 16 * 1024 {
                    (2, "极小 (0 - 16 KB)".to_string())
                } else if sz <= 1024 * 1024 {
                    (3, "小 (16 KB - 1 MB)".to_string())
                } else if sz <= 128 * 1024 * 1024 {
                    (4, "中 (1 - 128 MB)".to_string())
                } else if sz <= 1024 * 1024 * 1024 {
                    (5, "大 (128 MB - 1 GB)".to_string())
                } else {
                    (6, "极大 (> 1 GB)".to_string())
                }
            }
        }
        GroupByField::Tag => match tag {
            Some(FileTag::Red) => (0, FileTag::Red.label().to_string()),
            Some(FileTag::Amber) => (1, FileTag::Amber.label().to_string()),
            Some(FileTag::Emerald) => (2, FileTag::Emerald.label().to_string()),
            Some(FileTag::Sky) => (3, FileTag::Sky.label().to_string()),
            None => (99, "未标记".to_string()),
        },
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FileTag {
    Red,
    Amber,
    Emerald,
    Sky,
}

impl FileTag {
    pub fn label(self) -> &'static str {
        match self {
            Self::Red => "核心源码",
            Self::Amber => "待验收",
            Self::Emerald => "已定稿",
            Self::Sky => "设计资产",
        }
    }

    pub fn color_rgb(self) -> (f32, f32, f32) {
        match self {
            Self::Red => (0.98, 0.44, 0.52),
            Self::Amber => (0.98, 0.75, 0.14),
            Self::Emerald => (0.20, 0.83, 0.60),
            Self::Sky => (0.22, 0.74, 0.97),
        }
    }

    pub const ALL: [FileTag; 4] = [Self::Red, Self::Amber, Self::Emerald, Self::Sky];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SidebarGroup {
    QuickAccess,
    ThisPc,
    Tags,
}


/// Real editable text input with caret, selection anchor, and full Ctrl+A/C/X/V + Shift+Arrow editing.
#[derive(Debug, Clone, Default)]
pub struct TextInputState {
    pub text: String,
    pub caret: usize,  // char index
    pub anchor: usize, // char index (== caret when no selection)
}

impl TextInputState {
    pub fn set_all(&mut self, value: impl Into<String>, select_all: bool) {
        self.text = value.into();
        let len = self.char_len();
        self.caret = len;
        self.anchor = if select_all { 0 } else { len };
    }

    /// Selects only the filename stem (excluding `.ext`) for files, matching Windows Explorer F2 rename.
    pub fn set_rename_target(&mut self, name: impl Into<String>, is_dir: bool) {
        self.text = name.into();
        let len = self.char_len();
        let end = if !is_dir {
            if let Some(dot_byte) = self.text.rfind('.') {
                let dot_char = self.text[..dot_byte].chars().count();
                if dot_char > 0 { dot_char } else { len }
            } else {
                len
            }
        } else {
            len
        };
        self.anchor = 0;
        self.caret = end;
    }

    pub fn char_len(&self) -> usize {
        self.text.chars().count()
    }

    fn byte_idx(&self, char_idx: usize) -> usize {
        self.text
            .char_indices()
            .nth(char_idx)
            .map(|(i, _)| i)
            .unwrap_or(self.text.len())
    }

    pub fn selection_range(&self) -> Option<(usize, usize)> {
        if self.caret == self.anchor {
            None
        } else {
            Some((self.caret.min(self.anchor), self.caret.max(self.anchor)))
        }
    }

    pub fn selected_text(&self) -> Option<String> {
        let (a, b) = self.selection_range()?;
        let ba = self.byte_idx(a);
        let bb = self.byte_idx(b);
        Some(self.text[ba..bb].to_string())
    }

    pub fn select_all(&mut self) {
        self.anchor = 0;
        self.caret = self.char_len();
    }

    pub fn delete_selection(&mut self) -> bool {
        if let Some((a, b)) = self.selection_range() {
            let ba = self.byte_idx(a);
            let bb = self.byte_idx(b);
            self.text.replace_range(ba..bb, "");
            self.caret = a;
            self.anchor = a;
            true
        } else {
            false
        }
    }

    pub fn insert_str(&mut self, s: &str) {
        self.delete_selection();
        let clean: String = s.chars().filter(|c| !c.is_control()).collect();
        if clean.is_empty() {
            return;
        }
        let b = self.byte_idx(self.caret);
        self.text.insert_str(b, &clean);
        self.caret += clean.chars().count();
        self.anchor = self.caret;
    }

    pub fn backspace(&mut self) {
        if self.delete_selection() {
            return;
        }
        if self.caret > 0 {
            let prev = self.caret - 1;
            let ba = self.byte_idx(prev);
            let bb = self.byte_idx(self.caret);
            self.text.replace_range(ba..bb, "");
            self.caret = prev;
            self.anchor = prev;
        }
    }

    pub fn delete_forward(&mut self) {
        if self.delete_selection() {
            return;
        }
        let len = self.char_len();
        if self.caret < len {
            let ba = self.byte_idx(self.caret);
            let bb = self.byte_idx(self.caret + 1);
            self.text.replace_range(ba..bb, "");
            self.anchor = self.caret;
        }
    }

    pub fn move_left(&mut self, shift: bool) {
        if !shift && let Some((a, _)) = self.selection_range() {
            self.caret = a;
            self.anchor = a;
            return;
        }
        if self.caret > 0 {
            self.caret -= 1;
        }
        if !shift {
            self.anchor = self.caret;
        }
    }

    pub fn move_right(&mut self, shift: bool) {
        if !shift && let Some((_, b)) = self.selection_range() {
            self.caret = b;
            self.anchor = b;
            return;
        }
        let len = self.char_len();
        if self.caret < len {
            self.caret += 1;
        }
        if !shift {
            self.anchor = self.caret;
        }
    }

    pub fn move_home(&mut self, shift: bool) {
        self.caret = 0;
        if !shift {
            self.anchor = 0;
        }
    }

    pub fn move_end(&mut self, shift: bool) {
        self.caret = self.char_len();
        if !shift {
            self.anchor = self.caret;
        }
    }

    pub fn char_index_for_x(&self, rel_x: f32) -> usize {
        if rel_x <= 0.0 {
            return 0;
        }
        let mut acc = 0.0f32;
        for (idx, ch) in self.text.chars().enumerate() {
            let cw = if ch.is_ascii() { 7.2 } else { 12.5 };
            if rel_x < acc + cw * 0.5 {
                return idx;
            }
            acc += cw;
        }
        self.char_len()
    }

    pub fn set_caret_from_x(&mut self, rel_x: f32, extend_selection: bool) {
        let idx = self.char_index_for_x(rel_x);
        self.caret = idx;
        if !extend_selection {
            self.anchor = idx;
        }
    }

    pub fn display_parts(&self) -> (String, String, String) {
        let (a, b) = self.selection_range().unwrap_or((self.caret, self.caret));
        let ba = self.byte_idx(a);
        let bb = self.byte_idx(b);
        (
            self.text[..ba].to_string(),
            self.text[ba..bb].to_string(),
            self.text[bb..].to_string(),
        )
    }
}

/// Splits a Windows path into clean clickable breadcrumb segments: `(label, full_target_path)`.
pub fn path_breadcrumbs(raw: &str) -> Vec<(String, String)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "shell:ThisPc" {
        return vec![("此电脑".to_string(), "shell:ThisPc".to_string())];
    }
    if trimmed == "shell:RecycleBin" {
        return vec![("回收站".to_string(), "shell:RecycleBin".to_string())];
    }
    let normalized = trimmed.replace('/', "\\");
    let mut out = Vec::new();
    let mut acc = String::new();
    for (idx, part) in normalized.split('\\').filter(|s| !s.is_empty()).enumerate() {
        if idx == 0 && part.ends_with(':') {
            acc = format!("{part}\\");
            out.push((part.to_string(), acc.clone()));
        } else {
            if !acc.is_empty() && !acc.ends_with('\\') {
                acc.push('\\');
            }
            acc.push_str(part);
            out.push((part.to_string(), acc.clone()));
        }
    }
    if out.is_empty() {
        out.push((trimmed.to_string(), trimmed.to_string()));
    }
    out
}

#[derive(Debug, Clone)]
pub struct DragVisualState {
    pub sources: Vec<PathBuf>,
    pub source_pane: PaneId,
    pub cur_x: f32,
    pub cur_y: f32,
    pub is_copy: bool,
    pub target_label: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputFocus {
    None,
    AddressBar,
    SearchBox,
    InlineRename,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PaneId {
    Left,
    Right,
}

impl PaneId {
    pub fn other(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }
}

#[derive(Debug, Clone)]
pub struct FileRow {
    pub id: String,
    pub name: String,
    pub full_path: PathBuf,
    pub is_dir: bool,
    pub file_type: String,
    pub size_bytes: Option<u64>,
    pub size_display: String,
    pub modified_epoch: i64,
    pub modified_display: String,
    pub created_display: String,
    pub cloud_placeholder: bool,
    pub tag: Option<FileTag>,
    pub drive_used_ratio: Option<f32>,
}

#[derive(Debug, Clone)]
pub struct SidebarPlace {
    pub label: String,
    pub path: String,
    pub is_drive: bool,
    pub free_hint: String,
    pub used_ratio: f32,
}

#[derive(Debug, Clone)]
pub struct PaneState {
    pub current_path: String,
    pub history_back: Vec<String>,
    pub history_forward: Vec<String>,
    pub entries: Vec<FileRow>,
    pub selected_paths: HashSet<String>,
    pub primary_selected: Option<String>,
    pub selection_anchor: Option<usize>,
    pub scroll_y: f32,
    pub scroll_target_y: f32,
    pub max_scroll: f32,
    pub loading: bool,
    pub error_message: Option<String>,
    pub active_template: FolderTemplate,
    pub search_active: bool,
    pub search_query: String,
    pub search_current_dir_only: bool,
    pub active_request_id: u64,
}

impl PaneState {
    pub fn new(initial_path: impl Into<String>) -> Self {
        Self {
            current_path: initial_path.into(),
            history_back: Vec::new(),
            history_forward: Vec::new(),
            entries: Vec::new(),
            selected_paths: HashSet::new(),
            primary_selected: None,
            selection_anchor: None,
            scroll_y: 0.0,
            scroll_target_y: 0.0,
            max_scroll: 0.0,
            loading: false,
            error_message: None,
            active_template: FolderTemplate::Generic,
            search_active: false,
            search_query: String::new(),
            search_current_dir_only: false,
            active_request_id: 0,
        }
    }

    pub fn navigate_to(&mut self, next_path: String) {
        if !self.current_path.is_empty() && normalize_path_key(&self.current_path) != normalize_path_key(&next_path) {
            self.history_back.push(self.current_path.clone());
            self.history_forward.clear();
        }
        self.current_path = next_path;
        self.scroll_y = 0.0;
        self.scroll_target_y = 0.0;
        self.max_scroll = 0.0;
        self.search_active = false;
        self.search_query.clear();
        self.selected_paths.clear();
        self.primary_selected = None;
        self.selection_anchor = None;
        self.error_message = None;
        self.loading = true;
    }

    pub fn go_back(&mut self) -> Option<String> {
        let prev = self.history_back.pop()?;
        self.history_forward.push(self.current_path.clone());
        self.current_path = prev.clone();
        self.scroll_y = 0.0;
        self.scroll_target_y = 0.0;
        self.max_scroll = 0.0;
        self.search_active = false;
        self.search_query.clear();
        self.selected_paths.clear();
        self.primary_selected = None;
        self.selection_anchor = None;
        self.error_message = None;
        self.loading = true;
        Some(prev)
    }

    pub fn go_forward(&mut self) -> Option<String> {
        let next = self.history_forward.pop()?;
        self.history_back.push(self.current_path.clone());
        self.current_path = next.clone();
        self.scroll_y = 0.0;
        self.scroll_target_y = 0.0;
        self.max_scroll = 0.0;
        self.search_active = false;
        self.search_query.clear();
        self.selected_paths.clear();
        self.primary_selected = None;
        self.selection_anchor = None;
        self.error_message = None;
        self.loading = true;
        Some(next)
    }

    pub fn select_all(&mut self, tag_filter: Option<FileTag>, tags: &HashMap<String, FileTag>) {
        self.selected_paths.clear();
        self.primary_selected = None;
        for row in &self.entries {
            if let Some(tf) = tag_filter {
                let k = normalize_path_key(&row.full_path.to_string_lossy());
                if tags.get(&k).copied().or(row.tag) != Some(tf) {
                    continue;
                }
            }
            let p = row.full_path.to_string_lossy().into_owned();
            if self.primary_selected.is_none() {
                self.primary_selected = Some(p.clone());
            }
            self.selected_paths.insert(p);
        }
    }

    pub fn invert_selection(&mut self, tag_filter: Option<FileTag>, tags: &HashMap<String, FileTag>) {
        let mut next = HashSet::new();
        let mut first = None;
        for row in &self.entries {
            if let Some(tf) = tag_filter {
                let k = normalize_path_key(&row.full_path.to_string_lossy());
                if tags.get(&k).copied().or(row.tag) != Some(tf) {
                    continue;
                }
            }
            let p = row.full_path.to_string_lossy().into_owned();
            if !self.selected_paths.contains(&p) {
                if first.is_none() {
                    first = Some(p.clone());
                }
                next.insert(p);
            }
        }
        self.selected_paths = next;
        self.primary_selected = first;
    }

    pub fn clear_selection(&mut self) {
        self.selected_paths.clear();
        self.primary_selected = None;
    }

    pub fn display_title(&self) -> String {
        if self.current_path.eq_ignore_ascii_case("shell:RecycleBinFolder") {
            return "回收站".to_string();
        }
        if self.current_path.eq_ignore_ascii_case("shell:NetworkPlacesFolder") {
            return "网络".to_string();
        }
        if self.current_path.eq_ignore_ascii_case("shell:Wsl") {
            return "Linux".to_string();
        }
        if self.current_path == "shell:ThisPc" {
            return "此电脑".to_string();
        }
        if self.current_path == "shell:RecycleBin" {
            return "回收站".to_string();
        }
        PathBuf::from(&self.current_path)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| self.current_path.clone())
    }
}

#[derive(Debug, Clone)]
pub struct TabState {
    pub id: u64,
    pub left: PaneState,
    pub right: PaneState,
    pub dual_pane: bool,
    pub active_pane: PaneId,
}

impl TabState {
    pub fn new(id: u64, left_path: impl Into<String>, right_path: impl Into<String>, dual_pane: bool) -> Self {
        Self {
            id,
            left: PaneState::new(left_path),
            right: PaneState::new(right_path),
            dual_pane,
            active_pane: PaneId::Left,
        }
    }

    pub fn active(&self) -> &PaneState {
        if self.dual_pane && self.active_pane == PaneId::Right {
            &self.right
        } else {
            &self.left
        }
    }

    pub fn active_mut(&mut self) -> &mut PaneState {
        if self.dual_pane && self.active_pane == PaneId::Right {
            &mut self.right
        } else {
            &mut self.left
        }
    }

    pub fn pane(&self, id: PaneId) -> &PaneState {
        match id {
            PaneId::Left => &self.left,
            PaneId::Right => &self.right,
        }
    }

    pub fn pane_mut(&mut self, id: PaneId) -> &mut PaneState {
        match id {
            PaneId::Left => &mut self.left,
            PaneId::Right => &mut self.right,
        }
    }
}

/// UI-safe open-with candidate (Contract v1.1.0: Rust OpenWithToken stays in worker).
#[derive(Debug, Clone)]
pub struct OpenWithRowUi {
    pub row_id: u64,
    pub display_name: String,
    pub recommended: bool,
    pub is_default: bool,
}

#[derive(Debug, Clone)]
pub struct OpenWithModalState {
    pub file_path: PathBuf,
    pub file_name: String,
    pub extension: String,
    pub default_app_name: Option<String>,
    pub candidates: Vec<OpenWithRowUi>,
    pub no_association: bool,
    pub stale_token: bool,
    pub local_exe_status: Option<String>,
}

#[derive(Debug, Clone)]
pub enum PreviewContentUi {
    Empty,
    Loading,
    Folder { folder_count: usize, file_count: usize, preview_entries: Vec<(String, bool)> },
    Text { text: String, truncated: bool },
    Table { sheet: String, rows: Vec<Vec<String>>, truncated: bool },
    Archive { entries: Vec<String>, total_entries: usize },
    Media { mime_type: String, size_bytes: u64 },
    Image { width: u32, height: u32, png_bytes: Vec<u8>, pdf_page: u16, pdf_page_count: Option<u32> },
    Unavailable(String),
}

#[derive(Debug, Clone, Default)]
pub struct BatchProgressUi {
    pub title: String,
    pub source_dest_label: String,
    pub dest_dir: Option<PathBuf>,
    pub done: u64,
    pub total: u64,
    pub bytes: u64,
    pub total_bytes: u64,
    pub speed_bps: u64,
    pub avg_speed_bps: u64,
    /// 30-second rolling speed history (up to 120 samples @ 250ms) for the sparkline graph.
    pub speed_history: Vec<u64>,
    pub eta_secs: Option<u64>,
    pub show_window: bool,
    pub failed_reason: Option<String>,
    /// Non-fatal UI hint when I/O has not advanced for >=60s (never auto-cancels!).
    pub stall_hint: Option<String>,
    pub paused: bool,
    pub active_count: u32,
    pub cancelled: bool,
    pub finished: bool,
    pub can_undo: bool,
}

#[derive(Debug, Clone)]
pub struct ConflictPromptUi {
    pub file_name: String,
    pub source_desc: String,
    pub target_desc: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileCtxSubmenu {
    SendTo,
    MoreExt,
    ExtSub(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CtxScopeTab {
    File,
    Folder,
    Background,
    Desktop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    General,
    ContextMenu,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlankSubmenu {
    View,
    Sort,
    GroupBy,
    New,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PropsTab {
    General,
    Sharing,
    Signatures,
    Security,
    Details,
    Versions,
    Customize,
}

#[derive(Debug, Clone)]
pub struct PropertiesModalState {
    pub tab: PropsTab,
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
    pub file_type: String,
    pub opens_with: String,
    pub size_bytes: u64,
    pub size_display: String,
    pub size_on_disk_display: String,
    pub child_summary: Option<String>,
    pub created_display: String,
    pub modified_display: String,
    pub accessed_display: String,
    pub readonly: bool,
    pub hidden: bool,
    pub archive: bool,
    pub system_attr: bool,
    pub is_valid_pe: bool,
    pub signature_status: String,
    pub security_acl_lines: Vec<String>,
    pub security_selected_idx: usize,
    pub owner_name: String,
    pub computer_name: String,
    pub embedded_signatures: Vec<(String, String, String)>,
    pub catalog_signatures: Vec<(String, String, String, String)>,
    pub previous_versions: Vec<(String, String)>,
}

/// Parses one `icacls.exe` output line into `(principal, allow[6], deny[6])` for:
/// `[完全控制, 修改, 读取和执行, 读取, 写入, 特殊权限]`.
pub fn parse_icacls_line(line: &str) -> (String, [bool; 6], [bool; 6]) {
    let mut allow = [false; 6];
    let mut deny = [false; 6];
    let Some((principal, rest)) = line.split_once(':') else {
        return (line.trim().to_string(), allow, deny);
    };
    let is_deny = rest.contains("(DENY)") || rest.contains("(N)");
    let target = if is_deny { &mut deny } else { &mut allow };
    if rest.contains("(F)") {
        target[0] = true;
        target[1] = true;
        target[2] = true;
        target[3] = true;
        target[4] = true;
    } else if rest.contains("(M)") {
        target[1] = true;
        target[2] = true;
        target[3] = true;
        target[4] = true;
    } else {
        if rest.contains("(RX)") {
            target[2] = true;
            target[3] = true;
        }
        if rest.contains("(R)") {
            target[3] = true;
        }
        if rest.contains("(W)") {
            target[4] = true;
        }
        if !target[0] && !target[1] && !target[2] && !target[3] && !target[4] && rest.contains('(') {
            target[5] = true;
        }
    }
    (principal.trim().to_string(), allow, deny)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActivePopup {
    None,
    ViewMenu,
    SortMenu,
    MoreMenu,
    ColumnMenu { x: i32, y: i32 },
    TabContextMenu { x: i32, y: i32, tab_idx: usize },
    ContextMenu { x: i32, y: i32, pane: PaneId, submenu: Option<FileCtxSubmenu> },
    BlankContextMenu { x: i32, y: i32, pane: PaneId, submenu: Option<BlankSubmenu> },
    EditContextMenu { x: i32, y: i32 },
    NewMenu { x: i32, y: i32 },
    SidebarContextMenu { x: i32, y: i32, path: String, label: String },
    OpenWithModal,
    ConflictModal,
    QuickLookModal,
    SettingsModal,
    PropertiesModal,
    CrossVolumeBackupsModal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrossVolumeBackupStateUi {
    Available,
    Restored,
    Discarded,
    NeedsInspection,
}

impl CrossVolumeBackupStateUi {
    pub fn label(self) -> &'static str {
        match self {
            Self::Available => "可撤销备份（源卷原件）",
            Self::Restored => "已撤销（暂存目标副本）",
            Self::Discarded => "已清理",
            Self::NeedsInspection => "需人工核对",
        }
    }
}

#[derive(Debug, Clone)]
pub struct CrossVolumeBackupUi {
    pub id: i64,
    pub state: CrossVolumeBackupStateUi,
    pub original: String,
    pub destination: String,
    pub backup_path: String,
    pub files: Option<u64>,
    pub logical_bytes: Option<u64>,
}

pub struct LumaFilesState {
    pub tabs: Vec<TabState>,
    pub active_tab_idx: usize,
    pub next_tab_id: u64,
    pub view_style: ViewStyle,
    pub folder_view_overrides: std::collections::HashMap<String, ViewStyle>,
    pub item_aliases: std::collections::HashMap<String, String>,
    pub alias_editing: bool,
    pub compact_rows: bool,
    pub show_nav_pane: bool,
    pub show_checkboxes: bool,
    pub show_extensions: bool,
    pub show_hidden: bool,
    pub show_system: bool,
    pub sort_field: SortField,
    pub sort_asc: bool,
    pub group_by: GroupByField,
    pub collapsed_groups: HashSet<String>,
    pub visible_cols: VisibleColumns,
    pub col_widths: DetailsColumnWidths,
    pub preview_open: bool,
    pub motion_level: MotionLevel,
    pub quick_access_collapsed: bool,
    pub this_pc_collapsed: bool,
    pub tags_collapsed: bool,
    pub tag_filter: Option<FileTag>,
    pub tags: HashMap<String, FileTag>,
    pub sidebar_places: Vec<SidebarPlace>,
    pub sidebar_drives: Vec<SidebarPlace>,
    pub active_popup: ActivePopup,
    pub open_with: Option<OpenWithModalState>,
    pub properties_modal: Option<PropertiesModalState>,
    pub cross_vol_backups: Vec<CrossVolumeBackupUi>,
    pub cross_vol_confirm_discard_id: Option<i64>,
    pub hovered_tooltip: Option<(String, f32, f32)>,
    pub preview: PreviewContentUi,
    pub preview_gen: u64,
    pub next_req_gen: u64,
    pub preview_pdf_page: u16,
    pub preview_scroll_y: f32,
    pub preview_scroll_target_y: f32,
    pub preview_sel_anchor: Option<usize>,
    pub preview_sel_caret: Option<usize>,
    pub preview_focused: bool,
    pub quick_look_scroll_y: f32,
    pub settings_scroll_y: f32,
    pub sidebar_scroll_y: f32,
    pub pending_auto_rename: bool,
    pub settings_tab: SettingsTab,
    pub ctx_menu_cfg: ContextMenuConfig,
    pub shell_ext_catalog: ShellExtCatalog,
    pub active_ext_verbs: Vec<ShellExtEntry>,
    pub ctx_menu_session_id: u64,
    pub ctx_menu_loading_exts: bool,
    pub ctx_menu_target_path: Option<String>,
    pub ctx_more_ext_page: usize,
    pub ctx_menu_scroll_y: f32,
    pub ctx_menu_screen_pos: Option<(i32, i32)>,
    pub ctx_scope_tab: CtxScopeTab,
    pub hover_pos: (f32, f32),
    /// Active left-mouse press position in DIP (Some while pressed, None on release).
    pub pressed_pos: Option<(f32, f32)>,
    /// Keyboard Tab-cycle focus ring index across primary toolbar/command buttons.
    pub kb_focus_idx: Option<usize>,
    pub quick_look_hold_mode: bool,
    pub batch_progress: Option<BatchProgressUi>,
    pub conflict_prompt: Option<ConflictPromptUi>,
    pub indexing_warming_hint: bool,
    pub toast_message: Option<String>,
    /// Q16-P1: iOS-style cursor-anchored context menu expand/collapse spring.
    pub ctx_menu_anim: shell_core::anim::PopupOriginAnim,
    /// Q16-P1: Level-2 submenu arrow-anchored circular expand/collapse spring.
    pub submenu_anim: shell_core::anim::PopupOriginAnim,
    /// Q16-P1: FL-Studio-style status bar contextual hint text & diagonal-up reveal spring.
    pub hint_text: String,
    pub hint_anim: shell_core::anim::SpringValue,
    /// Q16-P2: Smooth panel width transitions (220-240ms cubic-bezier(0.2,0,0,1), instant snap when OS animations off).
    pub sidebar_width_anim: shell_core::anim::TimedAnim,
    pub preview_width_anim: shell_core::anim::TimedAnim,
    /// Q16-P2: Smooth dual-pane split transition (0.0 = single pane, 1.0 = 50/50 dual pane, 240ms).
    pub dual_split_anim: shell_core::anim::TimedAnim,
    /// Q16-P2: Shared-axis directory navigation transition (forward +1 / back -1, 210ms).
    pub nav_axis_anim: shell_core::anim::SharedAxisAnim,
    /// Q16-P2: View mode cross-fade + 0.97->1.0 scale transition (200ms).
    pub view_switch_anim: shell_core::anim::SharedAxisAnim,
    /// r137 P0 #3: Previous ViewStyle rendered fading out (1.0 -> 0.0) during true two-layout cross-fade.
    pub prev_view_style: Option<ViewStyle>,
    /// r137 P1 #2: Keeps floating context menu visible while shrinking to origin over 120ms on Esc.
    pub closing_ctx_menu: bool,
    /// Q16-P2: This PC drive cards staggered entrance (220ms ease-out).
    pub this_pc_cards_anim: shell_core::anim::TimedAnim,
    /// Q16-P2: Modal/dialog origin-anchored scale-in/out animation (160ms enter / 120ms exit).
    pub modal_anim: shell_core::anim::PopupOriginAnim,
    /// r131 P1: 140ms smooth micro-interaction hover interpolation map (keyed by control rect hash; 0% idle CPU when settled).
    pub hover_blend: HashMap<u64, f32>,
    pub active_hover_key: Option<u64>,
    /// Q16-P3: Edge overscroll rubber-band damping (`+-28 DIP` max) for left/right panes.
    pub overscroll_left: shell_core::anim::OverscrollRubberBand,
    pub overscroll_right: shell_core::anim::OverscrollRubberBand,
    /// Q16-P3: Dynamic auto-expand scrollbar blend (`0.0` thin 5 DIP -> `1.0` active 8.5 DIP, 140ms).
    pub scrollbar_expand_left: shell_core::anim::TimedAnim,
    pub scrollbar_expand_right: shell_core::anim::TimedAnim,
    /// Q16-P3: FLIP list reorder / create / delete fly-in animation (200ms, auto-disabled for >80 rows).
    pub reorder_anim: shell_core::anim::TimedAnim,
    pub row_prev_y: HashMap<String, f32>,
    /// r134: Windows-style sidebar drive & subfolder tree expansion state (multi-level up to depth 4).
    pub sidebar_expanded_dirs: HashSet<String>,
    pub sidebar_dir_children: HashMap<String, Vec<(String, String)>>,
    pub sidebar_tree_anim: HashMap<String, shell_core::anim::TimedAnim>,
    /// r136: Stack of recently closed tabs `(left_path, right_path, dual_pane)` for Ctrl+Shift+T restore (max 16).
    pub closed_tabs_history: Vec<(String, String, bool)>,
    /// r136: 220ms damped horizontal shake animation for invalid address bar paths (0.0 at level 0).
    pub addr_shake_anim: shell_core::anim::TimedAnim,
    /// Q16-P3: Pendulum drag capsule tilt physics (`+-14 deg` max).
    pub drag_pendulum: shell_core::anim::PendulumState,
    /// Q16-P3: Bottom toast slide-in + fade (160ms cubic-bezier(0.2,0,0,1)).
    pub toast_anim: shell_core::anim::TimedAnim,
    /// Q16-P3: Loading skeleton subtle pulse phase (only advances while a pane is actively loading).
    pub skeleton_phase: f32,
    /// Horizontal scroll offset (DIP) for the tab strip when tabs exceed bar width.
    pub tab_scroll_x: f32,
    /// Currently dragged tab index and horizontal drag delta (DIP) for visual feedback.
    pub drag_tab_idx: Option<usize>,
    pub drag_tab_offset_x: f32,
    /// True when main window was hidden during an active transfer so process auto-exits on finish.
    pub main_hidden_for_transfer: bool,
    pub input_focus: InputFocus,
    pub address_input: TextInputState,
    pub search_input: TextInputState,
    pub rename_target_path: Option<PathBuf>,
    pub rename_input: TextInputState,
    pub drag_visual: Option<DragVisualState>,
    pub marquee_box: Option<(PaneId, f32, f32, f32, f32)>,
    pub clipboard_paths: Vec<PathBuf>,
    pub clipboard_cut: bool,
    pub last_undo_label: Option<String>,
    pub is_maximized: bool,
    pub breadcrumb_scroll_x: f32,
}

impl LumaFilesState {
    pub fn new(initial_path: String) -> Self {
        let right_default = initial_path.clone();
        Self {
            tabs: vec![TabState::new(1, initial_path, right_default, false)],
            active_tab_idx: 0,
            next_tab_id: 2,
            view_style: ViewStyle::Details,
            folder_view_overrides: std::collections::HashMap::new(),
            item_aliases: std::collections::HashMap::new(),
            alias_editing: false,
            compact_rows: true,
            show_nav_pane: true,
            show_checkboxes: false,
            show_extensions: true,
            show_hidden: false,
            show_system: false,
            sort_field: SortField::Name,
            sort_asc: true,
            group_by: GroupByField::None,
            collapsed_groups: HashSet::new(),
            visible_cols: VisibleColumns::default(),
            col_widths: DetailsColumnWidths::default(),
            preview_open: true,
            motion_level: MotionLevel::Full,
            quick_access_collapsed: false,
            this_pc_collapsed: false,
            tags_collapsed: false,
            tag_filter: None,
            tags: HashMap::new(),
            sidebar_places: Vec::new(),
            sidebar_drives: Vec::new(),
            active_popup: ActivePopup::None,
            open_with: None,
            properties_modal: None,
            cross_vol_backups: Vec::new(),
            cross_vol_confirm_discard_id: None,
            hovered_tooltip: None,
            preview: PreviewContentUi::Empty,
            preview_gen: 0,
            next_req_gen: 1,
            preview_pdf_page: 0,
            preview_scroll_y: 0.0,
            preview_scroll_target_y: 0.0,
            preview_sel_anchor: None,
            preview_sel_caret: None,
            preview_focused: false,
            quick_look_scroll_y: 0.0,
            settings_scroll_y: 0.0,
            sidebar_scroll_y: 0.0,
            pending_auto_rename: false,
            settings_tab: SettingsTab::General,
            ctx_menu_cfg: ContextMenuConfig::default(),
            shell_ext_catalog: ShellExtCatalog::default(),
            active_ext_verbs: Vec::new(),
            ctx_menu_session_id: 0,
            ctx_menu_loading_exts: false,
            ctx_menu_target_path: None,
            ctx_more_ext_page: 0,
            ctx_menu_scroll_y: 0.0,
            ctx_menu_screen_pos: None,
            ctx_scope_tab: CtxScopeTab::File,
            hover_pos: (-1.0, -1.0),
            pressed_pos: None,
            kb_focus_idx: None,
            quick_look_hold_mode: false,
            batch_progress: None,
            conflict_prompt: None,
            indexing_warming_hint: false,
            toast_message: None,
            ctx_menu_anim: shell_core::anim::PopupOriginAnim::closed(),
            submenu_anim: shell_core::anim::PopupOriginAnim::closed(),
            hint_text: String::new(),
            hint_anim: shell_core::anim::SpringValue::snappy(1.0),
            sidebar_width_anim: shell_core::anim::TimedAnim::new(196.0),
            preview_width_anim: shell_core::anim::TimedAnim::new(268.0),
            dual_split_anim: shell_core::anim::TimedAnim::new(0.0),
            nav_axis_anim: shell_core::anim::SharedAxisAnim::settled(),
            view_switch_anim: shell_core::anim::SharedAxisAnim::settled(),
            prev_view_style: None,
            closing_ctx_menu: false,
            this_pc_cards_anim: shell_core::anim::TimedAnim::new(1.0),
            modal_anim: shell_core::anim::PopupOriginAnim::closed(),
            hover_blend: HashMap::new(),
            active_hover_key: None,
            overscroll_left: shell_core::anim::OverscrollRubberBand::rest(),
            overscroll_right: shell_core::anim::OverscrollRubberBand::rest(),
            scrollbar_expand_left: shell_core::anim::TimedAnim::new(0.0),
            scrollbar_expand_right: shell_core::anim::TimedAnim::new(0.0),
            reorder_anim: shell_core::anim::TimedAnim::new(1.0),
            row_prev_y: HashMap::new(),
            sidebar_expanded_dirs: HashSet::new(),
            sidebar_dir_children: HashMap::new(),
            sidebar_tree_anim: HashMap::new(),
            closed_tabs_history: Vec::new(),
            addr_shake_anim: shell_core::anim::TimedAnim::new(1.0),
            drag_pendulum: shell_core::anim::PendulumState::rest(),
            toast_anim: shell_core::anim::TimedAnim::new(1.0),
            skeleton_phase: 0.0,
            tab_scroll_x: 0.0,
            drag_tab_idx: None,
            drag_tab_offset_x: 0.0,
            main_hidden_for_transfer: false,
            input_focus: InputFocus::None,
            address_input: TextInputState::default(),
            search_input: TextInputState::default(),
            rename_target_path: None,
            rename_input: TextInputState::default(),
            drag_visual: None,
            marquee_box: None,
            clipboard_paths: Vec::new(),
            clipboard_cut: false,
            last_undo_label: None,
            is_maximized: false,
            breadcrumb_scroll_x: f32::INFINITY,
        }
    }

    /// Synchronizes panel/layout animation targets (sidebar 220ms, preview 230ms, dual-pane 240ms)
    /// using cubic-bezier(0.2,0,0,1) on expand and ease-in on collapse; snaps instantly when OS animations are off.
    pub fn sync_panel_anim_targets(&mut self) {
        let sb_target = if self.show_nav_pane { 196.0 } else { 0.0 };
        self.sidebar_width_anim.animate_to(sb_target, 220.0, !self.show_nav_pane);
        let pv_target = if self.preview_open { 268.0 } else { 0.0 };
        self.preview_width_anim.animate_to(pv_target, 230.0, !self.preview_open);
        let dual_on = self.current_tab().dual_pane;
        let dual_target = if dual_on { 1.0 } else { 0.0 };
        self.dual_split_anim.animate_to(dual_target, 240.0, !dual_on);
    }

    /// Triggers Q16-P2 shared-axis directory transition (`+1` enter/forward, `-1` back/up)
    /// and staggered This PC drive card entrance when entering `shell:ThisPc`.
    pub fn trigger_nav_anim(&mut self, dir: i8, is_this_pc: bool) {
        self.nav_axis_anim.trigger(dir, 210.0);
        if is_this_pc {
            self.this_pc_cards_anim.restart_entrance(220.0);
        } else {
            self.this_pc_cards_anim.snap(1.0);
        self.overscroll_left = shell_core::anim::OverscrollRubberBand::rest();
        self.overscroll_right = shell_core::anim::OverscrollRubberBand::rest();
        self.scrollbar_expand_left.snap(0.0);
        self.scrollbar_expand_right.snap(0.0);
        self.reorder_anim.snap(1.0);
        self.row_prev_y.clear();
        for (k, anim) in self.sidebar_tree_anim.iter_mut() {
            anim.snap(if self.sidebar_expanded_dirs.contains(k) { 1.0 } else { 0.0 });
        }
        self.sidebar_tree_anim.retain(|k, _| self.sidebar_expanded_dirs.contains(k));
        self.drag_pendulum = shell_core::anim::PendulumState::rest();
        self.toast_anim.snap(1.0);
        self.addr_shake_anim.snap(1.0);
        }
    }

    /// Triggers Q16-P2/r137 true two-layout view-mode cross-fade + 0.97->1.0 scale transition (200ms).
    pub fn trigger_view_anim(&mut self, old_style: ViewStyle) {
        if shell_core::anim::effective_motion_level().min(self.motion_level as u8) == 0 {
            self.prev_view_style = None;
            self.view_switch_anim.progress = 1.0;
            self.view_switch_anim.active = false;
        } else {
            self.prev_view_style = Some(old_style);
            self.view_switch_anim.trigger(0, 200.0);
        }
    }

    /// Triggers origin-anchored scale-in for in-app modals/dialogs (always replays from 0.0 -> 1.0).
    pub fn trigger_modal_open(&mut self, origin_x: f32, origin_y: f32) {
        self.modal_anim.progress.snap(0.0);
        self.modal_anim.open_from(origin_x, origin_y);
    }

    /// Immediately snaps all Q16-P2 animations to their settled targets (used on OS reduce-motion / startup).
    pub fn snap_all_ui_anims(&mut self) {
        self.sidebar_width_anim.snap(if self.show_nav_pane { 196.0 } else { 0.0 });
        self.preview_width_anim.snap(if self.preview_open { 268.0 } else { 0.0 });
        self.dual_split_anim.snap(if self.current_tab().dual_pane { 1.0 } else { 0.0 });
        self.nav_axis_anim.progress = 1.0;
        self.nav_axis_anim.active = false;
        self.view_switch_anim.progress = 1.0;
        self.view_switch_anim.active = false;
        self.prev_view_style = None;
        self.closing_ctx_menu = false;
        self.this_pc_cards_anim.snap(1.0);
        if self.modal_anim.opening {
            self.modal_anim.progress.snap(1.0);
        } else {
            self.modal_anim.progress.snap(0.0);
        }
    }

    /// Advances all Q16-P2 UI animations by `dt_secs`. Returns `true` only while any animation is active.
    /// Updates the currently hovered control key for 140ms smooth micro-interaction interpolation.
    /// Returns `true` if the hover target changed (caller should kick demand-driven motion timer).
    pub fn set_active_hover_key(&mut self, key: Option<u64>) -> bool {
        if self.active_hover_key == key {
            return false;
        }
        self.active_hover_key = key;
        if shell_core::anim::effective_motion_level() == 0 {
            self.hover_blend.clear();
            if let Some(k) = key {
                self.hover_blend.insert(k, 1.0);
            }
            return false;
        }
        if let Some(k) = key {
            self.hover_blend.entry(k).or_insert(0.0);
        }
        true
    }

    /// Returns smooth 0.0..=1.0 hover blend factor for a control key (140ms ease-out; instant snap at level 0).
    #[inline]
    pub fn hover_t(&self, key: u64, raw_hovered: bool) -> f32 {
        if shell_core::anim::effective_motion_level() == 0 {
            return if raw_hovered { 1.0 } else { 0.0 };
        }
        if let Some(&v) = self.hover_blend.get(&key) {
            shell_core::anim::ease_out_cubic(v)
        } else if raw_hovered {
            1.0
        } else {
            0.0
        }
    }

    pub fn step_ui_anims(&mut self, dt_secs: f32) -> bool {
        let mut active = false;
        active |= self.sidebar_width_anim.step(dt_secs);
        active |= self.preview_width_anim.step(dt_secs);
        active |= self.dual_split_anim.step(dt_secs);
        active |= self.nav_axis_anim.step(dt_secs);
        if self.view_switch_anim.step(dt_secs) {
            active = true;
        } else if self.prev_view_style.is_some() {
            self.prev_view_style = None;
        }
        active |= self.this_pc_cards_anim.step(dt_secs);
        active |= self.modal_anim.step(dt_secs);
        active |= self.overscroll_left.step(dt_secs);
        active |= self.overscroll_right.step(dt_secs);
        active |= self.scrollbar_expand_left.step(dt_secs);
        active |= self.scrollbar_expand_right.step(dt_secs);
        if self.reorder_anim.step(dt_secs) {
            active = true;
        } else if !self.row_prev_y.is_empty() {
            self.row_prev_y.clear();
        }
        active |= self.drag_pendulum.step(dt_secs);
        active |= self.toast_anim.step(dt_secs);
        active |= self.addr_shake_anim.step(dt_secs);
        // Step sidebar drive/subfolder tree expand/collapse animations (200ms enter / 160ms exit; 0% idle CPU on settle)
        if !self.sidebar_tree_anim.is_empty() {
            let mut to_remove = Vec::new();
            for (k, anim) in self.sidebar_tree_anim.iter_mut() {
                if anim.step(dt_secs) {
                    active = true;
                } else if anim.value <= 0.001 && !self.sidebar_expanded_dirs.contains(k) {
                    to_remove.push(k.clone());
                }
            }
            for k in to_remove {
                self.sidebar_tree_anim.remove(&k);
            }
        }
        // Subtle skeleton pulse ONLY while an empty pane is actively loading
        let any_loading = self.current_tab().left.loading || (self.current_tab().dual_pane && self.current_tab().right.loading);
        if any_loading && shell_core::anim::effective_motion_level() > 0 {
            self.skeleton_phase = (self.skeleton_phase + dt_secs * 3.2) % std::f32::consts::TAU;
            active = true;
        } else {
            self.skeleton_phase = 0.0;
        }
        // Step 140ms micro-interaction hover interpolation
        if shell_core::anim::effective_motion_level() == 0 {
            self.hover_blend.clear();
            if let Some(k) = self.active_hover_key {
                self.hover_blend.insert(k, 1.0);
            }
        } else if !self.hover_blend.is_empty() {
            let step = (dt_secs / 0.14).clamp(0.02, 1.0);
            let ak = self.active_hover_key;
            self.hover_blend.retain(|&k, v| {
                if ak == Some(k) {
                    if *v < 1.0 {
                        *v = (*v + step).min(1.0);
                        if *v < 1.0 {
                            active = true;
                        }
                    }
                    true
                } else {
                    *v = (*v - step).max(0.0);
                    if *v > 0.001 {
                        active = true;
                        true
                    } else {
                        false
                    }
                }
            });
        }
        active
    }

    /// Returns true if any Q16-P2 UI transition is currently running (drives demand-only timer).
    /// Q16-P3: Snapshots current visible row Y offsets for FLIP reorder fly-in (200ms).
    /// Automatically skipped for large directories (> 80 items) or when OS animations are off.
    pub fn capture_reorder_snapshot(&mut self, pane_id: PaneId) {
        self.row_prev_y.clear();
        if shell_core::anim::effective_motion_level() == 0 {
            self.reorder_anim.snap(1.0);
            return;
        }
        let row_h = if self.view_style == ViewStyle::Content {
            44.0
        } else if self.compact_rows {
            28.0
        } else {
            34.0
        };
        let snap: Vec<(String, f32)> = {
            let pane = self.current_tab().pane(pane_id);
            let vis = self.visible_entries(pane);
            if vis.len() > 80 {
                Vec::new()
            } else {
                vis.iter()
                    .enumerate()
                    .map(|(i, (_, row))| (row.full_path.to_string_lossy().into_owned(), i as f32 * row_h))
                    .collect()
            }
        };
        if snap.is_empty() {
            self.reorder_anim.snap(1.0);
            return;
        }
        for (k, y) in snap {
            self.row_prev_y.insert(k, y);
        }
        self.reorder_anim.restart_entrance(200.0);
    }

    /// Q16-P3: Triggers bottom toast slide-in animation (160ms).
    pub fn trigger_toast_anim(&mut self) {
        self.toast_anim.restart_entrance(160.0);
    }

    /// Expands or collapses a drive or folder node in the left sidebar tree (Windows-style `▸`/`▾`).
    /// Loads immediate child subdirectories on expand (capped at 48, sorted naturally) and animates over 200ms/160ms.
    pub fn toggle_sidebar_dir(&mut self, dir_path: &str) -> bool {
        let key = normalize_path_key(dir_path);
        if self.sidebar_expanded_dirs.remove(&key) {
            let anim = self
                .sidebar_tree_anim
                .entry(key)
                .or_insert_with(|| shell_core::anim::TimedAnim::new(1.0));
            anim.animate_to(0.0, 160.0, true);
            return false;
        }
        let mut children: Vec<(String, String)> = Vec::new();
        if let Ok(rd) = std::fs::read_dir(dir_path) {
            for ent in rd.flatten() {
                if let Ok(ft) = ent.file_type()
                    && ft.is_dir()
                {
                    let name = ent.file_name().to_string_lossy().into_owned();
                    if !self.show_hidden && (name.starts_with('.') || name.starts_with('$') || name.eq_ignore_ascii_case("System Volume Information")) {
                        continue;
                    }
                    let full = ent.path().to_string_lossy().into_owned();
                    children.push((name, full));
                    if children.len() >= 48 {
                        break;
                    }
                }
            }
        }
        children.sort_by(|a, b| a.0.to_ascii_lowercase().cmp(&b.0.to_ascii_lowercase()));
        self.sidebar_dir_children.insert(key.clone(), children);
        self.sidebar_expanded_dirs.insert(key.clone());
        let anim = self
            .sidebar_tree_anim
            .entry(key)
            .or_insert_with(|| shell_core::anim::TimedAnim::new(0.0));
        anim.animate_to(1.0, 200.0, false);
        true
    }

    /// Reopens the most recently closed tab (Ctrl+Shift+T), preserving dual-pane state & both paths.
    pub fn reopen_last_closed_tab(&mut self) -> Option<usize> {
        let (left_p, right_p, dual) = self.closed_tabs_history.pop()?;
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        self.tabs.push(TabState::new(id, left_p, right_p, dual));
        let new_idx = self.tabs.len() - 1;
        self.active_tab_idx = new_idx;
        self.sync_panel_anim_targets();
        Some(new_idx)
    }

    /// Triggers 220ms damped horizontal address-bar shake on invalid path submission.
    pub fn trigger_addr_shake(&mut self) {
        self.addr_shake_anim.restart_entrance(220.0);
    }

    /// Returns current horizontal shake offset in DIP (`0.0` when settled or `level == 0`).
    #[inline]
    pub fn addr_shake_offset_x(&self) -> f32 {
        if !self.addr_shake_anim.active || shell_core::anim::effective_motion_level() == 0 {
            return 0.0;
        }
        let p = self.addr_shake_anim.value.clamp(0.0, 1.0);
        6.0 * (1.0 - p) * (p * 5.0 * std::f32::consts::PI).sin()
    }

    pub fn has_active_ui_anims(&self) -> bool {
        self.sidebar_width_anim.active
            || self.preview_width_anim.active
            || self.dual_split_anim.active
            || self.nav_axis_anim.active
            || self.view_switch_anim.active
            || self.this_pc_cards_anim.active
            || !self.modal_anim.progress.is_settled()
            || !self.ctx_menu_anim.progress.is_settled()
            || !self.submenu_anim.progress.is_settled()
    }

    pub fn clear_input_focus(&mut self) {
        self.input_focus = InputFocus::None;
        self.rename_target_path = None;
    }

    pub fn editing_address(&self) -> bool {
        self.input_focus == InputFocus::AddressBar
    }

    pub fn search_focused(&self) -> bool {
        self.input_focus == InputFocus::SearchBox
    }

    pub fn active_input_mut(&mut self) -> Option<&mut TextInputState> {
        match self.input_focus {
            InputFocus::AddressBar => Some(&mut self.address_input),
            InputFocus::SearchBox => Some(&mut self.search_input),
            InputFocus::InlineRename => Some(&mut self.rename_input),
            InputFocus::None => None,
        }
    }

    pub fn toggle_sidebar_group(&mut self, group: SidebarGroup) {
        match group {
            SidebarGroup::QuickAccess => self.quick_access_collapsed = !self.quick_access_collapsed,
            SidebarGroup::ThisPc => self.this_pc_collapsed = !self.this_pc_collapsed,
            SidebarGroup::Tags => self.tags_collapsed = !self.tags_collapsed,
        }
    }

    pub fn tag_for_row(&self, row: &FileRow) -> Option<FileTag> {
        let key = normalize_path_key(&row.full_path.to_string_lossy());
        self.tags.get(&key).copied().or(row.tag)
    }

    pub fn set_tag_for_paths(&mut self, paths: &[PathBuf], tag: Option<FileTag>) {
        for p in paths {
            let key = normalize_path_key(&p.to_string_lossy());
            if let Some(t) = tag {
                self.tags.insert(key, t);
            } else {
                self.tags.remove(&key);
            }
        }
        for tab in &mut self.tabs {
            for pane in [&mut tab.left, &mut tab.right] {
                for row in &mut pane.entries {
                    let key = normalize_path_key(&row.full_path.to_string_lossy());
                    row.tag = self.tags.get(&key).copied();
                }
            }
        }
    }

    /// Returns `(original_entry_index, &FileRow)` after applying any active `tag_filter`.
    pub fn visible_entries<'a>(&'a self, pane: &'a PaneState) -> Vec<(usize, &'a FileRow)> {
        let q = pane.search_query.trim().to_ascii_lowercase();
        pane.entries
            .iter()
            .enumerate()
            .filter(|(_, row)| {
                let tag_ok = match self.tag_filter {
                    None => true,
                    Some(tf) => self.tag_for_row(row) == Some(tf),
                };
                if !tag_ok {
                    return false;
                }
                if q.is_empty() {
                    true
                } else {
                    row.name.to_ascii_lowercase().contains(&q)
                }
            })
            .collect()
    }

    pub fn current_tab(&self) -> &TabState {
        &self.tabs[self.active_tab_idx.min(self.tabs.len().saturating_sub(1))]
    }

    pub fn current_tab_mut(&mut self) -> &mut TabState {
        let idx = self.active_tab_idx.min(self.tabs.len().saturating_sub(1));
        &mut self.tabs[idx]
    }

    pub fn add_tab(&mut self, path: String) {
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        let dual = self.current_tab().dual_pane;
        let right = self.current_tab().right.current_path.clone();
        self.tabs.push(TabState::new(id, path, right, dual));
        self.active_tab_idx = self.tabs.len() - 1;
    }

    pub fn close_tab(&mut self, idx: usize) {
        if self.tabs.len() <= 1 || idx >= self.tabs.len() {
            return;
        }
        let removed = self.tabs.remove(idx);
        self.closed_tabs_history.push((
            removed.left.current_path,
            removed.right.current_path,
            removed.dual_pane,
        ));
        if self.closed_tabs_history.len() > 16 {
            self.closed_tabs_history.remove(0);
        }
        if self.active_tab_idx > idx {
            self.active_tab_idx = self.active_tab_idx.saturating_sub(1);
        } else if self.active_tab_idx >= self.tabs.len() {
            self.active_tab_idx = self.tabs.len() - 1;
        }
    }

    /// Reorders a tab from `from` to `to`, keeping `active_tab_idx` pointing to the same tab.
    pub fn move_tab(&mut self, from: usize, to: usize) -> bool {
        if from >= self.tabs.len() || to >= self.tabs.len() || from == to {
            return false;
        }
        let active_id = self.tabs.get(self.active_tab_idx).map(|t| t.id);
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        if let Some(aid) = active_id
            && let Some(new_active) = self.tabs.iter().position(|t| t.id == aid)
        {
            self.active_tab_idx = new_active;
        }
        true
    }

    /// MT Manager behavior: clicking either pane binds top address bar & actions to it.
    pub fn activate_pane(&mut self, pane: PaneId) {
        let tab = self.current_tab_mut();
        if tab.dual_pane {
            tab.active_pane = pane;
        } else {
            tab.active_pane = PaneId::Left;
        }
    }

    pub fn swap_panes(&mut self) {
        let tab = self.current_tab_mut();
        if !tab.dual_pane {
            return;
        }
        std::mem::swap(&mut tab.left, &mut tab.right);
    }

    pub fn sync_other_pane_to_active(&mut self) -> String {
        let tab = self.current_tab_mut();
        let src = tab.active().current_path.clone();
        let other = tab.active_pane.other();
        tab.pane_mut(other).navigate_to(src.clone());
        src
    }

    pub fn toggle_sort(&mut self, field: SortField) {
        if self.sort_field == field {
            self.sort_asc = !self.sort_asc;
        } else {
            self.sort_field = field;
            self.sort_asc = true;
        }
        self.resort_all_open_panes();
    }

    pub fn effective_group_by(&self, pane: &PaneState) -> GroupByField {
        if self.group_by != GroupByField::None {
            self.group_by
        } else if pane.active_template == FolderTemplate::Downloads
            && self.view_style == ViewStyle::Details
        {
            GroupByField::Modified
        } else {
            GroupByField::None
        }
    }

    /// Groups `visible_entries(pane)` into ordered `(group_label, Vec<(orig_idx, &FileRow)>)` buckets.
    pub fn grouped_visible_entries<'a>(
        &'a self,
        pane: &'a PaneState,
        now_epoch: i64,
    ) -> Vec<(String, Vec<(usize, &'a FileRow)>)> {
        let gb = self.effective_group_by(pane);
        let vis = self.visible_entries(pane);
        if gb == GroupByField::None {
            return vec![(String::new(), vis)];
        }
        let mut buckets: Vec<(i32, String, Vec<(usize, &'a FileRow)>)> = Vec::new();
        for (oi, row) in vis {
            let tg = self.tag_for_row(row);
            let (rank, label) = compute_group_bucket(row, gb, now_epoch, tg);
            if let Some(existing) = buckets.iter_mut().find(|(_, l, _)| l == &label) {
                existing.2.push((oi, row));
            } else {
                buckets.push((rank, label, vec![(oi, row)]));
            }
        }
        buckets.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase())));
        buckets.into_iter().map(|(_, lbl, items)| (lbl, items)).collect()
    }

    pub fn sort_rows(&self, rows: &mut [FileRow]) {
        let field = self.sort_field;
        let asc = self.sort_asc;
        rows.sort_by(|a, b| {
            match (a.is_dir, b.is_dir) {
                (true, false) => return std::cmp::Ordering::Less,
                (false, true) => return std::cmp::Ordering::Greater,
                _ => {}
            }
            let ord = match field {
                SortField::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
                SortField::Modified => a.modified_epoch.cmp(&b.modified_epoch),
                SortField::FileType => a.file_type.to_lowercase().cmp(&b.file_type.to_lowercase()),
                SortField::Size => a.size_bytes.unwrap_or(0).cmp(&b.size_bytes.unwrap_or(0)),
                SortField::Tag => {
                    let ka = self.tag_for_row(a).map(|t| t.label()).unwrap_or("zzz");
                    let kb = self.tag_for_row(b).map(|t| t.label()).unwrap_or("zzz");
                    ka.cmp(kb)
                }
            };
            if asc { ord } else { ord.reverse() }
        });
    }

    pub fn resort_all_open_panes(&mut self) {
        let field = self.sort_field;
        let asc = self.sort_asc;
        let tags = self.tags.clone();
        for tab in &mut self.tabs {
            for pane in [&mut tab.left, &mut tab.right] {
                pane.entries.sort_by(|a, b| {
                    match (a.is_dir, b.is_dir) {
                        (true, false) => return std::cmp::Ordering::Less,
                        (false, true) => return std::cmp::Ordering::Greater,
                        _ => {}
                    }
                    let ord = match field {
                        SortField::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
                        SortField::Modified => a.modified_epoch.cmp(&b.modified_epoch),
                        SortField::FileType => a.file_type.to_lowercase().cmp(&b.file_type.to_lowercase()),
                        SortField::Size => a.size_bytes.unwrap_or(0).cmp(&b.size_bytes.unwrap_or(0)),
                        SortField::Tag => {
                            let ka = tags
                                .get(&normalize_path_key(&a.full_path.to_string_lossy()))
                                .copied()
                                .or(a.tag)
                                .map(|t| t.label())
                                .unwrap_or("zzz");
                            let kb = tags
                                .get(&normalize_path_key(&b.full_path.to_string_lossy()))
                                .copied()
                                .or(b.tag)
                                .map(|t| t.label())
                                .unwrap_or("zzz");
                            ka.cmp(kb)
                        }
                    };
                    if asc { ord } else { ord.reverse() }
                });
            }
        }
    }

    pub fn copyable_preview_text(&self) -> Option<String> {
        match &self.preview {
            PreviewContentUi::Text { text, .. } => Some(text.clone()),
            PreviewContentUi::Table { sheet, rows, .. } => {
                let mut out = format!("[{sheet}]\n");
                for r in rows {
                    out.push_str(&r.join("\t"));
                    out.push('\n');
                }
                Some(out)
            }
            PreviewContentUi::Archive { entries, .. } => Some(entries.join("\n")),
            PreviewContentUi::Folder { folder_count, file_count, .. } => {
                Some(format!("共 {} 项（{} 个文件夹，{} 个文件）", folder_count + file_count, folder_count, file_count))
            }
            _ => None,
        }
    }

    pub fn preview_selected_text(&self) -> Option<String> {
        let (a, b) = (self.preview_sel_anchor?, self.preview_sel_caret?);
        if a == b {
            return None;
        }
        let full = self.copyable_preview_text()?;
        let (lo, hi) = if a < b { (a, b) } else { (b, a) };
        let s: String = full.chars().skip(lo).take(hi - lo).collect();
        if s.is_empty() { None } else { Some(s) }
    }

    pub fn reset_preview_view(&mut self) {
        self.preview_scroll_y = 0.0;
        self.preview_sel_anchor = None;
        self.preview_sel_caret = None;
        self.preview_focused = false;
        self.quick_look_scroll_y = 0.0;
    }

    /// Returns the display alias/note for a file or folder:
    /// 1) User custom alias from `%LOCALAPPDATA%\LumaShell\folder-views.json`
    /// 2) Built-in Windows localized system folder names (e.g. `C:\Users` -> `用户`, `Downloads` -> `下载`).
    pub fn effective_alias(&self, full_path: &std::path::Path) -> Option<String> {
        let key = normalize_path_key(&full_path.to_string_lossy());
        if let Some(custom) = self.item_aliases.get(&key) {
            let trimmed = custom.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
        // Built-in Windows localized folder aliases (e.g. C:\Users -> 用户)
        if key.len() == 8 && key.ends_with(":\\users") {
            return Some("用户".to_string());
        }
        if let Ok(up) = std::env::var("USERPROFILE") {
            let up_norm = normalize_path_key(&up);
            if let Some(rel) = key.strip_prefix(&up_norm) {
                match rel {
                    "\\desktop" => return Some("桌面".to_string()),
                    "\\downloads" => return Some("下载".to_string()),
                    "\\documents" => return Some("文档".to_string()),
                    "\\pictures" => return Some("图片".to_string()),
                    "\\music" => return Some("音乐".to_string()),
                    "\\videos" => return Some("视频".to_string()),
                    "\\favorites" => return Some("收藏夹".to_string()),
                    "\\contacts" => return Some("联系人".to_string()),
                    "\\saved games" => return Some("保存的游戏".to_string()),
                    _ => {}
                }
            }
        }
        None
    }

    pub fn format_display_name<'a>(&self, row: &'a FileRow) -> &'a str {
        if !self.show_extensions && !row.is_dir {
            if let Some(dot) = row.name.rfind('.') {
                if dot > 0 {
                    return &row.name[..dot];
                }
            }
        }
        &row.name
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_row(name: &str, is_dir: bool, size: u64, modified: i64, tag: Option<FileTag>) -> FileRow {
        FileRow {
            id: name.to_string(),
            name: name.to_string(),
            full_path: PathBuf::from(format!("F:\\test\\{name}")),
            is_dir,
            file_type: if is_dir { "文件夹" } else { "文件" }.to_string(),
            size_bytes: if is_dir { None } else { Some(size) },
            size_display: format!("{size} B"),
            modified_epoch: modified,
            modified_display: "2026-12-04".to_string(),
            created_display: "2026-12-01".to_string(),
            cloud_placeholder: false,
            drive_used_ratio: None,
            tag,
        }
    }

    #[test]
    fn alias_resolution_prefers_custom_and_supports_windows_users() {
        let mut st = LumaFilesState::new("C:\\".to_string());
        assert_eq!(st.effective_alias(std::path::Path::new(r"C:\Users")), Some("用户".to_string()));
        assert_eq!(st.effective_alias(std::path::Path::new(r"C:\RandomDir")), None);
        st.item_aliases.insert(normalize_path_key(r"C:\RandomDir"), "核心项目".to_string());
        assert_eq!(st.effective_alias(std::path::Path::new(r"C:\RandomDir")), Some("核心项目".to_string()));
        st.item_aliases.insert(normalize_path_key(r"C:\Users"), "我的用户目录".to_string());
        assert_eq!(st.effective_alias(std::path::Path::new(r"C:\Users")), Some("我的用户目录".to_string()));
    }

    #[test]
    fn folder_template_detection_and_date_buckets() {
        let now = 1_750_000_000i64;
        assert_eq!(date_group_bucket(now - 3600, now), "今天");
        assert_eq!(date_group_bucket(now - 90_000, now), "昨天");
        assert_eq!(date_group_bucket(now - 4 * 86_400, now), "本周早些时候");
        assert_eq!(date_group_bucket(now - 10 * 86_400, now), "上周");
        assert_eq!(date_group_bucket(now - 400 * 86_400, now), "很久以前");
        assert_eq!(detect_folder_template(r"C:\Users\Me\Downloads", &[]), FolderTemplate::Downloads);
        assert_eq!(detect_folder_template("shell:RecycleBinFolder", &[]), FolderTemplate::RecycleBin);
        let songs = vec![
            mk_row("A - Song1.mp3", false, 100, 1, None),
            mk_row("B - Song2.flac", false, 200, 2, None),
            mk_row("C - Song3.wav", false, 300, 3, None),
        ];
        assert_eq!(detect_folder_template(r"D:\Audio", &songs), FolderTemplate::Music);
        assert_eq!(parse_music_artist_hint("周杰伦 - 晴天.flac"), "周杰伦");
    }

    #[test]
    fn mt_dual_pane_focus_and_sync_works() {
        let mut st = LumaFilesState::new("F:\\PC\\key-shell".to_string());
        st.current_tab_mut().dual_pane = true;
        st.current_tab_mut().right.current_path = "D:\\Backup".to_string();

        st.activate_pane(PaneId::Right);
        assert_eq!(st.current_tab().active().current_path, "D:\\Backup");

        st.sync_other_pane_to_active();
        assert_eq!(st.current_tab().left.current_path, "D:\\Backup");

        st.current_tab_mut().left.current_path = "C:\\Users".to_string();
        st.swap_panes();
        assert_eq!(st.current_tab().left.current_path, "D:\\Backup");
        assert_eq!(st.current_tab().right.current_path, "C:\\Users");
    }

    #[test]
    fn details_column_sort_pins_folders_and_toggles_direction() {
        let mut st = LumaFilesState::new("F:\\test".to_string());
        st.current_tab_mut().left.entries = vec![
            mk_row("b.txt", false, 500, 10, None),
            mk_row("alpha", true, 0, 5, None),
            mk_row("a.txt", false, 100, 20, Some(FileTag::Red)),
        ];

        st.toggle_sort(SortField::Size);
        let names: Vec<&str> = st.current_tab().left.entries.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, vec!["alpha", "a.txt", "b.txt"]);

        st.toggle_sort(SortField::Size);
        let names_desc: Vec<&str> = st.current_tab().left.entries.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names_desc, vec!["alpha", "b.txt", "a.txt"]);
    }

    #[test]
    fn hide_extension_and_tag_filter_and_focus_blur_work() {
        assert_eq!(ViewStyle::ALL.len(), 9);
        let mut st = LumaFilesState::new("F:\\test".to_string());
        st.input_focus = InputFocus::SearchBox;
        assert!(st.search_focused());
        st.clear_input_focus();
        assert!(!st.search_focused());

        st.current_tab_mut().left.entries = vec![
            mk_row("a.txt", false, 100, 1, None),
            mk_row("b.txt", false, 200, 2, None),
        ];
        st.set_tag_for_paths(&[PathBuf::from("F:\\test\\b.txt")], Some(FileTag::Red));
        st.tag_filter = Some(FileTag::Red);
        let vis = st.visible_entries(&st.current_tab().left);
        assert_eq!(vis.len(), 1);
        assert_eq!(vis[0].1.name, "b.txt");
    }

    #[test]
    fn details_col_widths_clamp_and_group_by_buckets_order_cleanly() {
        let mut cw = DetailsColumnWidths::default();
        cw.set_clamped(DetailsColKind::Name, 40.0);
        assert_eq!(cw.name, Some(100.0));
        cw.set_clamped(DetailsColKind::Size, 180.0);
        assert_eq!(cw.size, 180.0);
        cw.reset_col(DetailsColKind::Size);
        assert_eq!(cw.size, 74.0);

        let now = 1_750_000_000i64;
        let mut st = LumaFilesState::new(r"C:\demo".into());
        st.current_tab_mut().left.entries = vec![
            FileRow {
                id: "1".into(),
                name: "zebra.txt".into(),
                full_path: PathBuf::from(r"C:\demo\zebra.txt"),
                is_dir: false,
                file_type: "文本文档".into(),
                size_bytes: Some(2048),
                size_display: "2 KB".into(),
                modified_epoch: now - 100,
                modified_display: String::new(),
                created_display: String::new(),
                cloud_placeholder: false,
                tag: None,
                drive_used_ratio: None,
            },
            FileRow {
                id: "2".into(),
                name: "alpha.png".into(),
                full_path: PathBuf::from(r"C:\demo\alpha.png"),
                is_dir: false,
                file_type: "PNG 图像".into(),
                size_bytes: Some(5 * 1024 * 1024),
                size_display: "5 MB".into(),
                modified_epoch: now - 3 * 86_400,
                modified_display: String::new(),
                created_display: String::new(),
                cloud_placeholder: false,
                tag: None,
                drive_used_ratio: None,
            },
            FileRow {
                id: "3".into(),
                name: "docs".into(),
                full_path: PathBuf::from(r"C:\demo\docs"),
                is_dir: true,
                file_type: "文件夹".into(),
                size_bytes: None,
                size_display: String::new(),
                modified_epoch: now - 50,
                modified_display: String::new(),
                created_display: String::new(),
                cloud_placeholder: false,
                tag: None,
                drive_used_ratio: None,
            },
        ];

        st.group_by = GroupByField::FileType;
        let g_type = st.grouped_visible_entries(&st.current_tab().left, now);
        assert_eq!(g_type[0].0, "文件夹");
        assert_eq!(g_type.len(), 3);

        st.group_by = GroupByField::Size;
        let g_size = st.grouped_visible_entries(&st.current_tab().left, now);
        assert_eq!(g_size[0].0, "文件夹");
        assert_eq!(g_size[1].0, "极小 (0 - 16 KB)");
        assert_eq!(g_size[2].0, "中 (1 - 128 MB)");

        st.group_by = GroupByField::Name;
        let g_name = st.grouped_visible_entries(&st.current_tab().left, now);
        assert_eq!(g_name[0].0, "A - H");
        assert_eq!(g_name[0].1.len(), 2);
        assert_eq!(g_name[1].0, "Q - Z");

        st.group_by = GroupByField::Modified;
        let g_mod = st.grouped_visible_entries(&st.current_tab().left, now);
        assert_eq!(g_mod[0].0, "今天");
        assert_eq!(g_mod[1].0, "本周早些时候");
    }

    #[test]
    fn inertial_scroll_respects_off_reduced_and_full_motion_levels() {
        assert_eq!(step_inertial_scroll(0.0, 120.0, MotionLevel::Off), (120.0, false));
        let (r1, r_act) = step_inertial_scroll(0.0, 120.0, MotionLevel::Reduced);
        let (f1, f_act) = step_inertial_scroll(0.0, 120.0, MotionLevel::Full);
        assert!(r_act && f_act);
        assert!(r1 > f1, "Reduced ({r1}) should converge faster than Full ({f1})");
    }

    #[test]
    fn sidebar_drive_tree_expand_collapse_and_level_0_snap() {
        let tmp = std::env::temp_dir().join(format!("luma_sb_tree_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(tmp.join("Alpha")).unwrap();
        std::fs::create_dir_all(tmp.join("Beta")).unwrap();
        std::fs::create_dir_all(tmp.join(".hidden")).unwrap();

        shell_core::anim::set_os_reduce_motion(false);
        shell_core::anim::set_global_motion_level(2);
        let mut st = LumaFilesState::new("shell:ThisPc".to_string());
        let p = tmp.to_string_lossy().into_owned();
        let key = normalize_path_key(&p);

        assert!(st.toggle_sidebar_dir(&p));
        assert!(st.sidebar_expanded_dirs.contains(&key));
        let kids = st.sidebar_dir_children.get(&key).unwrap();
        assert_eq!(kids.len(), 2);
        assert_eq!(kids[0].0, "Alpha");
        assert_eq!(kids[1].0, "Beta");
        assert!(st.sidebar_tree_anim.get(&key).unwrap().active);
        while st.step_ui_anims(1.0 / 60.0) {}
        assert!((st.sidebar_tree_anim.get(&key).unwrap().value - 1.0).abs() < 1e-3);

        // Collapse with OS reduce-motion => instant snap & prune
        shell_core::anim::set_os_reduce_motion(true);
        assert!(!st.toggle_sidebar_dir(&p));
        assert!(!st.sidebar_expanded_dirs.contains(&key));
        assert!(!st.step_ui_anims(1.0 / 60.0));
        assert!(!st.sidebar_tree_anim.contains_key(&key));
        shell_core::anim::set_os_reduce_motion(false);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn reopen_last_closed_tab_restores_dual_pane_and_paths() {
        let mut st = LumaFilesState::new("C:\\".into());
        st.add_tab("E:\\Docs".into());
        {
            let tab = st.current_tab_mut();
            tab.dual_pane = true;
            tab.right.current_path = "F:\\Backup".into();
        }
        assert_eq!(st.tabs.len(), 2);
        st.close_tab(1);
        assert_eq!(st.tabs.len(), 1);
        assert_eq!(st.closed_tabs_history.len(), 1);

        let idx = st.reopen_last_closed_tab().expect("should reopen tab");
        assert_eq!(idx, 1);
        assert_eq!(st.tabs.len(), 2);
        assert!(st.tabs[1].dual_pane);
        assert_eq!(st.tabs[1].left.current_path, "E:\\Docs");
        assert_eq!(st.tabs[1].right.current_path, "F:\\Backup");
    }

    #[test]
    fn tab_move_and_close_preserve_active_tab_identity() {
        let mut st = LumaFilesState::new("C:\\".to_string());
        st.add_tab("D:\\".to_string());
        st.add_tab("E:\\".to_string());
        assert_eq!(st.tabs.len(), 3);
        assert_eq!(st.active_tab_idx, 2);
        let active_id = st.tabs[2].id;
        assert!(st.move_tab(2, 0));
        assert_eq!(st.active_tab_idx, 0);
        assert_eq!(st.tabs[0].id, active_id);
        st.active_tab_idx = 2;
        let id2 = st.tabs[2].id;
        st.close_tab(0);
        assert_eq!(st.active_tab_idx, 1);
        assert_eq!(st.tabs[st.active_tab_idx].id, id2);
    }
}

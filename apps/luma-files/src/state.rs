#![allow(dead_code)]
use crate::config::ContextMenuConfig;
use crate::menu_model::MenuTarget;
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
        return format!("{bytes} B");
    }
    let (val, unit) = if b < MB {
        (b / KB, "KB")
    } else if b < GB {
        (b / MB, "MB")
    } else if b < TB {
        (b / GB, "GB")
    } else {
        (b / TB, "TB")
    };
    if val >= 100.0 {
        format!("{val:.0} {unit}")
    } else if val >= 10.0 {
        format!("{val:.1} {unit}")
    } else {
        format!("{val:.2} {unit}")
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FolderTemplate {
    Generic,
    Devices,
    Downloads,
    Documents,
    Pictures,
    Music,
    Videos,
    RecycleBin,
}

impl FolderTemplate {
    pub const CHOICES: [Option<Self>; 7] = [None, Some(Self::Generic), Some(Self::Documents),
        Some(Self::Pictures), Some(Self::Music), Some(Self::Videos), Some(Self::Downloads)];

    pub fn category(self) -> &'static str {
        if self == Self::Downloads { "下载" } else { self.label() }
    }

    pub fn apply_label(self) -> &'static str {
        match self {
            Self::Generic => "应用到常规项目",
            Self::Pictures => "应用到图片类",
            Self::Music => "应用到音乐类",
            Self::Videos => "应用到视频类",
            Self::Documents => "应用到文档类",
            Self::Downloads => "应用到下载类",
            _ => "应用到同类",
        }
    }

    pub fn default_view_style(self) -> ViewStyle {
        match self {
            Self::Devices => ViewStyle::Columns,
            Self::Pictures | Self::Videos => ViewStyle::LargeIcons,
            Self::Generic | Self::Downloads | Self::Documents | Self::Music | Self::RecycleBin => {
                ViewStyle::Details
            }
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Generic => "常规项目",
            Self::Devices => "设备和驱动器",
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
    if gallery_page(path).is_some() { return FolderTemplate::Pictures; }
    let low = path.trim().trim_end_matches(['\\', '/']).to_ascii_lowercase();
    if low == "shell:thispc"
        || low == "此电脑"
        || low == "::{20d04fe0-3aea-1069-a2d8-08002b30309d}"
    {
        return FolderTemplate::Devices;
    }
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
    for r in entries.iter().take(512) {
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
    pub fn grid(self, width: f32) -> Option<luma_ui::file_grid::FileGrid> {
        use luma_ui::file_grid::{FileGrid, GridKind};
        let kind = match self {
            Self::ExtraLargeIcons => GridKind::ExtraLarge,
            Self::LargeIcons => GridKind::Large,
            Self::MediumIcons => GridKind::Medium,
            Self::SmallIcons => GridKind::Small,
            Self::Tiles => GridKind::Tiles,
            Self::Columns => GridKind::Columns,
            _ => return None,
        };
        Some(FileGrid::new(kind, width))
    }

    pub fn from_layout_shortcut(vk: u16) -> Option<Self> {
        (0x31..=0x38).contains(&vk).then(|| Self::ALL[(vk - 0x31) as usize])
    }

    pub fn wheel_zoom(self, residual: &mut i32, delta: i32) -> Self {
        *residual += delta.clamp(-960, 960);
        let steps = *residual / 120;
        *residual %= 120;
        (0..steps.unsigned_abs()).fold(self, |style, _| style.step_zoom(steps > 0))
    }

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
    pub manual: bool,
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
            manual: false,
            name: None,
            modified: 152.0,
            created: 152.0,
            file_type: 112.0,
            extension: 96.0,
            size: 96.0,
            tag: 68.0,
        }
    }
}

impl DetailsColumnWidths {
    /// D4: Migrate cramped legacy default widths from older `luma-files-config.json` files
    /// so Chinese headers ("扩展名") and full timestamps ("2026-12-18 19:55") are not truncated.
    pub fn migrate_legacy_defaults(&mut self) {
        if self.manual { return; }
        if self.extension <= 80.0 {
            self.extension = 96.0;
        }
        if self.modified <= 126.0 {
            self.modified = 152.0;
        }
        if self.created <= 126.0 {
            self.created = 152.0;
        }
        if self.file_type <= 92.0 {
            self.file_type = 112.0;
        }
    }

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
pub fn step_inertial_scroll(current: f32, target: f32, level: MotionLevel, dt: f32) -> (f32, bool) {
    if level == MotionLevel::Off || (target - current).abs() <= 0.45 {
        return (target, false);
    }
    let alpha = 1.0 - (1.0 - level.scroll_lerp_alpha()).powf(dt / 0.008);
    let next = current + (target - current) * alpha;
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
            Some(FileTag::Custom(_)) => (4, "自定义标记".into()),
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
    Custom(u64),
}

impl FileTag {
    pub fn label(self) -> &'static str {
        match self {
            Self::Red => "核心源码",
            Self::Amber => "待验收",
            Self::Emerald => "已定稿",
            Self::Sky => "设计资产",
            Self::Custom(_) => "自定义标记",
        }
    }

    pub fn color_rgb(self) -> (f32, f32, f32) {
        match self {
            Self::Red => (0.98, 0.44, 0.52),
            Self::Amber => (0.98, 0.75, 0.14),
            Self::Emerald => (0.20, 0.83, 0.60),
            Self::Sky => (0.22, 0.74, 0.97),
            Self::Custom(id) => [(0.70, 0.59, 1.), (1., 0.58, 0.31), (0.30, 0.85, 0.87), (0.93, 0.54, 0.85)][(id % 4) as usize],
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

/// Returns `true` when `path` is a supported archive file (`.zip`, `.rar`, `.7z`) on disk.
pub fn is_supported_archive_path(path: &std::path::Path) -> bool {
    let raw = path.to_string_lossy();
    if is_archive_virtual_path(&raw) {
        return false;
    }
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| matches!(ext.to_ascii_lowercase().as_str(), "zip" | "rar" | "7z"))
}

/// Returns `true` if `raw` is a virtual archive path (`archive://<archive_path>[!/<inner>]`).
pub fn is_archive_virtual_path(raw: &str) -> bool {
    let t = raw.trim_start();
    t.get(.."archive://".len()).is_some_and(|prefix| prefix.eq_ignore_ascii_case("archive://"))
}

/// Normalizes an internal archive path to forward slashes without leading/trailing slashes.
pub fn normalize_archive_inner_path(inner: &str) -> String {
    inner
        .replace('\\', "/")
        .split('/')
        .filter(|s| !s.is_empty() && *s != ".")
        .collect::<Vec<_>>()
        .join("/")
}

/// Parses `archive://<archive_path>[!/<inner_path>]` into `(archive_path, normalized_inner_path)`.
pub fn parse_archive_virtual_path(raw: &str) -> Option<(String, String)> {
    let t = raw.trim();
    if !is_archive_virtual_path(t) {
        return None;
    }
    let rest = t.get("archive://".len()..)?;
    if let Some(pos) = rest.find("!/") {
        let arch = rest[..pos].trim().to_string();
        let inner = normalize_archive_inner_path(&rest[pos + 2..]);
        if arch.is_empty() {
            return None;
        }
        Some((arch, inner))
    } else if let Some(pos) = rest.find("!\\") {
        let arch = rest[..pos].trim().to_string();
        let inner = normalize_archive_inner_path(&rest[pos + 2..]);
        if arch.is_empty() {
            return None;
        }
        Some((arch, inner))
    } else {
        let arch = rest.trim().to_string();
        if arch.is_empty() {
            return None;
        }
        Some((arch, String::new()))
    }
}

/// Formats `(archive_path, inner_path)` into a canonical `archive://...` virtual path.
pub fn format_archive_virtual_path(archive_path: &str, inner_path: &str) -> String {
    let arch = archive_path.trim();
    let inner = normalize_archive_inner_path(inner_path);
    if inner.is_empty() {
        format!("archive://{arch}")
    } else {
        format!("archive://{arch}!/{inner}")
    }
}

/// Computes the parent navigation target for an `archive://` virtual path.
/// At the archive root, returns the physical parent directory containing the archive file.
pub fn archive_virtual_parent(raw: &str) -> Option<String> {
    let (arch, inner) = parse_archive_virtual_path(raw)?;
    if !inner.is_empty() {
        if let Some(slash) = inner.rfind('/') {
            return Some(format_archive_virtual_path(&arch, &inner[..slash]));
        }
        return Some(format_archive_virtual_path(&arch, ""));
    }
    let normalized = arch.replace('/', "\\");
    if let Some(pos) = normalized.rfind('\\') {
        let parent = &normalized[..pos];
        if parent.ends_with(':') {
            return Some(format!("{parent}\\"));
        }
        if !parent.is_empty() {
            return Some(parent.to_string());
        }
    }
    Some("shell:ThisPc".to_string())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddressTarget {
    Navigate(String),
    Probe(std::path::PathBuf),
    Invalid,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddressPending {
    pub started: std::time::Instant,
    pub input: String,
    pub notified: bool,
    pub tab_id: u64,
    pub pane: PaneId,
    pub seq: u64,
    pub request_id: u64,
}

impl AddressPending {
    pub fn expired(&self) -> bool {
        self.started.elapsed() >= std::time::Duration::from_secs(8)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DeleteIdentity {
    pub volume: Option<u32>,
    pub index: Option<u64>,
    pub is_dir: bool,
    pub size: u64,
    pub modified: u64,
}

impl DeleteIdentity {
    // 优先以卷序列号与文件索引确认同一对象，缺失时退回类型、大小与修改时间。
    pub fn same_object(&self, other: &Self) -> bool {
        if self.is_dir != other.is_dir {
            return false;
        }
        match (self.volume, self.index, other.volume, other.index) {
            (Some(v1), Some(i1), Some(v2), Some(i2)) => v1 == v2 && i1 == i2,
            _ => self.volume == other.volume && self.size == other.size && self.modified == other.modified,
        }
    }
}

#[derive(Debug, Clone)]
pub struct DeleteTarget {
    pub path: std::path::PathBuf,
    pub identity: DeleteIdentity,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeletePrepare {
    pub tab_id: u64,
    pub pane: PaneId,
    pub path: String,
    pub seq: u64,
    pub in_recycle: bool,
}

#[derive(Debug, Clone)]
pub struct DeletePending {
    pub tab_id: u64,
    pub pane: PaneId,
    pub path: String,
    pub seq: u64,
    pub targets: Vec<DeleteTarget>,
    pub in_recycle: bool,
}

#[derive(Debug, Clone)]
pub struct DeleteFailure {
    pub name: String,
    pub reason: String,
    pub code: i32,
}

#[derive(Debug, Clone)]
pub struct DeleteReport {
    pub permanent: bool,
    pub total: usize,
    pub failures: Vec<DeleteFailure>,
}

// 截取名称到限定字符数，超长时保留前段并加省略号。
fn shorten_name(name: &str, max_chars: usize) -> String {
    let count = name.chars().count();
    if count <= max_chars {
        return name.to_string();
    }
    let keep = max_chars.saturating_sub(1);
    let mut out: String = name.chars().take(keep).collect();
    out.push('…');
    out
}

// 生成永久删除确认框正文：不可恢复提示、数量与代表项，另一行留给缺失说明。
pub fn delete_confirm_message(targets: &[DeleteTarget], missing: usize, in_recycle: bool) -> String {
    let names: Vec<String> = targets
        .iter()
        .map(|t| {
            let raw = t
                .path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| t.path.to_string_lossy().into_owned());
            shorten_name(&raw, 14)
        })
        .collect();
    let list = match names.len() {
        0 => String::new(),
        1 => names[0].clone(),
        2 => format!("{}、{}", names[0], names[1]),
        _ => format!("{}、{} 等", names[0], names[1]),
    };
    let list = shorten_name(&list, 34);
    let mut first = if in_recycle {
        "此操作不可恢复，将从回收站彻底删除。".to_string()
    } else {
        "此操作不可恢复，项目不会进入回收站。".to_string()
    };
    if missing > 0 {
        first.push_str(&format!("另有 {missing} 项已不存在。"));
    }
    format!("{first}\n共 {} 项：{list}", targets.len())
}

// 地址栏输入只做字符串解析：虚拟位置与归档虚拟路径直接导航，相对路径按任务窗格目录展开，其余交给工作线程探测。
pub fn resolve_address_input(raw: &str, base_dir: &str) -> AddressTarget {
    let text = raw.trim().trim_matches('"').trim();
    if text.is_empty() {
        return AddressTarget::Invalid;
    }
    if text.get(..6).is_some_and(|p| p.eq_ignore_ascii_case("shell:")) || is_archive_virtual_path(text) {
        return AddressTarget::Navigate(text.to_string());
    }
    let path = std::path::Path::new(text);
    if path.is_absolute() {
        return AddressTarget::Probe(normalize_lexical_path(path));
    }
    let base = base_dir.trim();
    if base.is_empty()
        || base.get(..6).is_some_and(|p| p.eq_ignore_ascii_case("shell:"))
        || is_archive_virtual_path(base)
    {
        return AddressTarget::Invalid;
    }
    AddressTarget::Probe(normalize_lexical_path(&std::path::Path::new(base).join(path)))
}

// 仅按路径字面折叠 `.` 与 `..`，不访问磁盘，供相对路径解析后保持显示路径干净。
fn normalize_lexical_path(path: &std::path::Path) -> std::path::PathBuf {
    use std::path::Component;
    let mut out = std::path::PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                let can_pop = matches!(out.components().next_back(), Some(Component::Normal(_)));
                if can_pop && out.pop() {
                    continue;
                }
                out.push(comp.as_os_str());
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

pub const GALLERY_LIMIT: usize = 512;
#[derive(Clone,Debug,Default)]
pub struct GallerySummary {
    pub months:Vec<u32>,
    pub total:usize,
    pub dates:Option<(u64,u64)>,
}
impl GallerySummary {
    pub fn pages(&self)->usize {self.total.div_ceil(GALLERY_LIMIT).max(1)}
}
pub fn gallery_path(index:usize,month:Option<u32>)->String{
    let number=index.saturating_add(1);
    if let Some(key)=month {format!("shell:Gallery?page={number}&month={key:06}")}
    else if index==0 {"shell:Gallery".into()} else {format!("shell:Gallery?page={number}")}
}
pub fn gallery_direction(from:&str,to:&str)->Option<std::cmp::Ordering>{
    let a=gallery_page(from)?;
    let b=gallery_page(to)?;
    Some(gallery_month(from).unwrap_or(u32::MAX).cmp(&gallery_month(to).unwrap_or(u32::MAX))
        .then_with(||b.cmp(&a)))
}
#[test]
fn gallery_navigation_follows_timeline(){
    use std::cmp::Ordering::*;
    let jan="shell:Gallery?page=1&month=202501";
    let feb="shell:Gallery?page=1&month=202502";
    assert_eq!(gallery_path(0,Some(202501)),jan);
    assert_eq!(gallery_path(0,None),"shell:Gallery");
    assert_eq!(gallery_page(&gallery_path(19,None)),Some(19));
    assert_eq!(gallery_direction(feb,jan),Some(Greater));
    assert_eq!(gallery_direction(jan,feb),Some(Less));
    assert_eq!(gallery_direction("shell:Gallery","shell:Gallery?page=2"),Some(Greater));
    assert_eq!(gallery_direction("shell:Home",jan),None);
    for (total,n) in [(0,1),(512,1),(513,2),(10000,20)]{
        assert_eq!(GallerySummary{total,..Default::default()}.pages(),n);
    }
}
pub fn gallery_page(path: &str) -> Option<usize> {
    if path.eq_ignore_ascii_case("shell:Gallery") {return Some(0);}
    let (name,index)=path.split_once('?')?;
    if !name.eq_ignore_ascii_case("shell:Gallery") {return None;}
    let index=if let Some((page,month))=index.split_once("&month=") {
        if month.len()!=6 || !month.bytes().all(|b|b.is_ascii_digit()) || !(1..=12).contains(&(month.parse::<u32>().ok()?%100)){return None;}
        page
    }else{index};
    let digits=index.strip_prefix("page=")?;
    if !digits.bytes().all(|v|v.is_ascii_digit()){return None;}
    digits.parse::<usize>().ok()?.checked_sub(1)
}
pub fn gallery_month(path:&str)->Option<u32>{
    gallery_page(path)?;
    path.split_once("&month=")?.1.parse().ok()
}
#[test]
fn gallery_navigation_is_strict() {
    assert_eq!(gallery_month("shell:Gallery?page=3&month=202612"),Some(202612));
    assert_eq!(gallery_page("shell:Gallery?page=2&month=202613"),None);
    assert_eq!(gallery_page("shell:Gallery"),Some(0));
    assert_eq!(gallery_page("shell:Gallery?page=3"),Some(2));
    for bad in ["shell:Gallery?page=0","shell:Gallery?page=../","D:/photos?page=1"] {assert_eq!(gallery_page(bad),None);}
}

pub fn portable_path(path:&str)->bool{path=="shell:Devices"||path.starts_with("shell:Devices/")}
pub fn workspace_label(path: &str) -> Option<&'static str> {
    if portable_path(path){return Some("便携设备");}
    if gallery_page(path).is_some() {return Some("图库");}
    [("shell:Home","主页"),("shell:Gallery","图库"),("shell:Libraries","库")]
        .into_iter().find(|(id,_)| path.eq_ignore_ascii_case(id)).map(|(_,name)| name)
}

pub fn navigation_parent(path:&str)->String{
    if let Some(parent)=archive_virtual_parent(path){return parent}
    if portable_path(path) && path!="shell:Devices" {
        let mut chain=path_breadcrumbs(path);
        chain.pop();
        return chain.pop().map(|(_,path)|path).unwrap_or_else(||"shell:Devices".into())
    }
    if let Some(parent)=std::path::Path::new(path).parent().filter(|p|!p.as_os_str().is_empty()){
        return parent.to_string_lossy().into_owned()
    }
    if path.starts_with(r"\\") && !path.starts_with(r"\\?\") {return "shell:NetworkPlacesFolder".into()}
    "shell:ThisPc".into()
}

pub fn path_breadcrumbs(raw: &str) -> Vec<(String, String)> {
    #[cfg(windows)]
    if portable_path(raw){return crate::engine_worker::win::portable::breadcrumbs(raw)}
    if raw.eq_ignore_ascii_case("shell:NetworkPlacesFolder"){return vec![("网络".into(),raw.to_owned())]}
    if let Some(label) = workspace_label(raw) { return vec![(label.into(),raw.into())]; }
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "shell:ThisPc" {
        return vec![("此电脑".to_string(), "shell:ThisPc".to_string())];
    }
    if trimmed == "shell:RecycleBin" || trimmed.eq_ignore_ascii_case("shell:RecycleBinFolder") {
        return vec![("回收站".to_string(), "shell:RecycleBinFolder".to_string())];
    }
    if let Some((arch, inner)) = parse_archive_virtual_path(trimmed) {
        let mut out = path_breadcrumbs(&arch);
        if let Some(last) = out.last_mut() {
            last.1 = format_archive_virtual_path(&arch, "");
        }
        let mut acc = String::new();
        for seg in inner.split('/').filter(|s| !s.is_empty()) {
            if !acc.is_empty() {
                acc.push('/');
            }
            acc.push_str(seg);
            out.push((seg.to_string(), format_archive_virtual_path(&arch, &acc)));
        }
        return out;
    }
    let normalized = trimmed.replace('/', "\\");
    if normalized.starts_with(r"\\") {
        if normalized.starts_with(r"\\?\") || normalized.starts_with(r"\\.\"){
            return vec![(trimmed.to_owned(),trimmed.to_owned())]
        }
        let mut parts=normalized.split('\\').filter(|x|!x.is_empty());
        let mut out=vec![("网络".into(),"shell:NetworkPlacesFolder".into())];
        if let Some(host)=parts.next(){
            let mut unc=format!(r"\\{host}");
            let mut label=host.to_string();
            if let Some(share)=parts.next(){
                unc.push('\\');unc.push_str(share);
                label=format!("{share} ({host})");
            }
            out.push((label,unc.clone()));
            for child in parts {
                unc.push('\\');unc.push_str(child);
                out.push((child.to_owned(),unc.clone()));
            }
        }
        return out
    }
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragEffect {
    Copy,
    Move,
    Link,
}

impl DragEffect {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Copy => "copy",
            Self::Move => "move",
            Self::Link => "link",
        }
    }

    pub fn verb(self) -> &'static str {
        match self {
            Self::Copy => "复制",
            Self::Move => "移动",
            Self::Link => "创建快捷方式",
        }
    }
}

#[derive(Debug, Clone)]
pub struct DragVisualState {
    pub sources: Vec<PathBuf>,
    pub source_pane: PaneId,
    pub cur_x: f32,
    pub cur_y: f32,
    pub is_copy: bool,
    pub effect: DragEffect,
    pub target_label: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputFocus {
    None,
    AddressBar,
    SearchBox,
    InlineRename,
    ColumnChooserSearch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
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
    pub cloud: Option<crate::cloud::Status>,
    pub cloud_placeholder: bool,
    pub tag: Option<FileTag>,
    pub drive_used_ratio: Option<f32>,
}

impl FileRow {
    pub fn type_display(&self) -> std::borrow::Cow<'_, str> {
        match self.cloud {
            Some(status) => format!("{} · {}",self.file_type,status.label()).into(),
            None => self.file_type.as_str().into(),
        }
    }
}


impl FileRow {
    pub fn drive_root(&self) -> Option<&str> {
        drive_root(&self.full_path)
    }
}

pub fn drive_root(path: &std::path::Path) -> Option<&str> {
    let path = path.to_str()?;
    match path.as_bytes() {
        [letter, b':', b'\\' | b'/'] if letter.is_ascii_alphabetic() => Some(path),
        _ => None,
    }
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
pub enum DisplayItem {
    GroupHeader { label: String, count: usize, collapsed: bool },
    Row(usize),
}

#[derive(Debug, Clone)]
pub struct RowLayout {
    pub device_sections: Option<Vec<luma_ui::device_grid::Section>>,
    pub retiring_drives:Vec<usize>,
    len: usize,
    query: String,
    tag: Option<FileTag>,
    group: GroupByField,
    pub(crate) row_height: f32,
    minute: i64,
    filtered: Option<Vec<usize>>,
    grouped: Vec<(f32, DisplayItem)>,
    pub height: f32,
}

impl RowLayout {
    pub fn count(&self) -> usize {
        self.filtered.as_ref().map_or(self.len, Vec::len)
    }

    pub fn original(&self, position: usize) -> usize {
        self.filtered.as_ref().map_or(position, |v| v[position])
    }

    pub fn position(&self, original: usize) -> Option<usize> {
        match &self.filtered {
            Some(rows) if self.device_sections.is_some() => rows.iter().position(|&i| i == original),
            Some(rows) => rows.binary_search(&original).ok(),
            None => (original < self.len).then_some(original),
        }
    }

    pub fn row_top(&self, original: usize) -> Option<f32> {
        if self.group != GroupByField::None {
            return self.grouped.iter().find_map(|(top, item)| {
                matches!(item, DisplayItem::Row(i) if *i == original).then_some(*top)
            });
        }
        let position = match &self.filtered {
            Some(rows) => rows.binary_search(&original).ok()?,
            None => original,
        };
        Some(position as f32 * self.row_height)
    }

    // 定位与视口相交的行，分组标题通过累计高度查找。
    pub fn window(&self, top: f32, height: f32) -> Vec<(f32, DisplayItem)> {
        let bottom = top + height + self.row_height;
        if self.group != GroupByField::None {
            let first = self.grouped.partition_point(|(y, _)| *y < top).saturating_sub(1);
            let end = self.grouped.partition_point(|(y, _)| *y <= bottom);
            return self.grouped[first.min(end)..end].to_vec();
        }
        let first = ((top / self.row_height).floor() as usize).saturating_sub(1);
        let end = self.count().min((bottom / self.row_height).ceil() as usize);
        (first..end).map(|i| (i as f32 * self.row_height, DisplayItem::Row(self.original(i)))).collect()
    }
}

fn row_matches(row: &FileRow, q: &str, filter: Option<FileTag>, tags: &HashMap<String, FileTag>) -> bool {
    if let Some(tag) = filter
        && tags.get(&normalize_path_key(&row.full_path.to_string_lossy())).copied().or(row.tag) != Some(tag)
    {
        return false;
    }
    q.is_empty() || row.name.to_ascii_lowercase().contains(q)
}

pub const PANE_LOADING_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

/// Computes directory depth for depth-aware fly-in navigation transitions:
/// - Virtual roots (`""`, `shell:...`) => 0
/// - Drive root (`C:\`, `C:`) => 1
/// - `C:\Users` => 2, `C:\Users\Alice` => 3, etc.
/// - UNC `\\server\share\sub` => component count (`\\server` = 1, `\\server\share` = 2, ...)
pub fn path_depth(path: &str) -> u32 {
    let trimmed = path.trim();
    if trimmed.is_empty() || trimmed.to_ascii_lowercase().starts_with("shell:") {
        return 0;
    }
    if let Some(rest) = trimmed.strip_prefix("\\\\").or_else(|| trimmed.strip_prefix("//")) {
        return rest
            .split(['\\', '/'])
            .filter(|seg| !seg.is_empty())
            .count() as u32;
    }
    let normalized = trimmed.trim_end_matches(['\\', '/']);
    let bytes = normalized.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        let rest = &normalized[2..];
        let sub = rest
            .split(['\\', '/'])
            .filter(|seg| !seg.is_empty())
            .count() as u32;
        return 1 + sub;
    }
    normalized
        .split(['\\', '/'])
        .filter(|seg| !seg.is_empty())
        .count() as u32
}

#[derive(Debug, Clone)]
pub struct PaneState {
    pub current_path: String,
    pub prev_path: String,
    pub(crate) handoff:Option<(u64,crate::handoff::Snapshot)>,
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
    pub loading_started_at: Option<std::time::Instant>,
    pub error_message: Option<String>,
    pub stale_listing: bool,
    portable_refresh: Option<(u64, String)>,
    pub active_template: FolderTemplate,
    pub search_active: bool,
    pub search_query: String,
    pub structured_search: bool,
    pub search_status: String,
    pub search_more: bool,
    pub content_pending: bool,
    pub active_request_id: u64,
    layouts: std::cell::RefCell<Vec<std::rc::Rc<RowLayout>>>,
    pub pending_select: Option<String>,
    pub gallery:GallerySummary,
    pub gallery_more: bool,
    pub pending_navigation: bool,
    pub rename_created_folder: Option<String>,
    pub size_requests: HashMap<PathBuf, usize>,
    /// Horizontal scroll offset (DIP) for Details view when extra Windows property columns overflow pane width.
    pub details_scroll_x: f32,
    /// Resolved Windows Property System values per file path (`canonical_name -> display_value`).
    pub property_sort:Option<(String,bool)>,
    pub property_keys:crate::property_columns::SortValues,
    pub extra_props: HashMap<PathBuf, HashMap<String, String>>,
}

impl PaneState {
    pub fn new(initial_path: impl Into<String>) -> Self {
        let initial_path = initial_path.into();
        let active_template = detect_folder_template(&initial_path, &[]);
        Self {
            prev_path: initial_path.clone(),
            current_path: initial_path,
            handoff:None,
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
            loading_started_at: None,
            error_message: None,
            stale_listing: false,
            portable_refresh: None,
            active_template,
            search_active: false,
            search_query: String::new(),
            structured_search: false,
            search_status: String::new(),
            search_more: false,
            content_pending: false,
            active_request_id: 0,
            layouts: Default::default(),
            pending_select: None,
            gallery:Default::default(),
            gallery_more: false,
            pending_navigation: true,
            rename_created_folder: None,
            size_requests: HashMap::new(),
            details_scroll_x: 0.0,
            property_sort:None,
            property_keys:HashMap::new(),
            extra_props: HashMap::new(),
        }
    }

    pub fn navigate_to(&mut self, next_path: String) {
        let dir_changed = normalize_path_key(&self.current_path) != normalize_path_key(&next_path);
        if !self.current_path.is_empty() && dir_changed {
            self.history_back.push(self.current_path.clone());
            self.history_forward.clear();
        }
        if dir_changed {
            self.prev_path = self.current_path.clone();
            // Immediately clear stale directory entries so old folder contents never linger under the new header.
            self.entries.clear();
            self.pending_navigation = true;
            self.reset_content();
        }
        self.active_template = detect_folder_template(&next_path, &[]);
        self.current_path = next_path;
        self.scroll_y = 0.0;
        self.scroll_target_y = 0.0;
        self.max_scroll = 0.0;
        self.search_active = false;
        self.search_query.clear();
        self.content_pending = false;
        self.selected_paths.clear();
        self.primary_selected = None;
        self.selection_anchor = None;
        self.error_message = None;
        self.start_loading();
    }

    pub fn start_loading(&mut self) {
        self.loading = true;
        self.loading_started_at = Some(std::time::Instant::now());
    }

    pub fn take_portable_refresh(&mut self) -> bool {
        self.portable_refresh.take().is_some_and(|(request, key)| {
            request == self.active_request_id && key == normalize_path_key(&self.current_path)
                && self.error_message.is_none() && !self.search_active
        })
    }

    pub fn retain_on_refresh_error(&mut self, path: &str, reason: &str) -> bool {
        if self.pending_navigation || self.entries.is_empty() || self.search_active
            || self.handoff.is_some() || !self.current_path.eq_ignore_ascii_case(path)
            || (!std::path::Path::new(path).is_absolute() && !portable_path(path))
        {
            return false;
        }
        self.finish_loading();
        self.stale_listing = true;
        self.error_message = Some(reason.into());
        true
    }

    pub fn partial_listing(&self) -> bool {
        self.error_message.is_some() && !self.entries.is_empty()
    }

    pub fn finish_listing_page(&mut self, done: bool, error: Option<String>) {
        self.stale_listing = false;
        self.error_message = error;
        if done {
            self.finish_loading();
        } else {
            self.start_loading();
        }
    }

    pub fn finish_loading(&mut self) {
        self.loading = false;
        self.loading_started_at = None;
    }

    pub fn check_loading_timeout(
        &mut self,
        now: std::time::Instant,
        timeout: std::time::Duration,
    ) -> bool {
        if !self.loading {
            self.loading_started_at = None;
            return false;
        }
        match self.loading_started_at {
            Some(started) if now.saturating_duration_since(started) >= timeout => {
                self.loading = false;
                self.loading_started_at = None;
                self.pending_navigation = false;
                if self.error_message.is_none() && (self.entries.is_empty() || !self.search_active) {
                    self.error_message =
                        Some("目录加载超时，请重试或检查路径是否可访问。".to_string());
                }
                true
            }
            None => {
                self.loading_started_at = Some(now);
                false
            }
            _ => false,
        }
    }

    pub fn go_back(&mut self) -> Option<String> {
        let prev = self.history_back.pop()?;
        self.history_forward.push(self.current_path.clone());
        if normalize_path_key(&self.current_path) != normalize_path_key(&prev) {
            self.prev_path = self.current_path.clone();
            self.entries.clear();
            self.pending_navigation = true;
            self.reset_content();
        }
        self.active_template = detect_folder_template(&prev, &[]);
        self.current_path = prev.clone();
        self.scroll_y = 0.0;
        self.scroll_target_y = 0.0;
        self.max_scroll = 0.0;
        self.search_active = false;
        self.search_query.clear();
        self.content_pending = false;
        self.selected_paths.clear();
        self.primary_selected = None;
        self.selection_anchor = None;
        self.error_message = None;
        self.start_loading();
        Some(prev)
    }

    pub fn go_forward(&mut self) -> Option<String> {
        let next = self.history_forward.pop()?;
        self.history_back.push(self.current_path.clone());
        if normalize_path_key(&self.current_path) != normalize_path_key(&next) {
            self.prev_path = self.current_path.clone();
            self.entries.clear();
            self.pending_navigation = true;
            self.reset_content();
        }
        self.active_template = detect_folder_template(&next, &[]);
        self.current_path = next.clone();
        self.scroll_y = 0.0;
        self.scroll_target_y = 0.0;
        self.max_scroll = 0.0;
        self.search_active = false;
        self.search_query.clear();
        self.content_pending = false;
        self.selected_paths.clear();
        self.primary_selected = None;
        self.selection_anchor = None;
        self.error_message = None;
        self.start_loading();
        Some(next)
    }

    pub fn apply_search_rows(&mut self, entries: Vec<FileRow>, append: bool) {
        if !append {
            self.reset_content();
            self.entries = entries;
            self.scroll_y = 0.;
            self.scroll_target_y = 0.;
        } else if self.structured_search {
            // 分页查询已在后台按路径去重，无需每批在界面线程重建全表集合。
            self.entries.extend(entries);
        } else if !entries.is_empty() {
            let mut seen: HashSet<_> = self.entries.iter()
                .map(|row| normalize_path_key(&row.full_path.to_string_lossy())).collect();
            self.entries.extend(entries.into_iter().filter(|row|
                seen.insert(normalize_path_key(&row.full_path.to_string_lossy()))));
        }
        self.finish_loading();
    }

    pub fn reset_content(&mut self) {
        self.stale_listing = false;
        self.invalidate_layout();
        self.size_requests.clear();
        self.property_sort=None;
        self.property_keys.clear();
        self.extra_props.clear();
        self.details_scroll_x = 0.0;
        self.pending_select = None;
    }

    pub fn invalidate_layout(&mut self) {
        self.layouts.get_mut().clear();
    }

    pub fn select_pending(&mut self) -> Option<String> {
        let target = normalize_path_key(self.pending_select.take()?.as_str());
        let (index, row) = self.entries.iter().enumerate().find(|(_, e)|
            normalize_path_key(&e.full_path.to_string_lossy()) == target)?;
        let full = row.full_path.to_string_lossy().into_owned();
        self.selected_paths.clear();
        self.selected_paths.insert(full.clone());
        self.primary_selected = Some(full.clone());
        self.selection_anchor = Some(index);
        Some(full)
    }

    // 高级搜索已在后台匹配，二次用表达式过滤文件名会丢失命中。
    fn local_name_filter(&self) -> String {
        if self.content_pending || (self.search_active && self.structured_search) { String::new() }
        else { self.search_query.trim().to_ascii_lowercase() }
    }

    pub fn selected_visible(&self, tag_filter: Option<FileTag>, tags: &HashMap<String, FileTag>) -> Vec<PathBuf> {
        let q = self.local_name_filter();
        self.entries.iter().filter(|row| {
            let path = row.full_path.to_string_lossy();
            (self.selected_paths.contains(path.as_ref()) ||
                (self.selected_paths.is_empty() && self.primary_selected.as_deref() == Some(path.as_ref())))
                && row_matches(row, &q, tag_filter, tags)
        }).map(|r| r.full_path.clone()).collect()
    }

    pub fn select_all(&mut self, tag_filter: Option<FileTag>, tags: &HashMap<String, FileTag>) {
        self.selected_paths.clear();
        self.primary_selected = None;
        let q = self.local_name_filter();
        for row in &self.entries {
            if !row_matches(row, &q, tag_filter, tags) {
                continue;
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
        let q = self.local_name_filter();
        for row in &self.entries {
            if !row_matches(row, &q, tag_filter, tags) {
                continue;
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
        if portable_path(&self.current_path) && let Some((label,_))=path_breadcrumbs(&self.current_path).pop(){return label}
        if let Some(label) = workspace_label(&self.current_path) { return label.into(); }
        if self.current_path.eq_ignore_ascii_case("shell:RecycleBinFolder") {
            return "回收站".to_string();
        }
        if self.current_path.eq_ignore_ascii_case("shell:NetworkPlacesFolder") {
            return "网络".to_string();
        }
        if self.current_path.eq_ignore_ascii_case("shell:Wsl") {
            return "Linux".to_string();
        }
        if self.current_path.eq_ignore_ascii_case("shell:PrintersFolder") {
            return "打印机".to_string();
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

    fn transferring(&self) -> bool {
        self.left.handoff.is_some() || (self.dual_pane && self.right.handoff.is_some())
    }

    pub fn ready_portable_refreshes(&mut self) -> Vec<(u64, PaneId, String)> {
        let mut jobs = Vec::new();
        if self.transferring() { return jobs; }
        let id = self.id;
        for side in [PaneId::Left, PaneId::Right] {
            if side == PaneId::Right && !self.dual_pane { continue; }
            let p = self.pane_mut(side);
            if !p.loading && !p.pending_navigation && p.take_portable_refresh() {
                jobs.push((id, side, p.current_path.clone()));
            }
        }
        jobs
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
    pub search_alias: String,
    pub recommended: bool,
    pub is_default: bool,
    pub icon: Option<(u32, u32, Vec<u8>)>,
    pub can_remember: bool,
    pub more: bool,
    pub used: bool,
}

#[derive(Debug, Clone)]
pub struct OpenWithModalState {
    pub file_path: PathBuf,
    pub file_name: String,
    pub extension: String,
    pub default_app_name: Option<String>,
    pub candidates: Vec<OpenWithRowUi>,
    pub chooser: luma_ui::open_with::Chooser,
    pub no_association: bool,
    pub stale_token: bool,
    pub local_exe_status: Option<String>,
}

impl OpenWithRowUi {
    pub fn view(&self) -> luma_ui::open_with::Row<'_> {
        luma_ui::open_with::Row {
            id: self.row_id, name: &self.display_name, search_alias: &self.search_alias, default: self.is_default,
            recommended: self.recommended, used: self.used, more: self.more,
            can_remember: self.can_remember,
            icon: self.icon.as_ref().map(|(w, h, data)| (*w, *h, data.as_slice())),
        }
    }
}

impl OpenWithModalState {
    pub fn with_rows<T>(&mut self, f: impl FnOnce(&mut luma_ui::open_with::Chooser,
        &[luma_ui::open_with::Row<'_>]) -> T) -> T {
        let rows: Vec<_> = self.candidates.iter().map(OpenWithRowUi::view).collect();
        f(&mut self.chooser, &rows)
    }

    pub fn select_picked(&mut self, row: OpenWithRowUi, bounds: luma_ui::RectF) {
        let id = row.row_id;
        if let Some(existing) = self.candidates.iter_mut().find(|item| item.row_id == id) {
            existing.more = false;
        } else {
            let pos = self.candidates.iter().take_while(|r| r.used).count();
            self.candidates.insert(pos, row);
        }
        self.chooser.picking = false;
        self.chooser.message = None;
        self.chooser.search.clear();
        self.with_rows(|c, rows| c.apply(luma_ui::open_with::Action::Select(id), bounds, rows));
    }

    pub fn confirmed(&mut self, remember: bool) -> Option<u64> {
        if self.stale_token || self.chooser.picking || self.chooser.closing { return None; }
        let row = self.candidates.get(self.chooser.cursor)?;
        if remember && !row.can_remember { return None; }
        self.with_rows(|c, rows| c.current(rows))
    }
}

#[derive(Debug, Clone)]
pub enum PreviewContentUi {
    Empty,
    Loading,
    Folder { folder_count: usize, file_count: usize, partial: bool, preview_entries: Vec<(String, bool)> },
    Text { text: String, truncated: bool },
    Table { sheet: String, sheet_index:u16, sheet_count:u32, rows: std::sync::Arc<file_engine::preview::SheetCells>, truncated: bool },
    Archive { entries: Vec<String>, total_entries: usize },
    Media { mime_type: String, size_bytes: u64 },
    Image { width: u32, height: u32, png_bytes: Vec<u8>, embedded_thumbnail: bool, pdf_page: u16, pdf_page_count: Option<u32> },
    Unavailable(String),
}

pub fn folder_summary(dirs:usize,files:usize,partial:bool)->String {
    let label=if partial {"已读取"}else{"共"};
    format!("{label} {} 项（{dirs} 个文件夹，{files} 个文件）",dirs+files)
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictKind {
    SourceBusy,
    WriteBlocked { code: i32 },
    MoveMerge,
    Move { can_replace: bool },
    Copy { can_replace: bool },
    Merge,
    Review { can_clean: bool },
    Cleanup,
}

impl ConflictKind {
    pub fn batch_allowed(self) -> bool {
        matches!(self, Self::Copy { can_replace: true } | Self::Move { can_replace: true }
            | Self::Merge | Self::MoveMerge)
    }
}

#[derive(Debug, Clone)]
pub struct ConflictPromptUi {
    pub job_id: u64,
    pub file_name: String,
    pub folder: String,
    pub kind: ConflictKind,
    pub comparison: Option<[(String, String); 2]>,
    pub send: std::sync::mpsc::Sender<(luma_ui::DialogHit, bool)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileCtxSubmenu {
    Pack,
    SendTo,
    ExtSub(usize),
}

impl FileCtxSubmenu {
    pub fn hover(action: &str) -> Option<Self> {
        match action {
            "pack_menu" => Some(Self::Pack),
            "sendto" => Some(Self::SendTo),
            _ => None,
        }
    }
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
    View,
    Index,
    ContextMenu,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlankSubmenu {
    Extension(usize),
    View,
    Sort,
    GroupBy,
    New,
}

impl BlankSubmenu {
    pub fn parent(action: &str) -> Option<Self> {
        match action {
            "view" => Some(Self::View),
            "sort" => Some(Self::Sort),
            "group_by" => Some(Self::GroupBy),
            "new_menu" | "new_folder" => Some(Self::New),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuChild {
    File(FileCtxSubmenu),
    Blank(BlankSubmenu),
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
    pub sharing: crate::sharing::Page,
    pub tab_indicator: luma_ui::SlideIndicator,
    pub template_indicator: luma_ui::SlideIndicator,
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
    pub scan_token: Option<std::sync::Arc<()>>,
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
    RightDragMenu {
        x: i32,
        y: i32,
        pane: PaneId,
        dest_dir: String,
        dest_label: String,
        sources: Vec<PathBuf>,
        default: DragEffect,
        allow_move: bool,
    },
    EditContextMenu { x: i32, y: i32 },
    NewMenu { x: i32, y: i32 },
    SidebarContextMenu { x: i32, y: i32, path: String, label: String },
    OpenWithModal,
    ConflictModal,
    QuickLookModal,
    SettingsModal,
    PropertiesModal,
    CrossVolumeBackupsModal,
    ColumnChooserModal,
}

impl ActivePopup {
    pub fn uses_panel_motion(&self)->bool {
        matches!(self, Self::SettingsModal|Self::PropertiesModal|Self::ColumnChooserModal|Self::CrossVolumeBackupsModal)
    }

    pub fn floating_anchor(&self) -> Option<(i32, i32)> {
        match *self {
            Self::ContextMenu { x, y, .. } | Self::BlankContextMenu { x, y, .. }
            | Self::TabContextMenu { x, y, .. } | Self::SidebarContextMenu { x, y, .. }
            | Self::RightDragMenu { x, y, .. }
            | Self::EditContextMenu { x, y } | Self::ColumnMenu { x, y }
            | Self::NewMenu { x, y } => Some((x, y)),
            _ => None,
        }
    }

    /// Returns true for context/dropdown menus that animate-open/close via `ctx_menu_anim` & `closing_ctx_menu`.
    pub fn is_animated_context_menu(&self) -> bool {
        matches!(
            self,
            ActivePopup::ViewMenu
                | ActivePopup::SortMenu
                | ActivePopup::MoreMenu
                | ActivePopup::ColumnMenu { .. }
                | ActivePopup::ContextMenu { .. }
                | ActivePopup::BlankContextMenu { .. }
                | ActivePopup::RightDragMenu { .. }
                | ActivePopup::SidebarContextMenu { .. }
                | ActivePopup::TabContextMenu { .. }
                | ActivePopup::EditContextMenu { .. }
                | ActivePopup::NewMenu { .. }
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrossVolumeBackupStateUi {
    Available,
    Restored,
    Discarded,
    NeedsInspection,
    CleanupPending,
}

impl CrossVolumeBackupStateUi {
    pub fn label(self) -> &'static str {
        match self {
            Self::Available => "可撤销备份（源卷原件）",
            Self::Restored => "已撤销（暂存目标副本）",
            Self::Discarded => "已清理",
            Self::NeedsInspection => "中断待核对",
            Self::CleanupPending => "清理中断，需重新确认",
        }
    }
}

#[derive(Debug, Clone)]
pub struct CrossVolumeBackupUi {
    pub incomplete: bool,
    pub id: i64,
    pub state: CrossVolumeBackupStateUi,
    pub original: String,
    pub destination: String,
    pub backup_path: String,
    pub files: Option<u64>,
    pub logical_bytes: Option<u64>,
}


#[derive(Debug, Clone)]
pub struct DeleteParticle {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub size: f32,
}

#[derive(Debug, Clone)]
pub struct DeleteDissolveFx {
    pub rect: (f32, f32, f32, f32),
    pub t: f32,
    pub duration: f32,
    pub permanent: bool,
    pub particles: Vec<DeleteParticle>,
}

pub struct LumaFilesState {
    pub tabs: Vec<TabState>,
    pub active_tab_idx: usize,
    pub next_tab_id: u64,
    pub default_view: ViewStyle,
    pub folder_templates: HashMap<String, FolderTemplate>,
    pub template_views: HashMap<FolderTemplate, ViewStyle>,
    pub folder_view_overrides: std::collections::HashMap<String, ViewStyle>,
    pub item_aliases: std::collections::HashMap<String, String>,
    pub alias_editing: bool,
    pub compact_rows: bool,
    pub show_nav_pane: bool,
    pub show_checkboxes: bool,
    pub single_click:bool,
    pub hover_select:bool,
    pub hide_recent: bool,
    pub icons_only: bool,
    pub show_extensions: bool,
    pub show_hidden: bool,
    pub show_system: bool,
    pub sort_field: SortField,
    pub sort_asc: bool,
    pub group_by: GroupByField,
    pub collapsed_groups: HashSet<String>,
    pub visible_cols: VisibleColumns,
    pub col_widths: DetailsColumnWidths,
    pub column_order: Vec<String>,
    pub header: luma_ui::details_header::Header,
    pub header_pane: PaneId,
    pub extra_columns: Vec<String>,
    pub extra_col_widths: HashMap<String, f32>,
    pub recursive_folder_sizes: bool,
    pub col_chooser: luma_ui::column_chooser::ColumnChooser,
    pub col_generation: u64,
    pub col_chooser_search: TextInputState,
    pub col_chooser_scroll_y: f32,
    pub preview_open: bool,
    pub details_mode: bool,
    pub startup: u8,
    pub motion_level: MotionLevel,
    pub device_folds:luma_ui::side_nav::Folds<&'static str>,
    pub sidebar_folds:luma_ui::side_nav::Folds<SidebarGroup>,
    pub control_press:std::cell::RefCell<luma_ui::HoverDeck<u64>>,
    pub pending_dirs:HashMap<String,u64>,
    pub tree_seq:u64,
    pub quick_access_collapsed: bool,
    pub this_pc_collapsed: bool,
    pub tags_collapsed: bool,
    pub tag_filter: Option<FileTag>,
    pub tags: HashMap<String, FileTag>,
    pub tag_catalog: crate::tags::Catalog,
    pub quick: crate::daily::Quick,
    pub layouts: crate::daily::Layouts,
    pub sidebar_places: Vec<SidebarPlace>,
    pub sidebar_generation: u64,
    pub sidebar_drives: Vec<SidebarPlace>,
    pub active_popup: ActivePopup,
    pub open_with: Option<OpenWithModalState>,
    pub open_with_grid: bool,
    pub properties_modal: Option<PropertiesModalState>,
    pub property_summary: Option<crate::property_summary::PropertySummary>,
    pub cross_vol_backups: Vec<CrossVolumeBackupUi>,
    pub cross_vol_confirm_discard_id: Option<i64>,
    pub cross_vol_page: usize,
    pub hovered_tooltip: Option<(String, f32, f32)>,
    pub preview: PreviewContentUi,
    pub registered_preview: Option<PreviewContentUi>,
    pub media:luma_ui::media_transport::Transport,
    pub preview_gen: u64,
    pub preview_epoch: std::sync::Arc<std::sync::atomic::AtomicU64>,
    pub next_req_gen: u64,
    pub address_submit_seq: u64,
    pub address_pending: Option<AddressPending>,
    pub delete_confirm_seq: u64,
    pub delete_prepare: Option<DeletePrepare>,
    pub delete_pending: Option<DeletePending>,
    pub delete_report: Option<DeleteReport>,
    pub sheet_cursor: luma_ui::sheet_grid::Cursor,
    pub sheet_grids: [std::cell::RefCell<luma_ui::sheet_grid::Grid>;2],
    pub page_view:std::cell::RefCell<luma_ui::document::PageView>,
    pub document_pagers: [std::cell::RefCell<luma_ui::document::Pager>; 3],
    pub preview_pdf_page: u16,
    pub preview_scroll_y: f32,
    pub preview_scroll_target_y: f32,
    pub preview_sel_anchor: Option<usize>,
    pub preview_sel_caret: Option<usize>,
    pub preview_focused: bool,
    pub quick_look_scroll_y: f32,
    pub settings_scroll_y: f32,
    pub sidebar_scroll_y: f32,
    pub workspace_rows: [std::cell::RefCell<luma_ui::SideNavRow>; 3],
    pub printer_nav_row: std::cell::RefCell<luma_ui::SideNavRow>,
    pub pending_auto_rename: bool,
    #[cfg(windows)]
    pub text_info: crate::fulltext::Overview,
    pub text_busy: bool,
    pub text_serial:u64,
    pub text_poll:Option<u64>,
    pub text_clear:bool,
    pub index_storage: Option<crate::index_storage::Storage>,
    pub index_busy: bool,
    pub index_info: Option<(Vec<crate::index_daemon::VolumeIndexInfo>, Vec<char>)>,
    pub settings_scrollbar:std::cell::RefCell<luma_ui::ScrollBar>,
    pub restore_tabs:bool,
    pub share_controls:std::cell::RefCell<luma_ui::preference_group::PreferenceGroup>,
    pub preferences:std::cell::RefCell<luma_ui::preference_group::PreferenceGroup>,
    pub settings_tab: SettingsTab,
    pub settings_indicator:luma_ui::SlideIndicator,
    pub ctx_menu_cfg: ContextMenuConfig,
    pub shell_ext_catalog: ShellExtCatalog,
    pub active_ext_verbs: Vec<ShellExtEntry>,
    menu_placement: Vec<(String, shell_protocol::menu_policy::MenuPlacement)>,
    menu_group_sources: Vec<ShellExtEntry>,
    menu_initial_count: usize,
    pub ctx_menu_session_id: u64,
    pub ctx_menu_primary_is_dir: bool,
    pub ctx_menu_locked_win_pos: Option<(u64, i32, i32, bool)>,
    pub ctx_menu_target_path: Option<String>,
    pub ctx_menu_target: Option<MenuTarget>,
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
    pub conflicts: std::collections::VecDeque<ConflictPromptUi>,
    pub transfer_history: crate::transfer_report::History,
    pub menu_device: Option<std::sync::Weak<crate::transfer_report::DeviceTask>>,
    pub menu_cloud: Option<std::sync::Weak<crate::cloud::Task>>,
    pub device_task: crate::transfer_report::DeviceSlot,
    pub cloud_task: crate::cloud::Active,
    pub conflict_dialog: luma_ui::LumaDialog,
    pub indexing_warming_hint: bool,
    pub toast_message: Option<String>,
    /// Q16-P1: iOS-style cursor-anchored context menu expand/collapse spring.
    pub ctx_menu_anim: shell_core::anim::PopupOriginAnim,
    /// Q16-P1: Level-2 submenu arrow-anchored circular expand/collapse spring.
    pub submenu_anim: shell_core::anim::PopupOriginAnim,
    pending_submenu: Option<MenuChild>,
    /// Q16-P1: FL-Studio-style status bar contextual hint text & diagonal-up reveal spring.
    pub hint_text: String,
    pub hint_anim: shell_core::anim::SpringValue,
    /// Q16-P2: Smooth panel width transitions (220-240ms cubic-bezier(0.2,0,0,1), instant snap when OS animations off).
    pub sidebar_width_anim: shell_core::anim::TimedAnim,
    pub toolbar_width: f32,
    pub preview_width_anim: shell_core::anim::TimedAnim,
    /// Q16-P2: Smooth dual-pane split transition (0.0 = single pane, 1.0 = 50/50 dual pane, 240ms).
    pub dual_split_anim: shell_core::anim::TimedAnim,
    /// Q16-P2: Shared-axis directory navigation transition (forward +1 / back -1, 210ms).
    pub nav_axis_anim: shell_core::anim::SharedAxisAnim,
    /// Depth-aware directory fly-in direction: +1 shallow->deep (back-to-front), -1 deep->shallow (front-to-back), 0 same depth.
    pub nav_transition_dir: i8,
    /// r175: Defers `nav_axis_anim` until `PaneLoaded` delivers the real entries so the slide never hitches mid-flight.
    pub pending_nav_anim: Option<(i8, bool)>,
    /// Q16-P2: View mode cross-fade + 0.97->1.0 scale transition (200ms).
    pub view_switch_anim: shell_core::anim::SharedAxisAnim,
    /// r137 P0 #3: Previous ViewStyle rendered fading out (1.0 -> 0.0) during true two-layout cross-fade.
    pub prev_view_style: Option<ViewStyle>,
    /// r137 P1 #2: Keeps floating context menu visible while shrinking to origin over 120ms on Esc.
    pub closing_ctx_menu: bool,
    /// Keeps QuickLook modal visible while smoothly animating closed (1.0 -> 0.0) back toward origin.
    pub closing_quicklook: bool,
    /// Q16-P2: This PC drive cards staggered entrance (220ms ease-out).
    pub this_pc_cards_anim: shell_core::anim::TimedAnim,
    /// Q16-P2: Modal/dialog origin-anchored scale-in/out animation (160ms enter / 120ms exit).
    pub modal_anim: shell_core::anim::PopupOriginAnim,
    /// r131 P1: 140ms smooth micro-interaction hover interpolation map (keyed by control rect hash; 0% idle CPU when settled).
    pub hover_blend: HashMap<u64, f32>,
    pub active_hover_key: Option<u64>,
    pub tile_motion: luma_ui::HoverDeck<(PaneId, usize)>,
    /// Q16-P3: Edge overscroll rubber-band damping (`+-28 DIP` max) for left/right panes and secondary scrollables.
    pub overscroll_left: shell_core::anim::OverscrollRubberBand,
    pub overscroll_right: shell_core::anim::OverscrollRubberBand,
    pub overscroll_sidebar: shell_core::anim::OverscrollRubberBand,
    pub overscroll_preview: shell_core::anim::OverscrollRubberBand,
    pub overscroll_quick_look: shell_core::anim::OverscrollRubberBand,
    pub overscroll_settings: shell_core::anim::OverscrollRubberBand,
    pub overscroll_col_chooser: shell_core::anim::OverscrollRubberBand,
    /// Q16-P3: Dynamic auto-expand scrollbar blend (`0.0` thin 5 DIP -> `1.0` active 8.5 DIP, 140ms).
    pub scrollbar_expand_left: shell_core::anim::TimedAnim,
    pub scrollbar_expand_right: shell_core::anim::TimedAnim,
    pub scrollbar_expand_sidebar: shell_core::anim::TimedAnim,
    pub scrollbar_dragging_pane: Option<PaneId>,
    pub sidebar_scrollbar_dragging: bool,
    /// Q16-P3: FLIP list reorder / create / delete fly-in animation (200ms, auto-disabled for >80 rows).
    pub reorder_anim: shell_core::anim::TimedAnim,
    pub row_prev_y: HashMap<String, f32>,
    /// r174: In-place row collapse + particle dissolve VFX on delete (0% CPU when empty).
    pub delete_fx: Vec<DeleteDissolveFx>,
    /// r134: Windows-style sidebar drive & subfolder tree expansion state (multi-level up to depth 4).
    pub sidebar_expanded_dirs: HashSet<String>,
    pub sidebar_dir_children: HashMap<String, Vec<(String, String)>>,
    pub sidebar_tree_anim: HashMap<String, shell_core::anim::TimedAnim>,
    /// r136: Stack of recently closed tabs `(left_path, right_path, dual_pane)` for Ctrl+Shift+T restore (max 16).
    pub closed_tabs_history: Vec<(String, String, bool, PaneId)>,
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
    pub tab_slides:luma_ui::tab_bar::TabSlides,
    pub drag_tab_idx: Option<usize>,
    pub drag_tab_offset_x: f32,
    /// True when main window was hidden during an active transfer so process auto-exits on finish.
    pub main_hidden_for_transfer: bool,
    pub input_focus: InputFocus,
    pub suggestions: crate::daily::Suggestions,
    pub address_input: TextInputState,
    pub search_input: TextInputState,
    pub rename_target_path: Option<PathBuf>,
    pub rename_input: TextInputState,
    pub drag_visual: Option<DragVisualState>,
    pub marquee_box: Option<(PaneId, f32, f32, f32, f32)>,
    pub clipboard_paths: Vec<PathBuf>,
    pub clipboard_cut: bool,
    pub system_clipboard_has_files: bool,
    pub last_undo_label: Option<String>,
    pub last_redo_label: Option<String>,
    pub is_maximized: bool,
    pub breadcrumb_scroll_x: f32,
    pub ripples: luma_ui::RipplePool,
}

impl LumaFilesState {
    pub fn new(initial_path: String) -> Self {
        let right_default = initial_path.clone();
        Self {
            tabs: vec![TabState::new(1, initial_path, right_default, false)],
            active_tab_idx: 0,
            next_tab_id: 2,
            default_view: ViewStyle::Details,
            folder_templates: HashMap::new(),
            template_views: HashMap::new(),
            folder_view_overrides: std::collections::HashMap::new(),
            item_aliases: std::collections::HashMap::new(),
            alias_editing: false,
            compact_rows: true,
            show_nav_pane: true,
            show_checkboxes: false,
            single_click:false,
            hover_select:false,
            hide_recent: false,
            icons_only: false,
            show_extensions: true,
            show_hidden: false,
            show_system: false,
            sort_field: SortField::Name,
            sort_asc: true,
            group_by: GroupByField::None,
            collapsed_groups: HashSet::new(),
            visible_cols: VisibleColumns::default(),
            col_widths: DetailsColumnWidths::default(),
            column_order: Vec::new(),
            header: Default::default(),
            header_pane: PaneId::Left,
            extra_columns: Vec::new(),
            extra_col_widths: HashMap::new(),
            recursive_folder_sizes: false,
            col_chooser: Default::default(),
            col_generation: 0,
            col_chooser_search: TextInputState::default(),
            col_chooser_scroll_y: 0.0,
            preview_open: true,
            details_mode: false,
            startup: 0,
            motion_level: MotionLevel::Full,
            device_folds:Default::default(),sidebar_folds:Default::default(),
            pending_dirs:Default::default(),tree_seq:0,control_press:Default::default(),
            quick_access_collapsed: false,
            this_pc_collapsed: false,
            tags_collapsed: false,
            tag_filter: None,
            tags: HashMap::new(),
            tag_catalog: Default::default(),
            layouts:Default::default(), quick:Default::default(),
            sidebar_places: Vec::new(),
            sidebar_generation: 0,
            sidebar_drives: Vec::new(),
            active_popup: ActivePopup::None,
            open_with: None,
            open_with_grid: false,
            properties_modal: None,
            property_summary: None,
            cross_vol_backups: Vec::new(),
            cross_vol_confirm_discard_id: None,
            cross_vol_page: 0,
            hovered_tooltip: None,
            preview: PreviewContentUi::Empty,
            registered_preview: None,
            media:Default::default(),
            preview_gen: 0,
            preview_epoch: Default::default(),
            next_req_gen: 1,
            address_submit_seq: 0,
            address_pending: None,
            delete_confirm_seq: 0,
            delete_prepare: None,
            delete_pending: None,
            delete_report: None,
            sheet_cursor: Default::default(),
            sheet_grids: Default::default(),
            page_view: Default::default(),
            document_pagers: Default::default(),
            preview_pdf_page: 0,
            preview_scroll_y: 0.0,
            preview_scroll_target_y: 0.0,
            preview_sel_anchor: None,
            preview_sel_caret: None,
            preview_focused: false,
            quick_look_scroll_y: 0.0,
            settings_scroll_y: 0.0,
            sidebar_scroll_y: 0.0,
            workspace_rows: std::array::from_fn(|_| std::cell::RefCell::new(luma_ui::SideNavRow::new())),
            printer_nav_row: std::cell::RefCell::new(luma_ui::SideNavRow::new()),
            pending_auto_rename: false,
            #[cfg(windows)]
            text_info:Default::default(),
            text_busy:false,text_serial:0,text_poll:None,text_clear:false,
            index_storage:None,
            index_busy:false,
            index_info:None,
            settings_scrollbar:Default::default(),
            restore_tabs:true,
            share_controls:Default::default(),
            preferences:Default::default(),
            settings_tab: SettingsTab::General,
            settings_indicator:luma_ui::SlideIndicator::new(0.,1.),
            ctx_menu_cfg: ContextMenuConfig::default(),
            shell_ext_catalog: ShellExtCatalog::default(),
            active_ext_verbs: Vec::new(),
            menu_placement: Vec::new(),
            menu_group_sources: Vec::new(),
            menu_initial_count: 0,
            ctx_menu_session_id: 0,
            ctx_menu_primary_is_dir: false,
            ctx_menu_locked_win_pos: None,
            ctx_menu_target_path: None,
            ctx_menu_target: None,
            ctx_menu_scroll_y: 0.0,
            ctx_menu_screen_pos: None,
            ctx_scope_tab: CtxScopeTab::File,
            hover_pos: (-1.0, -1.0),
            pressed_pos: None,
            kb_focus_idx: None,
            quick_look_hold_mode: false,
            batch_progress: None,
            conflicts: Default::default(),
            transfer_history: Default::default(),
            menu_device: None,
            menu_cloud: None,
            device_task: Default::default(),
            cloud_task: Default::default(),
            conflict_dialog: Default::default(),
            indexing_warming_hint: false,
            toast_message: None,
            ctx_menu_anim: shell_core::anim::PopupOriginAnim::closed(),
            submenu_anim: shell_core::anim::PopupOriginAnim::closed(),
            pending_submenu: None,
            hint_text: String::new(),
            hint_anim: shell_core::anim::SpringValue::snappy(1.0),
            sidebar_width_anim: shell_core::anim::TimedAnim::new(196.0),
            toolbar_width: 0.,
            preview_width_anim: shell_core::anim::TimedAnim::new(268.0),
            dual_split_anim: shell_core::anim::TimedAnim::new(0.0),
            nav_axis_anim: shell_core::anim::SharedAxisAnim::settled(),
            nav_transition_dir: 0,
            pending_nav_anim: None,
            view_switch_anim: shell_core::anim::SharedAxisAnim::settled(),
            prev_view_style: None,
            closing_ctx_menu: false,
            closing_quicklook: false,
            this_pc_cards_anim: shell_core::anim::TimedAnim::new(1.0),
            modal_anim: shell_core::anim::PopupOriginAnim::closed(),
            hover_blend: HashMap::new(),
            active_hover_key: None,
            tile_motion: Default::default(),
            overscroll_left: shell_core::anim::OverscrollRubberBand::rest(),
            overscroll_right: shell_core::anim::OverscrollRubberBand::rest(),
            overscroll_sidebar: shell_core::anim::OverscrollRubberBand::rest(),
            overscroll_preview: shell_core::anim::OverscrollRubberBand::rest(),
            overscroll_quick_look: shell_core::anim::OverscrollRubberBand::rest(),
            overscroll_settings: shell_core::anim::OverscrollRubberBand::rest(),
            overscroll_col_chooser: shell_core::anim::OverscrollRubberBand::rest(),
            scrollbar_expand_left: shell_core::anim::TimedAnim::new(0.0),
            scrollbar_expand_right: shell_core::anim::TimedAnim::new(0.0),
            scrollbar_expand_sidebar: shell_core::anim::TimedAnim::new(0.0),
            scrollbar_dragging_pane: None,
            sidebar_scrollbar_dragging: false,
            reorder_anim: shell_core::anim::TimedAnim::new(1.0),
            row_prev_y: HashMap::new(),
            delete_fx: Vec::new(),
            sidebar_expanded_dirs: HashSet::new(),
            sidebar_dir_children: HashMap::new(),
            sidebar_tree_anim: HashMap::new(),
            closed_tabs_history: Vec::new(),
            addr_shake_anim: shell_core::anim::TimedAnim::new(1.0),
            drag_pendulum: shell_core::anim::PendulumState::rest(),
            toast_anim: shell_core::anim::TimedAnim::new(1.0),
            skeleton_phase: 0.0,
            tab_scroll_x: 0.0,
            tab_slides: Default::default(),
            drag_tab_idx: None,
            drag_tab_offset_x: 0.0,
            main_hidden_for_transfer: false,
            input_focus: InputFocus::None,
            suggestions: Default::default(),
            address_input: TextInputState::default(),
            search_input: TextInputState::default(),
            rename_target_path: None,
            rename_input: TextInputState::default(),
            drag_visual: None,
            marquee_box: None,
            clipboard_paths: Vec::new(),
            clipboard_cut: false,
            system_clipboard_has_files: false,
            last_undo_label: None,
            last_redo_label: None,
            is_maximized: false,
            breadcrumb_scroll_x: f32::INFINITY,
            ripples: luma_ui::RipplePool::default(),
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
    pub fn spawn_delete_dissolve(&mut self, rects: &[(f32, f32, f32, f32)], permanent: bool) {
        if self.motion_level == MotionLevel::Off || rects.is_empty() {
            return;
        }
        let dur = if self.motion_level == MotionLevel::Reduced { 0.18 } else { 0.34 };
        for (ri, &(l, t, r, b)) in rects.iter().take(12).enumerate() {
            let w = (r - l).max(24.0);
            let h = (b - t).max(16.0);
            let cy = (t + b) * 0.5;
            let count = 14usize;
            let mut particles = Vec::with_capacity(count);
            for pi in 0..count {
                let seed = ((ri as u32).wrapping_mul(2654435761) ^ (pi as u32).wrapping_mul(2246822519)).wrapping_add(1013904223);
                let u1 = ((seed & 0xFFFF) as f32) / 65535.0;
                let u2 = (((seed >> 16) & 0xFFFF) as f32) / 65535.0;
                let frac = (pi as f32 + 0.5) / (count as f32);
                let px = l + w * (0.04 + frac * 0.86) + (u1 - 0.5) * 14.0;
                let py = cy + (u2 - 0.5) * (h * 0.65);
                let vx = (u1 - 0.5) * 78.0 + (frac - 0.5) * 32.0;
                let vy = -24.0 - u2 * 64.0;
                let size = 2.0 + (u1 * 2.4);
                particles.push(DeleteParticle { x: px, y: py, vx, vy, size });
            }
            self.delete_fx.push(DeleteDissolveFx {
                rect: (l, t, r, b),
                t: 0.0,
                duration: dur,
                permanent,
                particles,
            });
        }
    }

    pub fn trigger_nav_anim(&mut self, dir: i8, is_this_pc: bool) {
        self.nav_transition_dir = dir.clamp(-1, 1);
        self.nav_axis_anim.trigger(self.nav_transition_dir, 260.0);
        self.overscroll_left = shell_core::anim::OverscrollRubberBand::rest();
        self.overscroll_right = shell_core::anim::OverscrollRubberBand::rest();
        if is_this_pc {
            self.this_pc_cards_anim.restart_entrance(240.0);
        } else {
            self.this_pc_cards_anim.snap(1.0);
        self.scrollbar_expand_left.snap(0.0);
        self.scrollbar_expand_right.snap(0.0);
        self.scrollbar_expand_sidebar.snap(0.0);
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

    // 保存主选项在前、其余项按视图数据顺序排列的完整选区。
    pub fn menu_selection(&self, primary_dir: Option<bool>) -> Option<(Vec<String>, Vec<bool>)> {
        let p = self.current_tab().active();
        if !self.ctx_menu_cfg.load_shell_extensions || p.selected_paths.is_empty() || p.selected_paths.len() > 64
            || p.current_path.starts_with("shell:") && !p.current_path.eq_ignore_ascii_case("shell:ThisPc")
            || p.current_path.starts_with("archive://")
        {
            return None;
        }
        let primary = p.primary_selected.as_ref()?;
        if !p.selected_paths.contains(primary) { return None; }
        let primary_dir = primary_dir.or_else(|| {
            let pos = p.selection_anchor?;
            p.layouts.try_borrow().ok()?.iter().find_map(|layout| {
                if pos >= layout.count() { return None; }
                let row = p.entries.get(layout.original(pos))?;
                (row.full_path.as_os_str() == std::ffi::OsStr::new(primary)).then_some(row.is_dir)
            })
        });
        let mut paths = vec![primary.clone()];
        let mut dirs = vec![primary_dir.unwrap_or_default()];
        let mut found = primary_dir.is_some();
        if !found || p.selected_paths.len() > 1 {
            for row in &p.entries {
                if row.full_path.as_os_str() == std::ffi::OsStr::new(primary) {
                    dirs[0] = row.is_dir;
                    found = true;
                } else if p.selected_paths.len() > 1 && let Some(path) = row.full_path.to_str()
                    && p.selected_paths.contains(path)
                {
                    paths.push(path.to_owned());
                    dirs.push(row.is_dir);
                }
                if found && paths.len() == p.selected_paths.len() { break; }
            }
        }
        (found && paths.len() == p.selected_paths.len()).then_some((paths, dirs))
    }

    pub fn capture_menu_target(&mut self, pane: PaneId, primary_dir: bool, modifiers: u8) -> Option<MenuTarget> {
        let target = MenuTarget::capture(self, pane, primary_dir, modifiers);
        self.ctx_menu_target = target.clone();
        target
    }

    pub fn menu_target_snapshot(&self) -> Option<&MenuTarget> {
        self.ctx_menu_target.as_ref()
    }

    pub fn menu_targets_match(&self, session: u64, tab: u64, pane: PaneId, request: u64, paths: &[String]) -> bool {
        if let Some(target) = &self.ctx_menu_target {
            if target.session != session || target.tab != tab || target.pane != pane
                || target.request != request
            {
                return false;
            }
            if paths.is_empty() {
                return target.items.is_empty() && target.matches_state(self);
            }
            if target.primary != paths[0] || target.items.len() != paths.len() {
                return false;
            }
            let same_set = paths.iter().all(|path| target.items.iter().any(|item| &item.path == path));
            return same_set && target.matches_state(self);
        }
        let t = self.current_tab();
        let p = t.pane(pane);
        self.ctx_menu_session_id == session && t.id == tab && t.active_pane == pane
            && p.active_request_id == request && !self.closing_ctx_menu && self.ctx_menu_cfg.load_shell_extensions
            && matches!(self.active_popup, ActivePopup::ContextMenu { pane: id, .. } if id == pane)
            && !paths.is_empty() && paths.first() == self.ctx_menu_target_path.as_ref()
            && paths.first() == p.primary_selected.as_ref() && paths.len() == p.selected_paths.len()
            && paths.iter().all(|path| p.selected_paths.contains(path))
    }

    pub fn menu_has_command(&self, command: &str) -> bool {
        use shell_protocol::menu_policy::MenuOption;
        if command.is_empty() || self.closing_ctx_menu || !self.ctx_menu_cfg.load_shell_extensions {
            return false;
        }
        let ActivePopup::ContextMenu { submenu, .. } = self.active_popup else { return false };
        let scope = self.ctx_menu_target.as_ref().map_or("file", |target| target.scope);
        self.active_ext_verbs.iter().enumerate().any(|(i, entry)| {
            if !self.ctx_menu_cfg.is_ext_enabled_for(&entry.id, &entry.label, scope) {
                return false;
            }
            (entry.sub_items.is_empty() && entry.command == command)
                || (self.submenu_anim.opening && submenu == Some(FileCtxSubmenu::ExtSub(i))
                    && entry.sub_items.iter().any(|sub| {
                        if sub.command != command { return false; }
                        let child = MenuOption::new(scope, &entry.label, &entry.id).child(&sub.label);
                        !self.ctx_menu_cfg.disabled_shell_ext_ids.iter()
                            .any(|id| child.matches(id) || id.eq_ignore_ascii_case(sub.command.trim()))
                    }))
        })
    }

    fn clear_menu_extension_items(&mut self) {
        self.active_ext_verbs.clear();
        self.menu_placement.clear();
        self.menu_group_sources.clear();
        self.menu_initial_count = 0;
    }

    fn drop_stale_menu_target(&mut self) {
        if self.ctx_menu_target.as_ref().is_some_and(|target| target.session != self.ctx_menu_session_id) {
            self.ctx_menu_target = None;
        }
    }

    pub fn clear_menu_extensions(&mut self) {
        self.clear_menu_extension_items();
        self.ctx_menu_target = None;
    }

    pub fn background_supports_extensions(&self, pane: PaneId) -> bool {
        let path = &self.current_tab().pane(pane).current_path;
        self.ctx_menu_cfg.load_shell_extensions && std::path::Path::new(path).is_absolute()
            && !crate::shell_ext::is_drive_root(path)
            && !is_archive_virtual_path(path)
            && !path.get(..6).is_some_and(|prefix| prefix.eq_ignore_ascii_case("shell:"))
    }

    pub fn begin_background_menu(&mut self, pane: PaneId) {
        let eligible = self.background_supports_extensions(pane);
        let items = if eligible { self.shell_ext_catalog.background.clone() } else { vec![] };
        let count = self.begin_menu_extensions("bg", items);
        tracing::debug!(target: "luma_files::menu", eligible, count, "background menu");
    }

    pub fn begin_menu_extensions(&mut self, scope: &str, items: Vec<ShellExtEntry>) -> usize {
        self.clear_menu_extension_items();
        self.drop_stale_menu_target();
        self.menu_initial_count = self.append_menu_extensions(scope, items);
        self.menu_initial_count
    }

    pub fn merge_live_extensions(&mut self, scope: &str, items: Vec<ShellExtEntry>, unlocked: bool) -> usize {
        let added = self.append_menu_extensions(scope, items);
        // 未交互时按 Shell 锚点编排，已有指针或键盘目标后不挪动热区。
        if unlocked && self.ctx_menu_cfg.extension_layout != "bottom" {
            self.menu_initial_count = self.menu_placement.len();
        }
        added
    }

    pub fn arranged_menu(&self, builtins: &[(&str, bool)]) -> (Vec<(bool, usize, bool)>, usize) {
        let visible = if self.ctx_menu_cfg.load_shell_extensions { self.menu_placement.as_slice() } else { &[] };
        let fixed = self.menu_initial_count.min(visible.len());
        let mut rows = self.ctx_menu_cfg.arrange(builtins, &visible[..fixed]);
        let mut after = rows.last().is_some_and(|&(ext, i, _)| ext && visible[i].1.after);
        for (i, (_, pos)) in visible.iter().enumerate().skip(fixed) {
            rows.push((true, i, !rows.is_empty() && (i == 0 || after || pos.before)));
            after = pos.after;
        }
        (rows, builtins.len() + fixed)
    }

    pub fn append_menu_extensions(&mut self, scope: &str, mut items: Vec<ShellExtEntry>) -> usize {
        use shell_protocol::menu_policy::MenuOption;
        use crate::shell_ext::{same_action, ShellExtSubItem};
        if scope == "file" && !self.ctx_menu_primary_is_dir
            && self.current_tab().active().selected_paths.len() == 1
            && self.ctx_menu_target_path.as_deref().and_then(|p| std::path::Path::new(p).extension())
                .and_then(|ext| ext.to_str()).is_some_and(|ext| matches!(ext.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg" | "bmp" | "webp"))
        {
            crate::shell_ext::merge_wallpaper_action(&mut items);
        }
        crate::shell_ext::apply_options(&self.ctx_menu_cfg, scope, &mut items);
        let before = self.active_ext_verbs.len();
        let mut unique = Vec::with_capacity(items.len());
        let mut carry = false;
        for mut item in items {
            if self.active_ext_verbs.iter().chain(&self.menu_group_sources).chain(&unique)
                .any(|e| same_action(e, &item)) {
                carry |= item.placement.before || item.placement.after;
                continue;
            }
            item.placement.before |= std::mem::take(&mut carry);
            unique.push(item);
        }
        let mode = self.ctx_menu_cfg.extension_layout.as_str();
        let mut groups = HashMap::<(&str, &str), Vec<usize>>::new();
        if mode != "custom" {
            for (i, item) in unique.iter().enumerate() {
                if item.sub_items.is_empty() && !item.command.is_empty()
                    && let Some((id, name)) = &item.placement.app
                    && !id.is_empty() && !name.trim().is_empty()
                {
                    let anchor = if mode == "system" { item.placement.anchor.as_str() } else { "" };
                    groups.entry((id, anchor)).or_default().push(i);
                }
            }
        }
        let groups: Vec<_> = groups.into_values().filter(|indexes| indexes.len() > 1).collect();
        let mut grouped = HashMap::new();
        let mut taken = HashSet::new();
        for indexes in groups {
            let first = indexes[0];
            let mut parent = unique[first].clone();
            let Some((_, title)) = &parent.placement.app else { continue };
            parent.label = title.clone();
            parent.command = format!("luma-group:{}", before + first);
            let mut after = false;
            for index in indexes {
                let src = &unique[index];
                parent.sub_items.push(ShellExtSubItem {
                    label: src.label.clone(),
                    command: src.command.clone(),
                    separator_before: index != first && (after || src.placement.before),
                });
                after = src.placement.after;
                taken.insert(index);
            }
            parent.placement.after = after;
            grouped.insert(first, parent);
        }
        for (i, mut item) in unique.into_iter().enumerate() {
            if taken.contains(&i) {
                item.icon_bgra = None;
                self.menu_group_sources.push(item);
                let Some(parent) = grouped.remove(&i) else { continue };
                item = parent;
            }
            let id = MenuOption::new(scope, &item.label, &item.id).id();
            self.menu_placement.push((id, item.placement.clone()));
            self.active_ext_verbs.push(item);
        }
        self.active_ext_verbs.len() - before
    }

    pub fn reset_submenu(&mut self) {
        self.pending_submenu = None;
        self.submenu_anim = shell_core::anim::PopupOriginAnim::closed();
    }

    pub(crate) fn current_submenu(&self) -> Option<MenuChild> {
        match self.active_popup {
            ActivePopup::ContextMenu { submenu, .. } => submenu.map(MenuChild::File),
            ActivePopup::BlankContextMenu { submenu, .. } => submenu.map(MenuChild::Blank),
            _ => None,
        }
    }

    fn present_submenu(&mut self, next: Option<MenuChild>) {
        let reversing = next == self.current_submenu() && self.submenu_anim.active && !self.submenu_anim.opening;
        self.pending_submenu = None;
        match (&mut self.active_popup, next) {
            (ActivePopup::ContextMenu { submenu, .. }, Some(MenuChild::File(child))) => *submenu = Some(child),
            (ActivePopup::BlankContextMenu { submenu, .. }, Some(MenuChild::Blank(child))) => *submenu = Some(child),
            (ActivePopup::ContextMenu { submenu, .. }, None) => *submenu = None,
            (ActivePopup::BlankContextMenu { submenu, .. }, None) => *submenu = None,
            _ => return,
        }
        if next.is_some() {
            if !reversing { self.submenu_anim.active = false; }
            self.submenu_anim.open_from(0., 0.);
            if self.motion_level as u8 == 0 {
                self.submenu_anim.progress.snap(1.);
                self.submenu_anim.active = false;
            }
        } else {
            self.reset_submenu();
        }
    }

    // 保留退场内容，重新指向原项时反向展开。
    pub fn request_submenu(&mut self, next: Option<MenuChild>) -> bool {
        if self.closing_ctx_menu { return false; }
        let current = self.current_submenu();
        let target = if self.submenu_anim.opening { current } else { self.pending_submenu };
        if target == next { return false; }
        if current.is_none() || current == next || self.motion_level as u8 == 0
            || shell_core::anim::effective_motion_level() == 0 {
            self.present_submenu(next);
        } else {
            self.pending_submenu = next;
            if self.submenu_anim.opening { self.submenu_anim.close_to_origin(); }
            if !self.submenu_anim.active { self.present_submenu(next); }
        }
        tracing::debug!(opening=self.submenu_anim.opening, queued=self.pending_submenu.is_some(), "files submenu transition");
        true
    }

    pub fn step_submenu(&mut self, dt: f32) -> bool {
        let active = self.submenu_anim.active;
        self.submenu_anim.step(dt);
        if !self.submenu_anim.opening && !self.submenu_anim.active && !self.closing_ctx_menu
            && self.current_submenu().is_some() {
            self.present_submenu(self.pending_submenu);
        }
        active || self.submenu_anim.active
    }

    // 菜单按行命中，任务结束后保留禁用行，不把点击转交下一批。
    fn capture_transfer_actions(&mut self, popup: &ActivePopup) {
        if *popup == ActivePopup::MoreMenu {
            self.menu_device = self.device_task.active().as_ref().map(std::sync::Arc::downgrade);
            self.menu_cloud = self.cloud_task.0.upgrade().as_ref().map(std::sync::Arc::downgrade);
        }
    }

    pub fn open_popup(&mut self, popup: ActivePopup) {
        self.capture_transfer_actions(&popup);
        if popup == ActivePopup::QuickLookModal && self.active_popup != popup {
            self.page_view = Default::default();
            self.modal_anim.active = false;
        }
        if popup.uses_panel_motion() {
            if self.active_popup != popup { self.ctx_menu_anim.active = false; }
            self.ctx_menu_anim.open_from(0.,0.);
            tracing::debug!(target:"luma_files::popup",opening=true,"panel");
        }
        self.reset_submenu();
        self.closing_ctx_menu = false;
        self.closing_quicklook = false;
        self.active_popup = popup;
    }

    pub fn floating_anchor(&self) -> Option<(i32, i32)> {
        match self.active_popup {
            ActivePopup::ViewMenu | ActivePopup::SortMenu | ActivePopup::MoreMenu =>
                Some((self.ctx_menu_anim.origin_x.round() as i32, self.ctx_menu_anim.origin_y.round() as i32)),
            _ => self.active_popup.floating_anchor(),
        }
    }

    /// Opens an animated dropdown/context menu anchored at `(origin_x, origin_y)` (DIP),
    /// starting the smooth open spring (`ctx_menu_anim`) for scale + opacity reveal.
    pub fn open_animated_popup(&mut self, popup: ActivePopup, origin_x: f32, origin_y: f32) {
        self.capture_transfer_actions(&popup);
        self.reset_submenu();
        self.closing_ctx_menu = false;
        self.closing_quicklook = false;
        if self.active_popup != popup { self.ctx_menu_anim.active = false; }
        self.active_popup = popup;
        self.ctx_menu_anim.open_from(origin_x, origin_y);
    }

    /// Smoothly closes `QuickLookModal` by animating `modal_anim` from `1.0 -> 0.0` back toward origin.
    /// If effective motion level is 0, closes immediately without animation.
    pub fn close_quicklook(&mut self) {
        self.quick_look_hold_mode = false;
        let eff_ml = shell_core::anim::effective_motion_level().min(self.motion_level as u8);
        if eff_ml == 0 {
            self.closing_quicklook = false;
            if self.active_popup == ActivePopup::QuickLookModal {
                self.active_popup = ActivePopup::None;
            }
            self.modal_anim.progress.snap(0.0);
            self.modal_anim.active = false;
            return;
        }
        if self.active_popup == ActivePopup::QuickLookModal {
            if !self.closing_quicklook {
                self.closing_quicklook = true;
                self.modal_anim.close_to_origin();
                if !self.modal_anim.active {
                    self.closing_quicklook = false;
                    self.active_popup = ActivePopup::None;
                }
            }
        } else {
            self.closing_quicklook = false;
        }
    }

    /// Toggles a Windows Property System extra column (`System.*`) on or off.
    pub fn toggle_extra_column(&mut self, canonical_name: &str) -> bool {
        if let Some(pos) = self
            .extra_columns
            .iter()
            .position(|c| c.eq_ignore_ascii_case(canonical_name))
        {
            self.extra_columns.remove(pos);
            false
        } else {
            self.extra_columns.push(canonical_name.to_string());
            true
        }
    }

    /// Completes a pending context-menu close animation without clobbering any
    /// non-context-menu modal that may have replaced it in the meantime.
    pub fn complete_ctx_menu_close(&mut self) {
        self.reset_submenu();
        self.closing_ctx_menu = false;
        if self.active_popup.is_animated_context_menu()
            || (self.active_popup.uses_panel_motion() && !self.ctx_menu_anim.opening) {
            if self.active_popup==ActivePopup::PropertiesModal {
                self.property_summary=None;
                self.properties_modal=None;
            }
            self.active_popup = ActivePopup::None;
            self.ctx_menu_target = None;
        }
    }

    /// 从指定位置展开弹窗，速览反向时沿用当前动画。
    pub fn trigger_modal_open(&mut self, origin_x: f32, origin_y: f32) {
        self.closing_quicklook = false;
        // 速览收起途中再次按空格，沿原轨迹返回，避免进度和缩放中心跳变。
        let anim = &mut self.modal_anim;
        if self.active_popup == ActivePopup::QuickLookModal && anim.active && !anim.opening {
            anim.open_from(anim.origin_x, anim.origin_y);
        } else {
            anim.active = false;
            anim.open_from(origin_x, origin_y);
        }
    }

    /// Immediately snaps all Q16-P2 animations to their settled targets (used on OS reduce-motion / startup).
    pub fn snap_all_ui_anims(&mut self) {
        self.tab_slides=Default::default();
        self.device_folds.snap();self.sidebar_folds.snap();
        self.header.snap();
        self.sidebar_width_anim.snap(if self.show_nav_pane { 196.0 } else { 0.0 });
        self.preview_width_anim.snap(if self.preview_open { 268.0 } else { 0.0 });
        self.dual_split_anim.snap(if self.current_tab().dual_pane { 1.0 } else { 0.0 });
        self.nav_axis_anim.progress = 1.0;
        self.nav_axis_anim.active = false;
        self.nav_transition_dir = 0;
        self.overscroll_left = shell_core::anim::OverscrollRubberBand::rest();
        self.overscroll_right = shell_core::anim::OverscrollRubberBand::rest();
        self.overscroll_sidebar = shell_core::anim::OverscrollRubberBand::rest();
        self.overscroll_preview = shell_core::anim::OverscrollRubberBand::rest();
        self.overscroll_quick_look = shell_core::anim::OverscrollRubberBand::rest();
        self.settings_indicator.snap(self.settings_tab as usize as f32,1.);
        self.overscroll_settings = shell_core::anim::OverscrollRubberBand::rest();
        self.overscroll_col_chooser = shell_core::anim::OverscrollRubberBand::rest();
        self.view_switch_anim.progress = 1.0;
        self.view_switch_anim.active = false;
        self.prev_view_style = None;
        if self.closing_ctx_menu {
            self.complete_ctx_menu_close();
            self.ctx_menu_anim = shell_core::anim::PopupOriginAnim::closed();
        } else if self.active_popup.is_animated_context_menu() || self.active_popup.uses_panel_motion() {
            self.ctx_menu_anim.progress.snap(1.);
            self.ctx_menu_anim.active = false;
            if !self.submenu_anim.opening { self.present_submenu(self.pending_submenu); }
            self.submenu_anim.progress.snap(if self.submenu_anim.opening { 1. } else { 0. });
            self.submenu_anim.active = false;
        }
        if self.active_popup == ActivePopup::OpenWithModal && self.open_with.as_ref().is_some_and(|m| m.chooser.closing) {
            self.active_popup = ActivePopup::None;
            self.open_with = None;
        }
        if self.closing_quicklook && self.active_popup == ActivePopup::QuickLookModal {
            self.active_popup = ActivePopup::None;
        }
        self.closing_quicklook = false;
        self.ripples.ripples.clear();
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

    pub fn control_press_t(&self,key:u64,pressed:bool)->f32{
        let mut deck=self.control_press.borrow_mut();
        if pressed{deck.set_pressed(Some(key));}
        deck.press_amount(key)
    }

    pub fn step_ui_anims(&mut self, dt_secs: f32) -> bool {
        let mut active = false;
        if self.pressed_pos.is_none(){self.control_press.get_mut().set_pressed(None);}
        active |= self.control_press.get_mut().tick(dt_secs);
        active |= self.tab_slides.tick(dt_secs);
        active |= self.device_folds.tick(dt_secs) | self.sidebar_folds.tick(dt_secs);
        active |= self.header.tick(dt_secs);
        active |= self.tile_motion.tick(dt_secs);
        if let Some(pm) = &mut self.properties_modal {
            active |= pm.template_indicator.tick(dt_secs);
            active |= pm.tab_indicator.tick(dt_secs);
        }
        active |= self.sidebar_width_anim.step(dt_secs);
        active |= self.settings_scrollbar.get_mut().tick(dt_secs);
        active |= self.media.tick(dt_secs);
        active |= self.preferences.get_mut().tick(dt_secs);
        active |= self.share_controls.get_mut().tick(dt_secs);
        active |= self.page_view.get_mut().tick(dt_secs);
        for pager in &mut self.document_pagers { active |= pager.get_mut().tick(dt_secs); }
        for grid in &mut self.sheet_grids{active |= grid.get_mut().tick(dt_secs); }
        active |= self.settings_indicator.tick(dt_secs);
        active |= self.suggestions.flyout.get_mut().tick(dt_secs);
        active |= self.suggestions.scroll.get_mut().tick(dt_secs);
        for row in self.quick.rows.iter_mut().chain(&mut self.suggestions.rows) { active |= row.get_mut().tick(dt_secs); }
        for row in &mut self.workspace_rows { active |= row.get_mut().tick(dt_secs); }
        active |= self.printer_nav_row.get_mut().tick(dt_secs);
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
        active |= self.conflict_dialog.step(dt_secs);
        if self.active_popup == ActivePopup::OpenWithModal && let Some(m) = self.open_with.as_mut() {
            active |= m.chooser.tick(dt_secs);
            if m.chooser.closing && !self.modal_anim.active {
                self.active_popup = ActivePopup::None;
                self.open_with = None;
            }
        }
        if self.closing_quicklook
            && (!self.modal_anim.active || self.modal_anim.progress.value <= 0.02)
        {
            self.closing_quicklook = false;
            self.modal_anim.progress.snap(0.0);
            self.modal_anim.active = false;
            if self.active_popup == ActivePopup::QuickLookModal {
                self.active_popup = ActivePopup::None;
            }
        }
        active |= self.overscroll_left.step(dt_secs);
        active |= self.overscroll_right.step(dt_secs);
        active |= self.overscroll_sidebar.step(dt_secs);
        active |= self.overscroll_preview.step(dt_secs);
        active |= self.overscroll_quick_look.step(dt_secs);
        active |= self.overscroll_settings.step(dt_secs);
        active |= self.overscroll_col_chooser.step(dt_secs);
        active |= self.scrollbar_expand_left.step(dt_secs);
        active |= self.scrollbar_expand_right.step(dt_secs);
        active |= self.scrollbar_expand_sidebar.step(dt_secs);
        if self.reorder_anim.step(dt_secs) {
            active = true;
        } else if !self.row_prev_y.is_empty() {
            self.row_prev_y.clear();
        }
        active |= self.drag_pendulum.step(dt_secs);
        active |= self.toast_anim.step(dt_secs);
        active |= self.addr_shake_anim.step(dt_secs);
        if self.ripples.tick(dt_secs) || self.ripples.is_animating() {
            active = true;
        }
        if !self.delete_fx.is_empty() {
            let damp = (1.0 - dt_secs * 3.2).clamp(0.75, 1.0);
            for fx in &mut self.delete_fx {
                fx.t = (fx.t + dt_secs / fx.duration.max(0.05)).min(1.0);
                for p in &mut fx.particles {
                    p.x += p.vx * dt_secs;
                    p.y += p.vy * dt_secs;
                    p.vx *= damp;
                    p.vy = p.vy * damp - 18.0 * dt_secs;
                }
            }
            self.delete_fx.retain(|fx| fx.t < 1.0);
            if !self.delete_fx.is_empty() {
                active = true;
            }
        }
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
        let tab = self.current_tab();
        let any_loading = tab.left.loading && tab.left.entries.is_empty()
            || (tab.dual_pane && tab.right.loading && tab.right.entries.is_empty());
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
        let row_h = if self.pane_view(self.current_tab().pane(pane_id)) == ViewStyle::Content {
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
    pub fn tree_branch<'a>(&'a self,items:&'a [(String,String)],depth:usize,amount:f32)->luma_ui::side_nav::TreeBranch<'a>{
        let mut branches=Vec::new();
        if depth<crate::navigation::MAX_DEPTH && amount>0. {
            for (i,(_,path)) in items.iter().enumerate() {
                let key=normalize_path_key(path);
                let progress=self.tree_progress(&key);
                if progress<=0. {continue}
                if let Some(kids)=self.sidebar_dir_children.get(&key){
                    let nested=self.sidebar_tree_anim.keys().chain(self.sidebar_expanded_dirs.iter())
                        .any(|k|k.strip_prefix(&key).is_some_and(|tail|tail.starts_with('\\')));
                    let branch=if nested {self.tree_branch(kids,depth+1,progress)}
                        else {luma_ui::side_nav::TreeBranch::new(kids,Vec::new(),progress)};
                    branches.push((i,branch));
                }
            }
        }
        luma_ui::side_nav::TreeBranch::new(items,branches,amount)
    }

    pub fn tree_progress(&self,key:&str)->f32{
        self.sidebar_tree_anim.get(key).map_or_else(||if self.sidebar_expanded_dirs.contains(key){1.}else{0.},|v|v.value.clamp(0.,1.))
    }

    pub fn toggle_sidebar_dir(&mut self,path:&str)->Option<(String,u64)>{
        let key=normalize_path_key(path);
        if self.pending_dirs.remove(&key).is_some(){return None}
        if self.sidebar_expanded_dirs.remove(&key) {
            let anim=self.sidebar_tree_anim.entry(key).or_insert_with(||shell_core::anim::TimedAnim::new(1.));
            anim.animate_to(0.,if self.motion_level==MotionLevel::Off{0.}else{175.},false);
            return None
        }
        if let Some(anim)=self.sidebar_tree_anim.get_mut(&key) && anim.active {
            anim.animate_to(1.,205.,false);
            self.sidebar_expanded_dirs.insert(key);
            return None
        }
        self.tree_seq=self.tree_seq.wrapping_add(1);
        self.pending_dirs.insert(key.clone(),self.tree_seq);
        Some((key,self.tree_seq))
    }

    pub fn finish_sidebar_dir(&mut self,key:String,request:u64,children:Vec<(String,String)>)->bool{
        if self.pending_dirs.get(&key)!=Some(&request){return false}
        self.pending_dirs.remove(&key);
        self.sidebar_dir_children.insert(key.clone(),children);
        self.sidebar_expanded_dirs.insert(key.clone());
        let anim=self.sidebar_tree_anim.entry(key).or_insert_with(||shell_core::anim::TimedAnim::new(0.));
        anim.animate_to(1.,if self.motion_level==MotionLevel::Off{0.}else{205.},false);
        true
    }

    /// Reopens the most recently closed tab (Ctrl+Shift+T), preserving dual-pane state & both paths.
    pub fn reopen_last_closed_tab(&mut self) -> Option<usize> {
        let (left_p, right_p, dual, active) = self.closed_tabs_history.pop()?;
        let new_idx = self.insert_tab_at(self.tabs.len(), left_p, right_p, dual, active);
        self.sync_panel_anim_targets();
        Some(new_idx)
    }

    /// Triggers 220ms damped horizontal address-bar shake on invalid path submission.
    pub fn trigger_addr_shake(&mut self) {
        self.addr_shake_anim.restart_entrance(220.0);
    }

    /// 让在途地址栏解析结果失效，用于切页、切窗格和后续提交。
    pub fn invalidate_address_submit(&mut self) {
        self.address_submit_seq = self.address_submit_seq.wrapping_add(1);
        self.address_pending = None;
    }

    /// 让在途身份快照和待确认的永久删除失效，用于切页、切窗格和后续请求。
    pub fn invalidate_delete_confirm(&mut self) {
        self.delete_confirm_seq = self.delete_confirm_seq.wrapping_add(1);
        self.delete_prepare = None;
        let pending = self.delete_pending.take().is_some();
        let report = self.delete_report.take().is_some();
        if (pending || report) && self.conflict_dialog.open {
            self.conflict_dialog.close();
            if self.active_popup == ActivePopup::ConflictModal {
                self.active_popup = ActivePopup::None;
            }
        }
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
        self.tab_slides.active() || self.control_press.borrow().is_animating() || self.device_folds.active() || self.sidebar_folds.active() || self.sidebar_tree_anim.values().any(|v|v.active) || self.header.animating() || self.sidebar_width_anim.active
            || self.settings_scrollbar.borrow().is_animating()
            || self.preferences.borrow().active()
            || self.share_controls.borrow().active()
            || self.page_view.borrow().active()
            || self.document_pagers.iter().any(|pager| pager.borrow().active())
            || self.sheet_grids.iter().any(|grid|grid.borrow().active())
            || self.settings_indicator.is_animating()
            || self.suggestions.flyout.borrow().is_animating()
            || self.suggestions.scroll.borrow().is_animating()
            || self.quick.rows.iter().chain(&self.suggestions.rows).any(|r| r.borrow().is_animating())
            || self.workspace_rows.iter().any(|r| r.borrow().is_animating())
            || self.printer_nav_row.borrow().is_animating()
            || self.preview_width_anim.active
            || self.dual_split_anim.active
            || self.nav_axis_anim.active
            || self.view_switch_anim.active
            || self.this_pc_cards_anim.active
            || self.properties_modal.as_ref().is_some_and(|p| p.template_indicator.is_animating() || p.tab_indicator.is_animating())
            || !self.modal_anim.progress.is_settled()
            || self.conflict_dialog.is_animating()
            || (self.active_popup == ActivePopup::OpenWithModal
                && self.open_with.as_ref().is_some_and(|m| m.chooser.is_animating()))
            || self.closing_quicklook
            || !self.ctx_menu_anim.progress.is_settled()
            || !self.submenu_anim.progress.is_settled()
            || self.overscroll_left.offset_dip.abs() > 0.1
            || self.overscroll_right.offset_dip.abs() > 0.1
            || self.overscroll_sidebar.offset_dip.abs() > 0.1
            || self.overscroll_preview.offset_dip.abs() > 0.1
            || self.overscroll_quick_look.offset_dip.abs() > 0.1
            || self.overscroll_settings.offset_dip.abs() > 0.1
            || self.overscroll_col_chooser.offset_dip.abs() > 0.1
    }

    pub fn clear_input_focus(&mut self) {
        if self.address_pending.is_some() {
            self.invalidate_address_submit();
        }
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
            InputFocus::ColumnChooserSearch => Some(&mut self.col_chooser_search),
            InputFocus::None => None,
        }
    }

    pub fn toggle_sidebar_group(&mut self, group: SidebarGroup) {
        match group {
            SidebarGroup::QuickAccess => self.quick_access_collapsed = !self.quick_access_collapsed,
            SidebarGroup::ThisPc => self.this_pc_collapsed = !self.this_pc_collapsed,
            SidebarGroup::Tags => self.tags_collapsed = !self.tags_collapsed,
        }
        let open=match group{SidebarGroup::QuickAccess=>!self.quick_access_collapsed,SidebarGroup::ThisPc=>!self.this_pc_collapsed,SidebarGroup::Tags=>!self.tags_collapsed};
        self.sidebar_folds.set(group,open,self.motion_level!=MotionLevel::Off);
    }

    pub fn tag_for_row(&self, row: &FileRow) -> Option<FileTag> {
        let key = normalize_path_key(&row.full_path.to_string_lossy());
        self.tags.get(&key).copied().or(row.tag)
    }

    pub fn install_tags(&mut self, store: crate::tags::Store) {
        let (catalog, bindings) = store.unpack();
        if self.tags == bindings && self.tag_catalog == catalog { return; }
        self.tags = bindings;
        self.tag_catalog = catalog;
        self.tag_filter = self.tag_filter.filter(|&t| self.tag_catalog.has(t));
        self.set_tag_for_paths(&[], None);
        if self.sort_field == SortField::Tag { self.resort_all_open_panes(); }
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
                pane.invalidate_layout();
                for row in &mut pane.entries {
                    let key = normalize_path_key(&row.full_path.to_string_lossy());
                    row.tag = self.tags.get(&key).copied();
                }
            }
        }
    }

    pub fn invalidate_layouts(&mut self) {
        for tab in &mut self.tabs {
            tab.left.invalidate_layout();
            tab.right.invalidate_layout();
        }
    }

    // 限制操作对象为当前视图中未折叠的选中行。
    pub fn select_unfinished_sources(&mut self) -> (usize, usize) {
        let wanted = self.transfer_history.unfinished_sources();
        let total = wanted.len();
        if total == 0 { return (0, 0); }
        let tab = self.current_tab();
        let active = tab.active_pane;
        let find = |side| {
            let pane = tab.pane(side);
            let layout = self.row_layout(pane, self.pane_view(pane));
            let mut first = None;
            let mut selected = HashSet::new();
            let mut visit = |i: usize| {
                let path = &pane.entries[i].full_path;
                if wanted.contains(path.as_path()) && let Some(text) = path.to_str() {
                    if first.is_none() { first = Some((i, text.to_owned())); }
                    selected.insert(text.to_owned());
                }
            };
            if layout.group != GroupByField::None && layout.device_sections.is_none() {
                for (_, item) in &layout.grouped {
                    if let DisplayItem::Row(i) = item { visit(*i); }
                }
            } else {
                for pos in 0..layout.count() { visit(layout.original(pos)); }
            }
            let (i, primary) = first?;
            Some((side, layout.position(i), primary, selected))
        };
        // 当前栏有匹配就留在原处，另一栏只在可见且当前栏无结果时检查。
        let found = find(active).or_else(|| if tab.dual_pane { find(active.other()) } else { None });
        let Some((side, anchor, primary, selected)) = found else { return (0, total); };
        if side != active { self.activate_pane(side); }
        let count = selected.len();
        let pane = self.current_tab_mut().active_mut();
        pane.selected_paths = selected;
        pane.primary_selected = Some(primary);
        pane.selection_anchor = anchor;
        self.kb_focus_idx = pane.selection_anchor;
        (count, total)
    }

    pub fn selection_for_action(&self, pane: &PaneState) -> Vec<PathBuf> {
        let style = self.pane_view(pane);
        if self.collapsed_groups.is_empty() {
            return pane.selected_visible(self.tag_filter, &self.tags);
        }
        let layout = self.row_layout(pane, style);
        if layout.device_sections.is_some() {
            return (0..layout.count()).filter_map(|i| {
                let path = &pane.entries[layout.original(i)].full_path;
                pane.selected_paths.contains(path.to_string_lossy().as_ref()).then(|| path.clone())
            }).collect();
        }
        if layout.group == GroupByField::None {
            return pane.selected_visible(self.tag_filter, &self.tags);
        }
        layout.grouped.iter().filter_map(|(_, entry)| {
            let DisplayItem::Row(i) = entry else { return None };
            let path = &pane.entries[*i].full_path;
            let key = path.to_string_lossy();
            (pane.selected_paths.contains(key.as_ref()) ||
                (pane.selected_paths.is_empty() && pane.primary_selected.as_deref() == Some(key.as_ref())))
                .then(|| path.clone())
        }).collect()
    }

    pub fn template_for(&self, path: &str, detected: FolderTemplate) -> FolderTemplate {
        if matches!(detected, FolderTemplate::Devices | FolderTemplate::RecycleBin) { return detected; }
        self.folder_templates.get(&normalize_path_key(path)).copied()
            .filter(|t| FolderTemplate::CHOICES.contains(&Some(*t))).unwrap_or(detected)
    }

    pub fn local_template(&self, pane: &PaneState) -> Option<FolderTemplate> {
        if pane.search_active || !std::path::Path::new(&pane.current_path).is_absolute() { return None; }
        let template = self.template_for(&pane.current_path, pane.active_template);
        FolderTemplate::CHOICES.contains(&Some(template)).then_some(template)
    }

    pub fn category_source(&self, pane: &PaneState) -> &'static str {
        if self.folder_templates.contains_key(&normalize_path_key(&pane.current_path)) { "手动指定" }
        else if detect_folder_template(&pane.current_path, &[]) != FolderTemplate::Generic { "按目录名识别" }
        else if pane.active_template == FolderTemplate::Generic { "未匹配专用类别" }
        else { "按文件类型识别" }
    }

    pub fn category_scope(&self, template: FolderTemplate) -> (usize, usize) {
        let current = normalize_path_key(&self.current_tab().active().current_path);
        let mut seen = std::collections::HashSet::new();
        let mut custom = 0;
        for tab in &self.tabs {
            for pane in std::iter::once(&tab.left).chain(tab.dual_pane.then_some(&tab.right)) {
                if self.local_template(pane) != Some(template) { continue; }
                let key = normalize_path_key(&pane.current_path);
                if key == current || seen.contains(&key) { continue; }
                if self.folder_view_overrides.contains_key(&key) || self.layouts.dirs.contains_key(&key) {
                    custom += 1;
                }
                seen.insert(key);
            }
        }
        (seen.len(), custom)
    }

    pub fn pane_view(&self, pane: &PaneState) -> ViewStyle {
        let key = normalize_path_key(&pane.current_path);
        if let Some(&view) = self.folder_view_overrides.get(&key) { return view; }
        if !pane.search_active && (pane.current_path.eq_ignore_ascii_case("shell:Libraries")
            || pane.current_path.eq_ignore_ascii_case("shell:Home")) { return ViewStyle::Tiles; }
        if let Some(view) = self.local_template(pane).and_then(|t| self.template_views.get(&t)) { return *view; }
        match self.template_for(&pane.current_path, pane.active_template) {
            FolderTemplate::Generic => self.default_view,
            template => template.default_view_style(),
        }
    }

    pub fn active_view(&self) -> ViewStyle {
        self.pane_view(self.current_tab().active())
    }

    pub fn device_grid(&self, rows: &RowLayout, width: f32) -> Option<luma_ui::device_grid::DeviceGrid> {
        use luma_ui::device_grid::{DeviceGrid, Section};
        let sections = rows.device_sections.as_ref()?;
        let folders = Section { label: "文件夹", folders: true,
            count: if rows.query.is_empty() && rows.tag.is_none() { self.sidebar_places.len() } else { 0 },
            collapsed: self.collapsed_groups.contains("文件夹") };
        Some(DeviceGrid::animated(width, std::iter::once(folders).chain(sections.iter().copied()), |s|self.device_folds.amount(&s.label,!s.collapsed)))
    }

    // 普通目录直接按下标访问，筛选或分组时缓存行索引。
    pub fn row_layout(&self, pane: &PaneState, style: ViewStyle) -> std::rc::Rc<RowLayout> {
        let devices = !pane.search_active && pane.active_template == FolderTemplate::Devices
            && matches!(style, ViewStyle::Columns | ViewStyle::Tiles);
        let group = if style == ViewStyle::Details && pane.active_template != FolderTemplate::Devices {
            self.effective_group_by(pane)
        } else {
            GroupByField::None
        };
        let now = if group == GroupByField::Modified {
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs() as i64
        } else {
            0
        };
        let row_height = if style == ViewStyle::Content { 44.0 } else if self.compact_rows { 28.0 } else { 34.0 };
        let mut cache = pane.layouts.borrow_mut();
        if let Some(layout) = cache.iter().find(|v| v.len == pane.entries.len() && v.query == pane.search_query
            && v.device_sections.is_some() == devices
            && v.tag == self.tag_filter && v.group == group && v.row_height == row_height && v.minute == now / 60)
        {
            return layout.clone();
        }
        let q = pane.local_name_filter();
        let filtered = (!q.is_empty() || self.tag_filter.is_some()).then(|| pane.entries.iter()
            .enumerate().filter_map(|(i, r)| row_matches(r, &q, self.tag_filter, &self.tags).then_some(i)).collect());
        let mut layout = RowLayout {
            device_sections: None, retiring_drives:Vec::new(),
            len: pane.entries.len(), query: pane.search_query.clone(), tag: self.tag_filter,
            group, row_height, minute: now / 60, filtered, grouped: Vec::new(), height: 0.0,
        };
        if devices {
            let mut sections = Vec::new();
            let mut visible = Vec::new();
            for (network, label) in [(false, "设备和驱动器"), (true, "网络位置")] {
                let items: Vec<_> = (0..layout.count()).map(|i| layout.original(i)).filter(|&i| {
                    let kind = pane.entries[i].file_type.as_str();
                    matches!(kind, "网络驱动器" | "云端驱动器") == network
                }).collect();
                if items.is_empty() { continue; }
                let collapsed = self.collapsed_groups.contains(label);
                sections.push(luma_ui::device_grid::Section { label, count: items.len(), collapsed, folders: false });
                if !collapsed { visible.extend(items); } else { layout.retiring_drives.extend(items); }
            }
            layout.filtered = Some(visible);
            layout.device_sections = Some(sections);
        } else if group == GroupByField::None {
            layout.height = layout.count() as f32 * row_height;
        } else {
            let mut groups = HashMap::<String, (i32, Vec<usize>)>::new();
            for pos in 0..layout.count() {
                let i = layout.original(pos);
                let row = &pane.entries[i];
                let tag = if group == GroupByField::Tag { self.tag_for_row(row) } else { None };
                let (rank, label) = compute_group_bucket(row, group, now, tag);
                let label = tag.map(|t| self.tag_catalog.label(t).to_owned()).unwrap_or(label);
                groups.entry(label).or_insert_with(|| (rank, Vec::new())).1.push(i);
            }
            let mut groups: Vec<_> = groups.into_iter().collect();
            groups.sort_by_cached_key(|(label, (rank, _))| (*rank, label.to_lowercase()));
            for (label, (_, rows)) in groups {
                let collapsed = self.collapsed_groups.contains(&label);
                layout.grouped.push((layout.height, DisplayItem::GroupHeader { label, count: rows.len(), collapsed }));
                layout.height += 28.0;
                if !collapsed {
                    for i in rows {
                        layout.grouped.push((layout.height, DisplayItem::Row(i)));
                        layout.height += row_height;
                    }
                }
            }
        }
        let layout = std::rc::Rc::new(layout);
        if cache.len() >= 2 {
            cache.remove(0);
        }
        cache.push(layout.clone());
        layout
    }

    // 按指定窗格的筛选与排序结果取有限行，避免分配整份索引。
    pub fn fit_rows(&self, id: PaneId) -> impl Iterator<Item = &FileRow> {
        let pane = self.current_tab().pane(id);
        let rows = self.row_layout(pane, self.pane_view(pane));
        (0..rows.count().min(250)).map(move |i| &pane.entries[rows.original(i)])
    }

    pub fn visible_entries<'a>(&'a self, pane: &'a PaneState) -> Vec<(usize, &'a FileRow)> {
        let rows = self.row_layout(pane, self.pane_view(pane));
        (0..rows.count()).map(|i| {
            let oi = rows.original(i);
            (oi, &pane.entries[oi])
        }).collect()
    }

    pub fn has_any_loading_pane(&self) -> bool {
        self.tabs
            .iter()
            .any(|t| t.left.loading || (t.dual_pane && t.right.loading))
    }

    pub fn sweep_loading_timeouts(
        &mut self,
        now: std::time::Instant,
        timeout: std::time::Duration,
    ) -> usize {
        let mut timed_out = 0usize;
        for tab in &mut self.tabs {
            if tab.left.check_loading_timeout(now, timeout) {
                timed_out += 1;
            }
            if tab.right.check_loading_timeout(now, timeout) {
                timed_out += 1;
            }
        }
        timed_out
    }

    pub fn apply_cloud_updates(&mut self, updates: &crate::cloud::Updates) -> usize {
        let mut changed = 0;
        for tab in &mut self.tabs {
            for pane in [&mut tab.left, &mut tab.right] {
                for row in &mut pane.entries {
                    let Some(&status) = updates.get(&row.full_path) else { continue };
                    if row.is_dir != status.directory { continue; }
                    if row.cloud != Some(status) || row.cloud_placeholder != status.remote() {
                        row.cloud = Some(status);
                        row.cloud_placeholder = status.remote();
                        changed += 1;
                    }
                }
            }
        }
        changed
    }

    // 只刷新已经打开的下级目录。搜索结果与正在交接的标签沿用原来的保护。
    pub fn cloud_folder_refresh_jobs(&mut self, updates: &crate::cloud::Updates) -> Vec<(u64, PaneId, String)> {
        let roots = updates.iter().filter(|(_, status)| status.directory)
            .map(|(path, _)| normalize_path_key(&path.to_string_lossy())).collect::<Vec<_>>();
        if roots.is_empty() { return vec![]; }
        let mut changed = HashSet::new();
        for tab in &self.tabs {
            for pane in [&tab.left, &tab.right] {
                let key = normalize_path_key(&pane.current_path);
                if roots.iter().any(|root| key == *root || key.strip_prefix(root.as_str()).is_some_and(|tail| tail.starts_with('\\'))) {
                    changed.insert(key);
                }
            }
        }
        self.portable_refresh_jobs(&changed)
    }

    pub fn portable_refresh_jobs(&mut self, changed: &HashSet<String>) -> Vec<(u64, PaneId, String)> {
        let mut jobs = Vec::new();
        for tab in &mut self.tabs {
            let id = tab.id;
            let transferring = tab.transferring();
            for side in [PaneId::Left, PaneId::Right] {
                if side == PaneId::Right && !tab.dual_pane { continue; }
                let view = tab.pane_mut(side);
                if view.search_active || !view.search_query.is_empty() { continue; }
                let key = normalize_path_key(&view.current_path);
                if !changed.contains(&key) { continue; }
                if view.pending_navigation || view.loading || transferring || view.pending_select.is_some() {
                    view.portable_refresh = Some((view.active_request_id, key));
                } else {
                    jobs.push((id, side, view.current_path.clone()));
                }
            }
        }
        jobs
    }

    pub fn current_tab(&self) -> &TabState {
        &self.tabs[self.active_tab_idx.min(self.tabs.len().saturating_sub(1))]
    }

    pub fn current_tab_mut(&mut self) -> &mut TabState {
        let idx = self.active_tab_idx.min(self.tabs.len().saturating_sub(1));
        &mut self.tabs[idx]
    }

    pub fn add_tab(&mut self, path: String) {
        self.invalidate_address_submit();
        self.invalidate_delete_confirm();
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        let dual = self.current_tab().dual_pane;
        let right = self.current_tab().right.current_path.clone();
        self.tabs.push(TabState::new(id, path, right, dual));
        self.active_tab_idx = self.tabs.len() - 1;
    }

    pub fn insert_tab_at(
        &mut self,
        insert_idx: usize,
        left_path: String,
        right_path: String,
        dual_pane: bool,
        active_pane: PaneId,
    ) -> usize {
        self.invalidate_address_submit();
        self.invalidate_delete_confirm();
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        let mut tab = TabState::new(id, left_path, right_path, dual_pane);
        tab.active_pane = if dual_pane { active_pane } else { PaneId::Left };
        let idx = insert_idx.min(self.tabs.len());
        self.tabs.insert(idx, tab);
        self.active_tab_idx = idx;
        idx
    }

    pub fn close_tab(&mut self, idx: usize) {
        self.invalidate_address_submit();
        self.invalidate_delete_confirm();
        if self.tabs.len() <= 1 || idx >= self.tabs.len() {
            return;
        }
        let removed = self.tabs.remove(idx);
        self.closed_tabs_history.push((
            removed.left.current_path,
            removed.right.current_path,
            removed.dual_pane,
            removed.active_pane,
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
        self.invalidate_address_submit();
        self.invalidate_delete_confirm();
        let tab = self.current_tab_mut();
        let next = if tab.dual_pane { pane } else { PaneId::Left };
        if tab.active_pane != next {
            tab.active_pane = next;
            let query = tab.active().search_query.clone();
            self.search_input.set_all(query, false);
            self.suggestions.search_draft = None;
        }
    }

    pub fn swap_panes(&mut self) {
        self.invalidate_address_submit();
        self.invalidate_delete_confirm();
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
        let was_extra=self.current_tab_mut().active_mut().property_sort.take().is_some();
        if !was_extra && self.sort_field == field {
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
        } else if !self.layouts.dirs.contains_key(&normalize_path_key(&pane.current_path)) && !self.layouts.templates.contains_key(&FolderTemplate::Downloads) && self.template_for(&pane.current_path, pane.active_template) == FolderTemplate::Downloads
            && self.pane_view(pane) == ViewStyle::Details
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
            let tg = if gb == GroupByField::Tag { self.tag_for_row(row) } else { None };
            let (rank, label) = compute_group_bucket(row, gb, now_epoch, tg);
            let label = tg.map(|t| self.tag_catalog.label(t).to_owned()).unwrap_or(label);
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
        if matches!(field, SortField::Name | SortField::FileType | SortField::Tag) {
            let key = |r: &FileRow| match field {
                SortField::Name => r.name.to_lowercase(),
                SortField::FileType => r.file_type.to_lowercase(),
                _ => self.tag_for_row(r).map(|t| self.tag_catalog.label(t)).unwrap_or("zzz").to_owned(),
            };
            if asc {
                rows.sort_by_cached_key(|r| (!r.is_dir, key(r)));
            } else {
                rows.sort_by_cached_key(|r| (!r.is_dir, std::cmp::Reverse(key(r))));
            }
            return;
        }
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
                    let ka = self.tag_for_row(a).map(|t| self.tag_catalog.label(t)).unwrap_or("zzz");
                    let kb = self.tag_for_row(b).map(|t| self.tag_catalog.label(t)).unwrap_or("zzz");
                    ka.cmp(kb)
                }
            };
            if asc { ord } else { ord.reverse() }
        });
    }

    pub fn resort_all_open_panes(&mut self) {
        for i in 0..self.tabs.len() {
            for side in [PaneId::Left, PaneId::Right] {
                let mut rows = std::mem::take(&mut self.tabs[i].pane_mut(side).entries);
                self.sort_rows(&mut rows);
                let pane = self.tabs[i].pane_mut(side);
                pane.invalidate_layout();
                pane.size_requests.clear();
                pane.entries = rows;
            }
        }
    }

    pub fn displayed_preview(&self) -> &PreviewContentUi {
        if matches!(self.preview,PreviewContentUi::Table{..}) && !self.sheet_cursor.original{return &self.preview;}
        self.registered_preview.as_ref().unwrap_or(&self.preview)
    }

    #[cfg(windows)]
    pub fn document_source(&self) -> Option<&'static str> {
        if let PreviewContentUi::Table{truncated,..} = self.displayed_preview(){
            return Some(if *truncated{"工作表 · 已截断"}else{"工作表"});
        }
        if self.registered_preview.is_some() { return Some("系统预览 · 静态画面"); }
        let path = self.current_tab().active().primary_selected.as_deref()?;
        let ext = std::path::Path::new(path).extension()?.to_str()?;
        if ext.eq_ignore_ascii_case("psd") || ext.eq_ignore_ascii_case("psb") {
            return match self.displayed_preview() {
                PreviewContentUi::Image { embedded_thumbnail: true, .. } => Some("内嵌缩略图"),
                PreviewContentUi::Image { .. } => Some("合并画面"),
                _ => None,
            };
        }
        if !file_engine::preview::is_office_document(ext) { return None; }
        match self.preview {
            PreviewContentUi::Image { pdf_page_count: Some(_), .. } => {
                Some(if matches!(ext.to_ascii_lowercase().as_str(), "docx" | "docm" | "dotx" | "dotm") { "文档 · 静态排版" } else { "幻灯片 · 静态排版" })
            },
            PreviewContentUi::Image { pdf_page_count: None, .. } => Some("文档内嵌封面"),
            PreviewContentUi::Text { .. } => Some("文档文本摘录"),
            PreviewContentUi::Table { .. } => Some("工作表摘录"),
            _ => None,
        }
    }

    pub fn copyable_preview_text(&self) -> Option<String> {
        match &self.preview {
            PreviewContentUi::Text { text, .. } => Some(text.clone()),
            PreviewContentUi::Table { rows, .. } => rows.tsv(),
            PreviewContentUi::Archive { entries, .. } => Some(entries.join("\n")),
            PreviewContentUi::Folder { folder_count, file_count, partial, .. } => {
                Some(folder_summary(*folder_count,*file_count,*partial))
            }
            _ => None,
        }
    }

    pub fn preview_selected_text(&self) -> Option<String> {
        if self.preview_focused && let PreviewContentUi::Table{rows,..}=self.displayed_preview()
            && let Some(value)=rows.selected(self.sheet_cursor.selected){return Some(value.to_owned());}
        let (a, b) = (self.preview_sel_anchor?, self.preview_sel_caret?);
        if a == b {
            return None;
        }
        let full = self.copyable_preview_text()?;
        let (lo, hi) = if a < b { (a, b) } else { (b, a) };
        let s: String = full.chars().skip(lo).take(hi - lo).collect();
        if s.is_empty() { None } else { Some(s) }
    }

    pub fn advance_preview(&mut self) {
        self.preview_gen = self.preview_gen.wrapping_add(1);
        self.preview_epoch.store(self.preview_gen, std::sync::atomic::Ordering::Release);
    }

    pub fn reset_preview_view(&mut self) {
        self.sheet_cursor=Default::default();
        self.sheet_grids=Default::default();
        self.page_view = Default::default();
        self.document_pagers = Default::default();
        self.preview_scroll_target_y=0.;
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

    #[test]
    fn open_with_manual_pick_only_selects_and_respects_permission_and_close() {
        let row = |row_id, used, more| OpenWithRowUi {
            row_id, display_name: format!("应用{row_id}"), search_alias: format!("app{row_id}.exe"),
            recommended: false, is_default: false, can_remember: false, used, more, icon: None,
        };
        let mut modal = OpenWithModalState {
            file_path: "sample.txt".into(), file_name: "sample.txt".into(), extension: ".txt".into(),
            default_app_name: None, candidates: vec![row(1, true, false), row(2, false, true)],
            chooser: Default::default(), no_association: false, stale_token: false, local_exe_status: None,
        };
        let b = luma_ui::RectF::new(0., 0., 996., 665.);
        modal.chooser.picking = true;
        assert_eq!(modal.confirmed(false), None);
        modal.select_picked(row(2, false, false), b);
        assert_eq!(modal.candidates.len(), 2);
        assert_eq!(modal.confirmed(false), Some(2));
        assert_eq!(modal.confirmed(true), None);
        modal.select_picked(row(3, false, false), b);
        assert_eq!(modal.candidates[0].row_id, 1);
        assert_eq!(modal.confirmed(false), Some(3));
        modal.chooser.closing = true;
        assert_eq!(modal.confirmed(false), None);
        modal.chooser.closing = false;
        modal.stale_token = true;
        assert_eq!(modal.confirmed(false), None);
    }

    #[cfg(windows)]
    #[cfg(windows)]
    #[test]
    fn registered_preview_preserves_copy_and_marks_fallback() {
        let mut state = LumaFilesState::new(r"C:\local".into());
        state.current_tab_mut().active_mut().primary_selected = Some(r"C:\local\report.docx".into());
        state.preview = PreviewContentUi::Text { text: "正文".into(), truncated: false };
        assert_eq!(state.document_source(), Some("文档文本摘录"));
        let image = PreviewContentUi::Image {
            width: 8, height: 8, png_bytes: vec![], embedded_thumbnail: false, pdf_page: 0, pdf_page_count: None,
        };
        state.registered_preview = Some(image.clone());
        assert!(matches!(state.displayed_preview(), PreviewContentUi::Image { .. }));
        assert_eq!(state.document_source(), Some("系统预览 · 静态画面"));
        assert_eq!(state.copyable_preview_text().as_deref(), Some("正文"));
        state.registered_preview = None;
        state.preview = image;
        assert_eq!(state.document_source(), Some("文档内嵌封面"));
    }

    #[test]
    fn icon_views_follow_explorer_shortcuts_and_wheel_detents() {
        for (i, style) in ViewStyle::ALL[..8].iter().enumerate() {
            assert_eq!(ViewStyle::from_layout_shortcut(0x31 + i as u16), Some(*style));
        }
        assert_eq!(ViewStyle::from_layout_shortcut(0x39), None);
        let mut fraction = 0;
        let medium = ViewStyle::MediumIcons;
        assert_eq!(medium.wheel_zoom(&mut fraction, 60), medium);
        assert_eq!(medium.wheel_zoom(&mut fraction, 60), ViewStyle::LargeIcons);
        assert_eq!(medium.wheel_zoom(&mut fraction, 240), ViewStyle::ExtraLargeIcons);
        assert_eq!(medium.wheel_zoom(&mut fraction, -240), ViewStyle::List);
    }

    #[test]
    fn template_view_is_scoped_and_preserves_explicit_choices() {
        let mut st = LumaFilesState::new(r"C:\Demo".into());
        let template = st.local_template(st.current_tab().active()).unwrap();
        st.template_views.insert(template,ViewStyle::Tiles);
        assert_eq!(st.active_view(), ViewStyle::Tiles);
        let key = normalize_path_key(&st.current_tab().active().current_path);
        st.folder_view_overrides.insert(key,ViewStyle::List);
        assert_eq!(st.active_view(), ViewStyle::List);
        st.current_tab_mut().active_mut().current_path = "shell:Gallery".into();
        assert_eq!(st.local_template(st.current_tab().active()),None);
        let bytes=serde_json::to_vec(&st.template_views).unwrap();
        assert_eq!(serde_json::from_slice::<HashMap<FolderTemplate,ViewStyle>>(&bytes).unwrap(),st.template_views);
    }

    #[test]
    fn workspace_titles_and_templates_match_navigation() {
        for (path,label) in [("shell:Home","主页"),("shell:Gallery","图库"),("shell:Libraries","库")] {
            assert_eq!(path_breadcrumbs(path),vec![(label.to_string(),path.to_string())]);
            assert_eq!(LumaFilesState::new(path.into()).current_tab().active().display_title(),label);
        }
        assert_eq!(detect_folder_template("shell:gallery",&[]),FolderTemplate::Pictures);
    }

    #[test]
    fn inspector_does_not_invent_missing_folder_sizes() {
        let rows = vec![mk_row("empty",true,0,0,None),mk_row("test.txt",false,91,0,None)];
        let mut selection = HashSet::new();
        selection.insert(rows[1].full_path.to_string_lossy().into_owned());
        let file=Inspection::from_rows(&rows,&selection,String::new());
        assert_eq!(file.name,"test.txt");
        assert_eq!(file.stats[1].1,"TXT");
        selection.insert(rows[0].full_path.to_string_lossy().into_owned());
        let summary=Inspection::from_rows(&rows,&selection,String::new());
        assert_eq!(summary.stats[1].1,format_bytes_adaptive(91));
        assert!(summary.fields[1].1.starts_with("1 项"));
    }

    #[test]
    fn property_header_keeps_missing_last_and_anchor_by_identity(){
        let mut p=PaneState::new(r"C:\");
        p.entries=["a.txt","b.zip","c.csv"].map(|n|mk_row(n,false,0,0,None)).to_vec();
        p.selection_anchor=Some(0);
        for (n,value) in [(0,"10"),(1,"2")] {
            p.extra_props.insert(p.entries[n].full_path.clone(),HashMap::from([("System.Rating".into(),value.into())]));
        }
        p.property_sort=Some(("System.Rating".into(),true));
        p.apply_property_sort();
        assert_eq!(p.entries[0].name,"b.zip");
        assert_eq!(p.selection_anchor,Some(1));
        p.property_sort=Some(("System.Rating".into(),false));
        p.apply_property_sort();
        assert_eq!(p.entries[2].name,"c.csv");
        for (row,display,raw) in [("a.txt","2 Mbps",2_000_000),("b.zip","900 kbps",900_000)]{
            let path=p.entries.iter().find(|x|x.name==row).unwrap().full_path.clone();
            p.extra_props.insert(path.clone(),HashMap::from([("System.Audio.EncodingBitrate".into(),display.into())]));
            p.property_keys.insert(path,HashMap::from([("System.Audio.EncodingBitrate".into(),raw)]));
        }
        p.property_sort=Some(("System.Audio.EncodingBitrate".into(),true));
        p.apply_property_sort();
        assert_eq!(p.entries[0].name,"b.zip");
        assert_eq!(p.entries[2].name,"c.csv");
        p.property_sort=Some(("System.FileExtension".into(),true));
        p.apply_property_sort();
        assert_eq!(p.entries[0].name,"c.csv");
        assert_eq!(p.selection_anchor,Some(1));
    }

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
            cloud: None,
            cloud_placeholder: false,
            drive_used_ratio: None,
            tag,
        }
    }

    #[test]
    fn cloud_folder_refresh_preserves_search_and_excludes_siblings() {
        let mut s = LumaFilesState::new(r"C:\Synced\Album".into());
        s.tabs[0].left.loading = false;
        s.tabs.push(TabState::new(51, r"C:\synced\album\photos", r"C:\Synced\Album2", true));
        s.tabs[1].left.loading = false;
        s.tabs[1].right.loading = false;
        let status = crate::cloud::classify(0x401630,0x9000401a).unwrap();
        assert!(status.directory);
        let changes = crate::cloud::Updates::from([(PathBuf::from(r"C:\Synced\Album"), status)]);
        assert!(s.cloud_folder_refresh_jobs(&changes).is_empty());
        s.tabs[0].left.pending_navigation = false;
        s.tabs[1].left.pending_navigation = false;
        s.tabs[1].right.pending_navigation = false;
        assert_eq!(s.tabs[0].ready_portable_refreshes().len(), 1);
        assert_eq!(s.tabs[1].ready_portable_refreshes(), [(51,PaneId::Left,r"C:\synced\album\photos".into())]);
        let jobs = s.cloud_folder_refresh_jobs(&changes);
        assert_eq!(jobs.len(),2);
        assert!(jobs.iter().all(|(_,side,_)| *side==PaneId::Left));
        s.tabs[0].left.search_active = true;
        assert_eq!(s.cloud_folder_refresh_jobs(&changes), [(51,PaneId::Left,r"C:\synced\album\photos".into())]);
    }

    #[test]
    fn cloud_readback_updates_exact_rows_without_resetting_search_or_selection() {
        let mut s = LumaFilesState::new(r"C:\Photos".into());
        let mut row = mk_row("same.jpg", false, 21, 1, None);
        row.full_path = r"C:\Photos\same.jpg".into();
        let path = row.full_path.clone();
        let status = crate::cloud::classify(0x400400,0x9000001a).unwrap();
        let updates = crate::cloud::Updates::from([(path.clone(), status)]);
        let mut other = row.clone();
        other.full_path = r"D:\Photos\same.jpg".into();
        s.tabs.push(TabState::new(51, "shell:Home", "shell:Gallery", true));
        s.tabs[1].right.entries = vec![row.clone(), other];
        let p = &mut s.tabs[0].left;
        p.search_active = true;
        p.search_query = "same".into();
        p.scroll_y = 142.;
        p.active_request_id = 76;
        p.entries.push(row);
        p.selected_paths.insert(path.to_string_lossy().into_owned());
        assert_eq!(s.apply_cloud_updates(&updates), 2);
        assert_eq!(s.apply_cloud_updates(&updates), 0);
        let p = &s.tabs[0].left;
        assert!(p.search_active && p.search_query == "same" && p.scroll_y == 142.);
        assert_eq!(p.active_request_id, 76);
        assert!(p.selected_paths.contains(path.to_str().unwrap()));
        assert!(p.entries[0].cloud_placeholder && p.entries[0].cloud == Some(status));
        assert_eq!(s.tabs[1].right.entries[0].cloud, Some(status));
        assert_eq!(s.tabs[1].right.entries[1].cloud, None);
    }

    #[test]
    fn portable_refresh_targets_background_tabs_without_disturbing_search() {
        let target = "shell:Devices/abcd";
        let changed = HashSet::from([normalize_path_key(target)]);
        let mut s = LumaFilesState::new(r"C:\Other".into());
        s.tabs.push(TabState::new(45, target, target, true));
        s.tabs.push(TabState::new(46, target, target, false));
        s.tabs[1].left.pending_navigation = false;
        s.tabs[1].left.search_active = true;
        s.tabs[2].left.pending_navigation = false;
        s.tabs[2].left.start_loading();
        assert!(s.portable_refresh_jobs(&changed).is_empty());
        s.tabs[1].right.pending_navigation = false;
        assert_eq!(s.tabs[1].ready_portable_refreshes(), vec![(45, PaneId::Right, target.to_string())]);
        assert_eq!(s.portable_refresh_jobs(&changed), vec![(45, PaneId::Right, target.to_string())]);
        assert_eq!(s.active_tab_idx, 0);
        assert!(s.tabs[1].left.search_active);
        s.tabs[2].left.finish_loading();
        assert!(s.tabs[2].left.take_portable_refresh());
        assert!(!s.tabs[2].left.take_portable_refresh());
        s.tabs[2].left.start_loading();
        s.portable_refresh_jobs(&changed);
        s.tabs[2].left.active_request_id += 1;
        assert!(!s.tabs[2].left.take_portable_refresh());
        let p = &mut s.tabs[1].right;
        p.entries.push(mk_row("photo.jpg", false, 9, 1, None));
        assert!(p.retain_on_refresh_error(target, "设备已断开"));
        assert!(p.stale_listing && p.partial_listing());
    }

    #[test]
    fn portable_refresh_waits_for_both_handoff_panes_and_coalesces() {
        let path = "shell:Devices/abcd";
        let mut s = LumaFilesState::new(path.into());
        let tab = &mut s.tabs[0];
        tab.dual_pane = true;
        tab.left.pending_navigation = false;
        tab.right = PaneState::new(r"C:\Other");
        tab.right.pending_navigation = false;
        let id = tab.id;
        crate::handoff::Snapshot::capture(&tab.right).queue(&mut tab.right);
        let changed = HashSet::from([normalize_path_key(path)]);
        assert!(s.portable_refresh_jobs(&changed).is_empty());
        assert!(s.portable_refresh_jobs(&changed).is_empty());
        let tab = &mut s.tabs[0];
        assert!(tab.ready_portable_refreshes().is_empty());
        crate::handoff::Snapshot::restore(&mut tab.right);
        assert_eq!(tab.ready_portable_refreshes(), vec![(id, PaneId::Left, path.to_owned())]);
        assert!(tab.ready_portable_refreshes().is_empty());
    }

    #[test]
    fn failed_refresh_keeps_same_folder_only() {
        let path = r"\\server\share";
        let mut p = PaneState::new(path);
        p.entries.push(mk_row("keep.txt", false, 12, 1, None));
        p.selected_paths.insert("keep.txt".into());
        p.scroll_y = 171.;
        assert!(!p.retain_on_refresh_error(r"\\server\other", "断线"));
        p.pending_navigation = true;
        assert!(!p.retain_on_refresh_error(path, "断线"));
        p.pending_navigation = false;
        assert!(p.retain_on_refresh_error(path, "断线"));
        assert!(p.stale_listing && p.partial_listing() && p.selected_paths.contains("keep.txt"));
        assert_eq!(p.scroll_y, 171.);
        assert_eq!(p.entries[0].name, "keep.txt");
        p.finish_listing_page(true, None);
        assert!(!p.stale_listing && !p.partial_listing());
    }

    #[test]
    fn partial_listing_keeps_rows_and_retry_clears_failure() {
        let mut pane = PaneState::new(r"\\server\share");
        pane.entries.push(mk_row("first.txt", false, 7, 0, None));
        pane.finish_listing_page(false, None);
        assert!(pane.loading && !pane.partial_listing());
        assert!(pane.check_loading_timeout(std::time::Instant::now() + PANE_LOADING_TIMEOUT, PANE_LOADING_TIMEOUT));
        assert!(pane.partial_listing());
        pane.finish_listing_page(false, None);
        assert!(pane.loading && !pane.partial_listing());
        pane.finish_listing_page(true, Some("连接已断开".into()));
        assert!(pane.partial_listing() && !pane.loading);
        assert_eq!(pane.entries[0].name, "first.txt");
        pane.finish_listing_page(true, None);
        assert!(!pane.partial_listing() && pane.error_message.is_none());
        pane.entries.clear();
        pane.finish_listing_page(true, Some("无法连接".into()));
        assert!(!pane.partial_listing());
    }

    #[test]
    fn search_append_keeps_selection_and_scroll_target() {
        for paged in [false, true] {
            let mut pane = PaneState::new("shell:ThisPc");
            pane.structured_search = paged;
            let row = |name| mk_row(name, false, 10, 0, None);
            pane.apply_search_rows(vec![row("read.pdf")], false);
            let path = pane.entries[0].full_path.to_string_lossy().into_owned();
            pane.selected_paths.insert(path.clone());
            pane.primary_selected = Some(path.clone());
            pane.selection_anchor = Some(0);
            pane.scroll_y = 110.;
            pane.scroll_target_y = 144.;
            let mut batch = vec![row("new.txt")];
            if !paged { batch.extend([row("NEW.txt"), row("read.pdf")]); }
            pane.apply_search_rows(batch, true);
            assert_eq!(pane.entries.len(), 2);
            assert_eq!((pane.scroll_y, pane.scroll_target_y), (110., 144.));
            assert_eq!(pane.selection_anchor, Some(0));
            assert!(pane.selected_paths.contains(&path));
            assert_eq!(pane.primary_selected, Some(path));
        }
    }

    #[test]
    fn pending_content_does_not_filter_filenames_or_drop_selection() {
        let mut p = PaneState::new("test");
        p.entries = vec![mk_row("report.txt", false, 10, 0, None)];
        p.search_query = "content:meeting".into();
        p.content_pending = true;
        let tags = HashMap::new();
        p.select_all(None, &tags);
        assert_eq!(p.selected_visible(None, &tags).len(), 1);
        p.navigate_to("next".into());
        assert!(!p.content_pending);
    }

    #[test]
    fn selection_respects_search_tags_and_final_dispatch() {
        let mut p = PaneState::new("test");
        p.entries = vec![mk_row("red", false, 0, 0, Some(FileTag::Red)), mk_row("other", false, 0, 0, None)];
        let tags = HashMap::new();
        p.search_query = "RED".into();
        p.select_all(None, &tags);
        assert_eq!(p.selected_paths.len(), 1);
        p.invert_selection(None, &tags);
        assert!(p.selected_paths.is_empty());
        p.search_query.clear();
        p.select_all(None, &tags);
        assert_eq!(p.selected_visible(Some(FileTag::Red), &tags), vec![p.entries[0].full_path.clone()]);
        p.search_query = "none".into();
        assert!(p.selected_visible(None, &tags).is_empty());
    }

    #[test]
    fn selection_on_final_page_and_navigation_state() {
        let mut p = PaneState::new("first");
        p.pending_navigation = false;
        p.navigate_to("second".into());
        assert!(p.pending_navigation);
        p.entries = (0..40).map(|i| mk_row(&format!("item{i}"), false, 0, 0, None)).collect();
        let last = mk_row("target.txt", false, 0, 0, None);
        let path = last.full_path.to_string_lossy().into_owned();
        p.pending_select = Some(path.clone());
        p.entries.push(last);
        assert_eq!(p.select_pending(), Some(path));
        assert_eq!(p.selection_anchor, Some(40));
        assert!(p.pending_select.is_none());
    }

    #[test]
    fn unfinished_selection_finds_visible_peer_without_replacing_destination_selection() {
        use crate::transfer_report::{Outcome, Report};
        let mut st = LumaFilesState::new("test".into());
        let tab = st.current_tab_mut();
        tab.left.entries = vec![mk_row("destination", false, 0, 0, None)];
        tab.left.primary_selected = Some(r"F:\test\destination".into());
        tab.left.selected_paths.insert(r"F:\test\destination".into());
        tab.right.entries = ["done", "retry"].map(|n| mk_row(n, false, 0, 0, None)).to_vec();
        let paths = tab.right.entries.iter().map(|r| r.full_path.clone()).collect();
        let report = Report::new(8, "设备复制", "target".into(), std::sync::Arc::new(paths),
            vec![Outcome::Complete, Outcome::DeviceError(0x80270027)], None);
        st.transfer_history.push(std::sync::Arc::new(report));
        st.transfer_history.open(420.);
        st.transfer_history.toggle_filter(&mut st.conflict_dialog);
        st.current_tab_mut().dual_pane = false;
        assert_eq!(st.select_unfinished_sources(), (0, 1));
        st.current_tab_mut().dual_pane = true;
        st.current_tab_mut().right.search_query = "done".into();
        assert_eq!(st.select_unfinished_sources(), (0, 1));
        assert_eq!(st.current_tab().active_pane, PaneId::Left);
        st.current_tab_mut().right.search_query = "retry".into();
        assert_eq!(st.select_unfinished_sources(), (1, 1));
        let tab = st.current_tab();
        assert_eq!(tab.active_pane, PaneId::Right);
        assert!(tab.left.selected_paths.contains(r"F:\test\destination"));
        assert_eq!(tab.right.primary_selected.as_deref(), Some(r"F:\test\retry"));
        assert_eq!(tab.right.selection_anchor, Some(0));
        assert_eq!(tab.right.selected_paths.len(), 1);
        st.current_tab_mut().left.entries.push(mk_row("retry", false, 0, 0, None));
        assert_eq!(st.select_unfinished_sources(), (1, 1));
        assert_eq!(st.current_tab().active_pane, PaneId::Right);
    }

    #[test]
    fn unfinished_selection_obeys_groups_and_preserves_selection_on_no_match() {
        use crate::transfer_report::{Outcome, Report};
        let mut st = LumaFilesState::new("test".into());
        st.group_by = GroupByField::Name;
        st.default_view = ViewStyle::Details;
        st.current_tab_mut().left.entries = ["a","y","z"].map(|n| mk_row(n,false,0,0,None)).to_vec();
        let paths = st.current_tab().left.entries.iter().map(|r| r.full_path.clone()).collect();
        let report = Report::new(7,"复制","target".into(), std::sync::Arc::new(paths),
            vec![Outcome::Failed, Outcome::Complete, Outcome::Pending], None);
        st.transfer_history.push(std::sync::Arc::new(report));
        st.transfer_history.open(420.);
        st.transfer_history.toggle_filter(&mut st.conflict_dialog);
        st.collapsed_groups.insert("A - H".into());
        st.invalidate_layouts();
        assert_eq!(st.select_unfinished_sources(), (1,2));
        let p = &st.current_tab().left;
        assert_eq!(p.primary_selected.as_deref(), Some(r"F:\test\z"));
        assert_eq!(p.selected_paths.len(), 1);
        st.current_tab_mut().left.search_query = "y".into();
        st.invalidate_layouts();
        assert_eq!(st.select_unfinished_sources(), (0,2));
        assert_eq!(st.current_tab().left.primary_selected.as_deref(), Some(r"F:\test\z"));
    }
    #[test]
    fn grouped_layout_tracks_collapsed_rows_and_invalidates() {
        let mut st = LumaFilesState::new("test".into());
        st.group_by = GroupByField::Name;
        st.current_tab_mut().left.entries = vec![mk_row("a", false, 0, 0, None), mk_row("z", false, 0, 0, None)];
        let before = st.row_layout(&st.current_tab().left, ViewStyle::Details);
        assert_eq!(before.window(0.0, 200.0).len(), 4);
        st.collapsed_groups.insert("A - H".into());
        st.invalidate_layouts();
        let after = st.row_layout(&st.current_tab().left, ViewStyle::Details);
        assert_eq!(after.row_top(0), None);
        assert_eq!(after.row_top(1), Some(56.0));
        assert_eq!(after.window(0.0, 200.0).len(), 3);
        st.default_view = ViewStyle::Details;
        st.current_tab_mut().left.select_all(None, &HashMap::new());
        let paths = st.selection_for_action(&st.current_tab().left);
        assert_eq!(paths.len(), 1);
        assert_eq!(paths[0].file_name().unwrap(), "z");
    }

    #[test]
    fn large_directory_viewport_benchmark() {
        use std::{hint::black_box, time::Instant};
        let mut st = LumaFilesState::new("test".into());
        st.current_tab_mut().left.entries = (0..50_000)
            .map(|i| mk_row(&format!("row-{i:05}"), false, i, 0, None)).collect();
        for query in ["", "row-2"] {
            st.current_tab_mut().left.search_query = query.into();
            let p = &st.current_tab().left;
            let start = Instant::now();
            let view = st.row_layout(p, ViewStyle::Details);
            let build = start.elapsed();
            assert_eq!(view.count(), if query.is_empty() { 50_000 } else { 10_000 });
            let start = Instant::now();
            let mut visited = 0;
            for i in 0..1_000 {
                let frame = st.row_layout(p, ViewStyle::Details);
                assert!(std::rc::Rc::ptr_eq(&view, &frame));
                let rows = black_box(frame.window(((i * 79) % view.count()) as f32 * view.row_height, 900.0));
                assert!(rows.len() <= 36);
                visited += rows.len();
            }
            println!("query={query:?}, rows={}, build={build:?}, frames=1000, visited={visited}, layout={:?}", view.count(), start.elapsed());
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
    fn activating_other_pane_updates_its_search_without_clearing_the_first() {
        let mut s = LumaFilesState::new("left".into());
        let tab = s.current_tab_mut();
        tab.dual_pane = true;
        tab.left.search_query = "ext:pdf".into();
        tab.right.search_query = "name:album".into();
        s.activate_pane(PaneId::Right);
        assert_eq!(s.search_input.text, "name:album");
        s.activate_pane(PaneId::Left);
        assert_eq!(s.search_input.text, "ext:pdf");
        assert_eq!(s.current_tab().right.search_query, "name:album");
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
    fn submenu_switch_reverses_and_keeps_only_the_last_target() {
        let mut st = LumaFilesState::new("test".into());
        st.active_popup = ActivePopup::BlankContextMenu { x: 0, y: 0, pane: PaneId::Left, submenu: None };
        let a = Some(MenuChild::Blank(BlankSubmenu::View));
        let b = Some(MenuChild::Blank(BlankSubmenu::Sort));
        let c = Some(MenuChild::Blank(BlankSubmenu::New));
        assert!(st.request_submenu(a));
        for _ in 0..8 { st.step_submenu(0.05); }
        assert!(st.request_submenu(b));
        if st.submenu_anim.active && !st.submenu_anim.opening {
            assert_eq!(st.current_submenu(), a);
            st.step_submenu(0.04);
            let halfway = st.submenu_anim.progress.value;
            assert!(st.request_submenu(a));
            assert_eq!(st.submenu_anim.progress.value, halfway);
        }
        st.request_submenu(b);
        assert!(st.request_submenu(c));
        for _ in 0..10 { st.step_submenu(0.05); }
        assert_eq!(st.current_submenu(), c);
        assert!(st.request_submenu(None));
        for _ in 0..5 { st.step_submenu(0.05); }
        assert_eq!(st.current_submenu(), None);
        assert!(!st.submenu_anim.active);
        st.motion_level = MotionLevel::Off;
        assert!(st.request_submenu(a));
        assert_eq!(st.submenu_anim.progress.value, 1.);
        assert!(st.request_submenu(c));
        assert_eq!(st.current_submenu(), c);
        st.closing_ctx_menu = true;
        st.snap_all_ui_anims();
        assert_eq!(st.active_popup, ActivePopup::None);
        assert!(!st.submenu_anim.active);
    }

    #[test]
    fn custom_tag_filter_tracks_catalog_identity() {
        let mut st = LumaFilesState::new("F:\\test".into());
        st.current_tab_mut().left.entries = vec![
            mk_row("a", false, 0, 0, None), mk_row("b", false, 0, 0, None),
        ];
        st.tag_catalog.names.insert(1, "待归档".into());
        st.set_tag_for_paths(&[PathBuf::from("F:\\test\\a")], Some(FileTag::Custom(1)));
        st.tag_filter = Some(FileTag::Custom(1));
        st.tag_catalog.names.insert(1, "归档".into());
        let vis = st.visible_entries(&st.current_tab().left);
        assert_eq!(vis.len(), 1);
        assert_eq!(vis[0].1.name, "a");
        st.install_tags(Default::default());
        assert!(st.tag_filter.is_none());
        assert!(st.current_tab().left.entries[0].tag.is_none());
        assert_eq!(st.visible_entries(&st.current_tab().left).len(), 2);
    }

    #[test]
    fn sizing_respects_clicked_pane_filter_and_sample_limit() {
        let mut state = LumaFilesState::new("F:\\sample".to_string());
        let tab = state.current_tab_mut();
        tab.dual_pane = true;
        tab.left.entries = vec![mk_row("left.txt", false, 1, 1, None)];
        tab.right.entries = (0..350).map(|i| mk_row(&format!("右侧{i}.txt"), false, 1, 1, None)).collect();
        assert_eq!(state.fit_rows(PaneId::Right).count(), 250);
        assert_eq!(state.fit_rows(PaneId::Left).next().unwrap().name, "left.txt");
        state.current_tab_mut().right.search_query = "右侧300".to_string();
        assert_eq!(state.fit_rows(PaneId::Right).map(|r| r.name.as_str()).collect::<Vec<_>>(), vec!["右侧300.txt"]);
    }

    #[test]
    fn only_real_file_groups_open_children() {
        use FileCtxSubmenu::*;
        assert_eq!(FileCtxSubmenu::hover("sendto"), Some(SendTo));
        assert_eq!(FileCtxSubmenu::hover("copy"), None);
    }

    #[test]
    fn adaptive_size_uses_compact_precision() {
        for (bytes, label) in [
            (0, "0 B"), (1023, "1023 B"), (1024, "1.00 KB"), (10 << 10, "10.0 KB"),
            (105 << 10, "105 KB"), (1 << 20, "1.00 MB"), (17 << 30, "17.0 GB"),
            (100 << 40, "100 TB"),
        ] {
            assert_eq!(format_bytes_adaptive(bytes), label);
        }
    }

    #[test]
    fn details_col_widths_clamp_and_group_by_buckets_order_cleanly() {
        let mut cw = DetailsColumnWidths::default();
        cw.set_clamped(DetailsColKind::Name, 40.0);
        assert_eq!(cw.name, Some(100.0));
        cw.set_clamped(DetailsColKind::Size, 180.0);
        assert_eq!(cw.size, 180.0);
        cw.reset_col(DetailsColKind::Size);
        assert_eq!(cw.size, 96.0);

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
                cloud: None,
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
                cloud: None,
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
                cloud: None,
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
        let a = step_inertial_scroll(0.0, 120.0, MotionLevel::Full, 0.008).0;
        let b = step_inertial_scroll(a, 120.0, MotionLevel::Full, 0.008).0;
        let c = step_inertial_scroll(0.0, 120.0, MotionLevel::Full, 0.016).0;
        assert!((b - c).abs() < 0.001);
        assert_eq!(step_inertial_scroll(0.0, 120.0, MotionLevel::Off, 0.008), (120.0, false));
        let (r1, r_act) = step_inertial_scroll(0.0, 120.0, MotionLevel::Reduced, 0.008);
        let (f1, f_act) = step_inertial_scroll(0.0, 120.0, MotionLevel::Full, 0.008);
        assert!(r_act && f_act);
        assert!(r1 > f1, "Reduced ({r1}) should converge faster than Full ({f1})");
    }

    #[test]
    fn tree157_late_result_cannot_reopen_cancelled_node(){
        let mut st=LumaFilesState::new("shell:ThisPc".to_string());
        let path="C:\\folder";
        let (k,old)=st.toggle_sidebar_dir(path).unwrap();
        assert!(st.toggle_sidebar_dir(path).is_none());
        let (_,fresh)=st.toggle_sidebar_dir(path).unwrap();
        assert!(!st.finish_sidebar_dir(k.clone(),old,vec![]));
        let children=(0..73).map(|i|(format!("{i}"),format!("{path}\\{i}"))).collect();
        assert!(st.finish_sidebar_dir(k.clone(),fresh,children));
        assert_eq!(st.sidebar_dir_children[&k].len(),73);
        assert!(st.pending_dirs.is_empty());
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

        let (k,id)=st.toggle_sidebar_dir(&p).unwrap();
        assert!(st.finish_sidebar_dir(k,id,crate::navigation::directory(&tmp,false).unwrap()));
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
        assert!(st.toggle_sidebar_dir(&p).is_none());
        assert!(!st.sidebar_expanded_dirs.contains(&key));
        assert!(!st.step_ui_anims(1.0 / 60.0));
        assert!(!st.sidebar_tree_anim.contains_key(&key));
        shell_core::anim::set_os_reduce_motion(false);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn duplicate_and_reopen_preserve_active_pane_and_other_tabs() {
        let mut st = LumaFilesState::new("shell:ThisPc".to_string());
        st.current_tab_mut().left.scroll_y = 183.;
        st.insert_tab_at(1, r"C:\left".into(), r"C:\right".into(), true, PaneId::Right);
        st.close_tab(1);
        assert_eq!(st.reopen_last_closed_tab(), Some(1));
        assert_eq!(st.current_tab().active_pane, PaneId::Right);
        assert_eq!(st.current_tab().active().current_path, r"C:\right");
        assert_eq!(st.tabs[0].left.scroll_y, 183.);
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

    #[test]
    fn network_and_device_ancestors(){
        let path=r"\\主机\共享\相册\旅行";
        let chain=path_breadcrumbs(path);
        assert_eq!(chain[1].1,r"\\主机\共享");
        assert_eq!(chain[2].1,navigation_parent(path));
        assert_eq!(chain[3].1,path);
        assert_eq!(navigation_parent(&chain[1].1),"shell:NetworkPlacesFolder");
        assert_eq!(navigation_parent("shell:Devices/invalid"),"shell:Devices");
        assert_eq!(navigation_parent("shell:Devices"),"shell:ThisPc");
        assert_eq!(navigation_parent(r"C:\"),"shell:ThisPc");
    }

    #[test]
    fn unicode_path_breadcrumbs_keep_utf8_boundaries() {
        for name in ["中文目录", "éééé", "🗂文件夹", "文档.zip"] {
            for pad in 0..11 {
                let path = format!(r"D:\{}{name}", "a".repeat(pad));
                let parts = path_breadcrumbs(&path);
                assert_eq!(parts.last().unwrap().1, path);
                assert!(!is_archive_virtual_path(&path));
                assert_eq!(parse_archive_virtual_path(&path), None);
            }
        }
        let mixed = r"  ArChIvE://D:\中文目录\资料.zip!/图片";
        assert_eq!(parse_archive_virtual_path(mixed), Some((r"D:\中文目录\资料.zip".into(), "图片".into())));
        assert_eq!(path_breadcrumbs(mixed).last().unwrap().0, "图片");
    }

    #[test]
    fn archive_virtual_path_parse_breadcrumbs_and_parent() {
        assert!(is_supported_archive_path(std::path::Path::new(r"C:\test\pkg.ZIP")));
        assert!(is_supported_archive_path(std::path::Path::new(r"C:\test\pkg.rar")));
        assert!(is_supported_archive_path(std::path::Path::new(r"C:\test\pkg.7z")));
        assert!(!is_supported_archive_path(std::path::Path::new(r"C:\test\readme.txt")));
        assert!(!is_supported_archive_path(std::path::Path::new(r"archive://C:\test\pkg.zip")));

        let root = format_archive_virtual_path(r"C:\work\demo.7z", "");
        assert_eq!(root, r"archive://C:\work\demo.7z");
        let sub = format_archive_virtual_path(r"C:\work\demo.7z", r"\src\core\");
        assert_eq!(sub, r"archive://C:\work\demo.7z!/src/core");
        assert_eq!(
            parse_archive_virtual_path(&sub),
            Some((r"C:\work\demo.7z".to_string(), "src/core".to_string()))
        );
        assert_eq!(
            archive_virtual_parent(&sub),
            Some(r"archive://C:\work\demo.7z!/src".to_string())
        );
        assert_eq!(
            archive_virtual_parent(r"archive://C:\work\demo.7z!/src"),
            Some(r"archive://C:\work\demo.7z".to_string())
        );
        assert_eq!(
            archive_virtual_parent(&root),
            Some(r"C:\work".to_string())
        );

        let crumbs = path_breadcrumbs(&sub);
        assert_eq!(crumbs.last().unwrap().0, "core");
        assert_eq!(crumbs.last().unwrap().1, r"archive://C:\work\demo.7z!/src/core");
        let arch_crumb = crumbs.iter().find(|(l, _)| l == "demo.7z").unwrap();
        assert_eq!(arch_crumb.1, r"archive://C:\work\demo.7z");
    }

    #[test]
    fn address_input_resolves_virtual_relative_and_absolute_paths() {
        let nested = std::env::temp_dir().join("luma-addr 空格 测试").join("子目录");
        let parent = nested.parent().unwrap().to_path_buf();
        let base = nested.to_string_lossy().into_owned();
        assert_eq!(resolve_address_input("  ", &base), AddressTarget::Invalid);
        assert_eq!(resolve_address_input("shell:ThisPc", &base), AddressTarget::Navigate("shell:ThisPc".into()));
        assert_eq!(resolve_address_input("SHELL:RecycleBinFolder", &base), AddressTarget::Navigate("SHELL:RecycleBinFolder".into()));
        assert_eq!(
            resolve_address_input(r"  archive://C:\work\资料.zip!/src/根  ", &base),
            AddressTarget::Navigate(r"archive://C:\work\资料.zip!/src/根".into())
        );
        let abs = r"C:\工作 目录\file 'q' 名称.txt";
        assert_eq!(resolve_address_input(abs, &base), AddressTarget::Probe(abs.into()));
        assert_eq!(
            resolve_address_input(&format!("\"{abs}\""), &base),
            AddressTarget::Probe(abs.into())
        );
        assert_eq!(
            resolve_address_input(r"sub dir\报告 1.txt", &base),
            AddressTarget::Probe(nested.join("sub dir").join("报告 1.txt"))
        );
        assert_eq!(
            resolve_address_input(r"..\上一级.txt", &base),
            AddressTarget::Probe(parent.join("上一级.txt"))
        );
        assert_eq!(
            resolve_address_input(r"\rooted\file.txt", &base),
            resolve_address_input(r"C:\rooted\file.txt", &base)
        );
        assert_eq!(
            resolve_address_input(r"\\server\share\dir", &base),
            AddressTarget::Probe(std::path::PathBuf::from(r"\\server\share\dir"))
        );
        assert_eq!(resolve_address_input("relative.txt", "shell:ThisPc"), AddressTarget::Invalid);
        assert_eq!(
            resolve_address_input("relative.txt", r"archive://C:\work\demo.zip!/src"),
            AddressTarget::Invalid
        );
    }

    #[test]
    fn address_timeout_and_escape_preserve_original_location() {
        let mut st = LumaFilesState::new(r"F:\test".into());
        let original = st.current_tab().active().current_path.clone();
        let input = r"\\server\share\report".to_owned();
        st.address_input.set_all(input.clone(), false);
        st.input_focus = InputFocus::AddressBar;
        st.address_pending = Some(AddressPending {
            started: std::time::Instant::now() - std::time::Duration::from_secs(9),
            input: input.clone(), notified: true, tab_id: st.current_tab().id,
            pane: st.current_tab().active_pane, seq: 0, request_id: 0,
        });
        assert!(st.address_pending.as_ref().unwrap().expired());
        st.clear_input_focus();
        assert!(st.address_pending.is_none());
        assert_eq!(st.address_input.text, input);
        assert_eq!(st.current_tab().active().current_path, original);
    }

    #[test]
    fn address_submit_is_invalidated_by_tab_and_pane_switch() {
        let mut st = LumaFilesState::new(r"F:\test".into());
        let tab = st.current_tab().id;
        let pane = st.current_tab().active_pane;
        st.address_pending = Some(AddressPending { started: std::time::Instant::now(), input: String::new(), notified: false, tab_id: tab, pane, seq: 7, request_id: 3 });
        st.address_submit_seq = 7;
        st.add_tab(r"F:\test".into());
        assert!(st.address_pending.is_none());
        assert!(st.address_submit_seq > 7);
        let tab = st.current_tab().id;
        let seq = st.address_submit_seq;
        st.address_pending = Some(AddressPending { started: std::time::Instant::now(), input: String::new(), notified: false, tab_id: tab, pane, seq, request_id: 4 });
        st.activate_pane(PaneId::Right);
        assert!(st.address_pending.is_none());
        assert!(st.address_submit_seq > seq);
    }

    #[test]
    fn delete_identity_detects_replacement_and_falls_back_without_index() {
        let a = DeleteIdentity { volume: Some(1), index: Some(10), is_dir: false, size: 5, modified: 100 };
        let same = DeleteIdentity { volume: Some(1), index: Some(10), is_dir: false, size: 9, modified: 200 };
        assert!(a.same_object(&same));
        let replaced = DeleteIdentity { volume: Some(1), index: Some(11), is_dir: false, size: 5, modified: 100 };
        assert!(!a.same_object(&replaced));
        let fallback = DeleteIdentity { volume: Some(1), index: None, is_dir: false, size: 5, modified: 100 };
        assert!(fallback.same_object(&DeleteIdentity { volume: Some(1), index: None, is_dir: false, size: 5, modified: 100 }));
        assert!(!fallback.same_object(&DeleteIdentity { volume: Some(1), index: None, is_dir: false, size: 6, modified: 100 }));
        assert!(!a.same_object(&DeleteIdentity { volume: Some(1), index: Some(10), is_dir: true, size: 5, modified: 100 }));
    }

    #[test]
    fn delete_confirm_message_lists_count_and_representatives() {
        let mk = |name: &str| DeleteTarget {
            path: std::path::PathBuf::from(format!(r"F:\test\{name}")),
            identity: DeleteIdentity { volume: None, index: None, is_dir: false, size: 0, modified: 0 },
        };
        let one = delete_confirm_message(&[mk("报告.txt")], 0, false);
        assert!(one.starts_with("此操作不可恢复，项目不会进入回收站。\n共 1 项：报告.txt"));
        let many = delete_confirm_message(&[mk("a.txt"), mk("b.txt"), mk("c.txt")], 2, true);
        assert!(many.contains("将从回收站彻底删除"));
        assert!(many.contains("另有 2 项已不存在"));
        assert!(many.contains("共 3 项：a.txt、b.txt 等"));
        let long = delete_confirm_message(&[mk(&"长".repeat(40))], 0, false);
        assert!(long.contains('…'));
    }

    #[test]
    fn delete_confirm_is_invalidated_by_tab_and_pane_switch() {
        let mut st = LumaFilesState::new(r"F:\test".into());
        let tab = st.current_tab().id;
        let pane = st.current_tab().active_pane;
        st.delete_confirm_seq = 3;
        st.delete_prepare = Some(DeletePrepare { tab_id: tab, pane, path: r"F:\test".into(), seq: 3, in_recycle: false });
        st.add_tab(r"F:\test".into());
        assert!(st.delete_prepare.is_none());
        assert!(st.delete_confirm_seq > 3);
        let tab = st.current_tab().id;
        let seq = st.delete_confirm_seq;
        st.delete_pending = Some(DeletePending { tab_id: tab, pane, path: r"F:\test".into(), seq, targets: Vec::new(), in_recycle: false });
        st.activate_pane(PaneId::Right);
        assert!(st.delete_pending.is_none());
        assert!(st.delete_confirm_seq > seq);
    }

    #[test]
    fn menu_selection_preserves_primary_order_and_rejects_stale_results() {
        let mut st = LumaFilesState::new(r"F:\test".into());
        let tab = st.current_tab().id;
        let pane = st.current_tab().active_pane;
        let paths = vec![String::from(r"F:\test\b"), String::from(r"F:\test\a")];
        let p = st.current_tab_mut().pane_mut(pane);
        p.entries = vec![mk_row("a", true, 0, 0, None), mk_row("b", false, 0, 0, None)];
        p.primary_selected = Some(paths[0].clone());
        p.selected_paths = paths.iter().cloned().collect();
        let request = p.active_request_id;
        st.ctx_menu_session_id = 9;
        st.ctx_menu_target_path = Some(paths[0].clone());
        st.active_popup = ActivePopup::ContextMenu { x: 4, y: 7, pane, submenu: None };
        assert_eq!(st.menu_selection(None), Some((paths.clone(), vec![false, true])));
        assert_eq!(st.menu_selection(None), st.menu_selection(Some(false)));
        assert!(st.menu_targets_match(9, tab, pane, request, &paths));
        assert!(!st.menu_targets_match(8, tab, pane, request, &paths));
        assert!(!st.menu_targets_match(9, tab, pane, request.wrapping_add(1), &paths));
        st.closing_ctx_menu = true;
        assert!(!st.menu_targets_match(9, tab, pane, request, &paths));
        st.closing_ctx_menu = false;
        let p = st.current_tab_mut().pane_mut(pane);
        p.selected_paths.remove(&paths[1]);
        p.selected_paths.insert(r"F:\test\c".to_owned());
        assert!(st.menu_selection(None).is_none());
        assert!(!st.menu_targets_match(9, tab, pane, request, &paths));
    }

    #[test]
    fn image_verb_is_only_replaced_when_the_builtin_is_present() {
        let mut st = LumaFilesState::new(r"F:\fixtures".into());
        let path = r"F:\fixtures\photo.png".to_string();
        st.current_tab_mut().left.selected_paths.insert(path.clone());
        st.current_tab_mut().left.primary_selected = Some(path.clone());
        st.ctx_menu_target_path = Some(path);
        let entry = |label: &str| ShellExtEntry {
            command: format!("icom:0:{label}"), id:label.into(), label:label.into(),
            placement:Default::default(), sub_items:vec![], icon_bgra:None,
            scope:crate::shell_ext::ShellExtScope::File,
        };
        let items = vec![entry("编辑(E)"),entry("设置为桌面背景(B)")];
        assert_eq!(st.begin_menu_extensions("file",items.clone()),1);
        assert_eq!(st.active_ext_verbs[0].placement.anchor,"set_wallpaper");
        assert_eq!(crate::shell_ext::display_label(&st.active_ext_verbs[0].label),"编辑");
        assert_eq!(st.active_ext_verbs[0].command,"icom:0:编辑(E)");
        st.current_tab_mut().left.selected_paths.insert("second.png".into());
        assert_eq!(st.begin_menu_extensions("file",items),2);
    }

    #[test]
    fn grouping_preserves_real_commands_and_pins_late_rows() {
        let mut st = LumaFilesState::new(r"F:\test".into());
        let item = |id: &str, anchor: &str| ShellExtEntry {
            id: id.into(), label: id.into(), command: format!("icom:0:{id}"),
            scope: crate::shell_ext::ShellExtScope::File, icon_bgra: None, sub_items: vec![],
            placement: shell_protocol::menu_policy::MenuPlacement {
                app: Some(("verified".into(),"Reader".into())),
                anchor: anchor.into(), before: id == "print", ..Default::default()
            },
        };
        let builtins = [("open",false), ("rename",true)];
        let pair = vec![item("edit","rename"),item("print","rename")];
        st.ctx_menu_cfg.extension_layout = "system".into();
        assert_eq!(st.begin_menu_extensions("file", pair.clone()), 1);
        assert_eq!(st.active_ext_verbs[0].label, "Reader");
        assert!(st.active_ext_verbs[0].sub_items[1].separator_before);
        st.active_popup = ActivePopup::ContextMenu { x:1,y:2,pane:PaneId::Left,submenu:Some(FileCtxSubmenu::ExtSub(0)) };
        st.submenu_anim.opening = true;
        assert!(st.menu_has_command("icom:0:print"));
        assert!(!st.menu_has_command("luma-group:0"));
        let (first, fixed) = st.arranged_menu(&builtins);
        assert_eq!(first, [(false,0,false),(true,0,true),(false,1,false)]);
        assert_eq!(st.append_menu_extensions("file", pair.clone()), 0);
        st.merge_live_extensions("file", vec![item("late","top")], false);
        let (next, count) = st.arranged_menu(&builtins);
        assert_eq!(fixed, count);
        assert_eq!(&next[..fixed], &first);
        assert_eq!(next[fixed], (true,1,false));
        st.begin_menu_extensions("file", vec![]);
        st.merge_live_extensions("file", pair.clone(), true);
        assert_eq!(st.arranged_menu(&builtins).0, first);
        st.ctx_menu_cfg.extension_layout = "custom".into();
        st.ctx_menu_cfg.extension_anchors.insert("menu:file:print".into(), "top".into());
        assert_eq!(st.begin_menu_extensions("file", pair.clone()), 2);
        assert_eq!(st.arranged_menu(&builtins).0[0], (true,1,false));
        st.ctx_menu_cfg.disabled_shell_ext_ids.push("menu:file:print".into());
        assert_eq!(st.begin_menu_extensions("file", pair), 1);
        assert_eq!(st.active_ext_verbs[0].label, "edit");
    }

    #[cfg(windows)]
    #[test]
    fn this_pc_and_multi_drive_menu_use_shell_specific_actions() {
        use crate::renderer::win::{FilesRenderer, HitTarget};
        let mut st = LumaFilesState::new("shell:ThisPc".into());
        st.ctx_menu_cfg.load_shell_extensions = true;
        st.shell_ext_catalog.background.push(ShellExtEntry {
            id: "ext:bg:editor".into(), command: "editor.exe".into(), label: "Editor".into(),
            scope: crate::shell_ext::ShellExtScope::Background, icon_bgra: None, sub_items: vec![],
            placement: Default::default(),
        });
        st.current_tab_mut().left.current_path = r"C:\docs".into();
        st.begin_background_menu(PaneId::Left);
        assert_eq!(st.active_ext_verbs.len(), 1);
        for path in ["archive://C:/x.zip!/", "shell:RecycleBinFolder", "shell:ThisPc"] {
            st.current_tab_mut().left.current_path = path.into();
            st.begin_background_menu(PaneId::Left);
            assert!(st.active_ext_verbs.is_empty());
        }
        st.active_popup = ActivePopup::BlankContextMenu { x: 0, y: 0, pane: PaneId::Left, submenu: None };
        st.last_undo_label = Some("删除".into());
        let (m, actions, _) = FilesRenderer::floating_model(&st);
        assert!(m.rows.iter().any(|r| r.label == "粘贴" && r.disabled));
        for id in ["add_network", "undo", "computer_properties"] {
            assert!(actions.iter().any(|a| matches!(a, HitTarget::BlankAction(act) if *act == id)));
        }
        assert!(!actions.iter().any(|a| matches!(a, HitTarget::BlankAction("new_menu" | "open_terminal") | HitTarget::CtxRunShellExt(_))));
        let pane = &mut st.current_tab_mut().left;
        pane.selected_paths = [r"C:\".to_owned(), r"D:\".to_owned()].into_iter().collect();
        let (menu, actions, _) = FilesRenderer::file_menu_model(&st, PaneId::Left, None);
        assert!(menu.plain_width.is_some() && menu.tags.is_empty());
        assert!(actions.iter().any(|a| matches!(a, HitTarget::CtxAction("open_drives"))));
        assert!(actions.iter().any(|a| matches!(a, HitTarget::CtxAction("properties"))));
        assert!(!actions.iter().any(|a| matches!(a, HitTarget::CtxAction("cut" | "rename" | "delete" | "zip"))));
    }

    #[cfg(windows)]
    #[test]
    fn row_model_maps_custom_and_grouped_targets_after_async_append() {
        use crate::renderer::win::{FilesRenderer, HitTarget};
        let mut st = LumaFilesState::new(r"F:\fixtures".into());
        let leaf = |id: &str| ShellExtEntry {
            id: id.into(), command: format!("icom:0:{id}"), label: id.into(),
            scope: crate::shell_ext::ShellExtScope::File, icon_bgra: None, sub_items: vec![],
            placement: shell_protocol::menu_policy::MenuPlacement {
                app: Some(("app1".into(), "Reader".into())), before: id == "second",
                anchor:"copy".into(), ..Default::default()
            },
        };
        let pair = vec![leaf("first"), leaf("second")];
        st.ctx_menu_cfg.extension_layout = "system".into();
        st.begin_menu_extensions("file", pair.clone());
        st.append_menu_extensions("file", vec![leaf("later")]);
        let (m, actions, sub) = FilesRenderer::file_menu_model(&st, PaneId::Left, Some(FileCtxSubmenu::ExtSub(0)));
        let slot = m.rows.iter().position(|r| r.active).unwrap();
        assert_eq!(m.rows[slot].label, "Reader");
        assert!(matches!(actions[slot+1], HitTarget::CtxAction("copy")));
        assert_eq!(m.child_separators, [false,true]);
        assert!(matches!(&sub[1], HitTarget::CtxRunShellExt(cmd) if cmd == "icom:0:second"));
        assert_eq!(m.rows[m.fixed_rows].label, "later");
        assert!(matches!(&actions[m.fixed_rows], HitTarget::CtxRunShellExt(cmd) if cmd == "icom:0:later"));
        st.ctx_menu_cfg.extension_layout = "custom".into();
        st.ctx_menu_cfg.extension_order = vec!["menu:file:second".into(), "menu:file:first".into()];
        st.begin_menu_extensions("file", pair);
        let (m, actions, _) = FilesRenderer::file_menu_model(&st, PaneId::Left, None);
        let n = m.rows.len();
        assert!(m.rows[n-2].separator);
        assert!(matches!(&actions[n-2], HitTarget::CtxRunShellExt(cmd) if cmd == "icom:0:second"));
        assert!(matches!(&actions[n-1], HitTarget::CtxRunShellExt(cmd) if cmd == "icom:0:first"));
    }

    #[test]
    fn async_menu_tail_keeps_scroll_and_submenu_and_deduplicates() {
        let mut st = LumaFilesState::new(r"F:\test".into());
        let item = |id: &str| ShellExtEntry {
            placement: Default::default(),
            id: id.into(), label: id.into(), command: id.into(),
            scope: crate::shell_ext::ShellExtScope::File, icon_bgra: None, sub_items: vec![],
        };
        let mut first = item("first");
        first.sub_items.push(crate::shell_ext::ShellExtSubItem { separator_before: false, label: "child".into(), command: "child".into() });
        let next = item("next");
        let popup = ActivePopup::ContextMenu {
            x: 2, y: 3, pane: PaneId::Left, submenu: Some(FileCtxSubmenu::ExtSub(0)),
        };
        st.active_popup = popup.clone();
        st.ctx_menu_scroll_y = 32.;
        st.ctx_menu_locked_win_pos = Some((7, 80, 90, true));
        st.active_ext_verbs.push(first.clone());
        assert_eq!(st.append_menu_extensions("file", vec![next.clone(), first.clone(), next.clone()]), 1);
        assert_eq!(st.active_ext_verbs, vec![first, next]);
        assert_eq!(st.ctx_menu_scroll_y, 32.);
        assert_eq!(st.active_popup, popup);
        assert_eq!(st.ctx_menu_locked_win_pos, Some((7, 80, 90, true)));
        st.submenu_anim.opening = true;
        assert!(st.menu_has_command("child"));
        assert!(!st.menu_has_command("first"));
        st.submenu_anim.opening = false;
        assert!(!st.menu_has_command("child"));
        assert!(st.menu_has_command("next"));
        st.closing_ctx_menu = true;
        assert!(!st.menu_has_command("next"));
        st.ctx_menu_cfg.load_shell_extensions = false;
        assert_eq!(st.append_menu_extensions("file", vec![item("disabled")]), 0);
    }

    #[test]
    fn panel_close_only_completes_for_its_own_exit() {
        let mut st = LumaFilesState::new("C:\\".into());
        for panel in [ActivePopup::SettingsModal,ActivePopup::ColumnChooserModal,
            ActivePopup::CrossVolumeBackupsModal,ActivePopup::PropertiesModal] {
            st.open_popup(panel.clone());
            st.closing_ctx_menu=true;
            st.complete_ctx_menu_close();
            assert_eq!(st.active_popup,panel);
            st.closing_ctx_menu=true;
            st.ctx_menu_anim.close_to_origin();
            st.complete_ctx_menu_close();
            assert_eq!(st.active_popup,ActivePopup::None);
        }
    }

    #[test]
    fn r250_modal_opened_during_ctx_menu_close_is_not_dismissed() {
        let mut st = LumaFilesState::new("C:\\".into());
        // Simulate right-click ContextMenu -> click "属性":
        // close_popup_animated sets closing_ctx_menu = true while active_popup is ContextMenu.
        st.active_popup = ActivePopup::ContextMenu {
            x: 100,
            y: 120,
            pane: PaneId::Left,
            submenu: None,
        };
        st.closing_ctx_menu = true;

        // Opening PropertiesModal via open_popup clears closing_ctx_menu immediately.
        st.open_popup(ActivePopup::PropertiesModal);
        assert!(!st.closing_ctx_menu);
        assert_eq!(st.active_popup, ActivePopup::PropertiesModal);

        // Even if a closing timer fires while a modal is active, complete_ctx_menu_close
        // must NOT clobber the modal.
        st.closing_ctx_menu = true;
        st.complete_ctx_menu_close();
        assert!(!st.closing_ctx_menu);
        assert_eq!(st.active_popup, ActivePopup::PropertiesModal);

        // Same guarantee for async OpenWithModal.
        st.active_popup = ActivePopup::OpenWithModal;
        st.closing_ctx_menu = true;
        st.complete_ctx_menu_close();
        assert!(!st.closing_ctx_menu);
        assert_eq!(st.active_popup, ActivePopup::OpenWithModal);

        // Normal context-menu close still transitions to ActivePopup::None.
        st.active_popup = ActivePopup::BlankContextMenu {
            x: 20,
            y: 40,
            pane: PaneId::Left,
            submenu: None,
        };
        st.closing_ctx_menu = true;
        st.complete_ctx_menu_close();
        assert!(!st.closing_ctx_menu);
        assert_eq!(st.active_popup, ActivePopup::None);
    }
    #[test]
    fn pane_loading_timeout_resets_stuck_pane_and_sets_fallback_error() {
        let mut st = LumaFilesState::new(r"C:\demo".into());
        let t0 = std::time::Instant::now();
        {
            let pane = &mut st.current_tab_mut().left;
            pane.start_loading();
            pane.loading_started_at = Some(t0);
        }
        assert!(st.has_any_loading_pane());
        assert_eq!(
            st.sweep_loading_timeouts(t0 + std::time::Duration::from_secs(5), PANE_LOADING_TIMEOUT),
            0
        );
        assert!(st.current_tab().left.loading);

        assert_eq!(
            st.sweep_loading_timeouts(
                t0 + PANE_LOADING_TIMEOUT + std::time::Duration::from_secs(1),
                PANE_LOADING_TIMEOUT
            ),
            1
        );
        assert!(!st.current_tab().left.loading);
        assert!(st.current_tab().left.loading_started_at.is_none());
        assert!(st.current_tab().left.error_message.is_some());
        assert!(!st.has_any_loading_pane());
    }

    #[test]
    fn floating_context_anchors_cover_all_right_click_sources() {
        for popup in [
            ActivePopup::TabContextMenu { x: 91, y: 23, tab_idx: 0 },
            ActivePopup::ContextMenu { x: 91, y: 23, pane: PaneId::Left, submenu: Some(FileCtxSubmenu::SendTo) },
            ActivePopup::BlankContextMenu { x: 91, y: 23, pane: PaneId::Right, submenu: Some(BlankSubmenu::View) },
            ActivePopup::ColumnMenu { x: 91, y: 23 },
            ActivePopup::SidebarContextMenu { x: 91, y: 23, path: String::new(), label: String::new() },
            ActivePopup::EditContextMenu { x: 91, y: 23 },
            ActivePopup::NewMenu { x: 91, y: 23 },
        ] {
            assert_eq!(popup.floating_anchor(), Some((91, 23)));
            assert!(popup.is_animated_context_menu());
        }
        assert!(ActivePopup::QuickLookModal.floating_anchor().is_none());
        assert!(ActivePopup::ColumnChooserModal.floating_anchor().is_none());
        assert!(ActivePopup::None.floating_anchor().is_none());
    }

    #[test]
    fn d15_view_menu_and_more_menu_open_with_spring_animation() {
        let mut st = LumaFilesState::new("C:\\Users\\Demo".into());
        assert!(ActivePopup::ViewMenu.is_animated_context_menu());
        assert!(ActivePopup::MoreMenu.is_animated_context_menu());
        assert!(ActivePopup::SortMenu.is_animated_context_menu());
        assert!(ActivePopup::ColumnMenu { x: 100, y: 120 }.is_animated_context_menu());

        st.open_animated_popup(ActivePopup::MoreMenu, 980.0, 114.0);
        assert_eq!(st.active_popup, ActivePopup::MoreMenu);
        assert_eq!(st.floating_anchor(), Some((980, 114)));
        assert!(!st.closing_ctx_menu);
        assert!(st.ctx_menu_anim.progress.target > 0.99);
        assert!(st.ctx_menu_anim.progress.value < 0.5);

        st.open_animated_popup(ActivePopup::ViewMenu, 840.0, 114.0);
        assert_eq!(st.active_popup, ActivePopup::ViewMenu);
        assert_eq!(st.floating_anchor(), Some((840, 114)));
        assert!(st.ctx_menu_anim.progress.target > 0.99);
    }

    #[test]
    fn category_scope_counts_visible_directories_and_respects_manual_choices() {
        let mut st = LumaFilesState::new(r"C:\Pictures".into());
        assert_eq!(st.category_source(st.current_tab().active()), "按目录名识别");
        let tab = st.current_tab_mut();
        tab.right.navigate_to(r"D:\Album".into());
        tab.dual_pane = true;
        let key = normalize_path_key(r"D:\Album");
        assert_eq!(st.category_scope(FolderTemplate::Pictures), (0,0));
        st.folder_templates.insert(key.clone(), FolderTemplate::Pictures);
        assert_eq!(st.category_source(&st.current_tab().right), "手动指定");
        assert_eq!(st.category_scope(FolderTemplate::Pictures), (1,0));
        st.folder_view_overrides.insert(key, ViewStyle::Tiles);
        assert_eq!(st.category_scope(FolderTemplate::Pictures), (1,1));
        st.current_tab_mut().right.search_active = true;
        assert_eq!(st.category_scope(FolderTemplate::Pictures), (0,0));
    }

    #[test]
    fn folder_template_view_follows_history_and_per_folder_override() {
        let mut st = LumaFilesState::new("shell:ThisPc".into());
        assert_eq!(detect_folder_template("此电脑", &[]), FolderTemplate::Devices);
        assert_eq!(st.active_view(), ViewStyle::Columns);
        st.folder_view_overrides.insert(normalize_path_key("shell:ThisPc"), ViewStyle::Details);
        assert_eq!(st.active_view(), ViewStyle::Details);
        st.current_tab_mut().left.navigate_to(r"D:\Pictures".into());
        assert_eq!(st.active_view(), ViewStyle::LargeIcons);
        st.default_view = ViewStyle::List;
        st.current_tab_mut().left.navigate_to(r"D:\Other".into());
        assert_eq!(st.active_view(), ViewStyle::List);
        st.folder_templates.insert(normalize_path_key(r"D:\Other"), FolderTemplate::Videos);
        assert_eq!(st.active_view(), ViewStyle::LargeIcons);
        st.folder_view_overrides.insert(normalize_path_key(r"D:\Other"), ViewStyle::Tiles);
        st.current_tab_mut().left.go_back().unwrap();
        assert_eq!(st.active_view(), ViewStyle::LargeIcons);
        st.current_tab_mut().left.go_back().unwrap();
        assert_eq!(st.active_view(), ViewStyle::Details);
        st.current_tab_mut().left.go_forward().unwrap();
        assert_eq!(st.active_view(), ViewStyle::LargeIcons);
        st.current_tab_mut().left.go_forward().unwrap();
        assert_eq!(st.active_view(), ViewStyle::Tiles);
        st.current_tab_mut().right.navigate_to(r"D:\Downloads".into());
        assert_eq!(st.pane_view(&st.current_tab().right), ViewStyle::Details);
        assert_eq!(st.effective_group_by(&st.current_tab().right), GroupByField::Modified);
    }

    #[test]
    fn drive_icon_source_is_independent_of_capacity_and_display_label() {
        let mut row = mk_row("Google Drive (H:)", true, 0, 0, None);
        row.full_path = PathBuf::from("H:\\");
        assert_eq!(row.drive_root(), Some("H:\\"));
        row.full_path = PathBuf::from("H:\\Photos");
        assert!(row.drive_root().is_none());
        row.full_path = PathBuf::from("H:");
        assert!(row.drive_root().is_none());
    }

    #[test]
    fn device_sections_keep_original_indices_when_filtered_and_collapsed() {
        let mut st = LumaFilesState::new("shell:ThisPc".into());
        let mut network = mk_row("remote", true, 0, 0, None);
        network.file_type = "网络驱动器".into();
        st.current_tab_mut().left.entries = vec![network, mk_row("local", true, 0, 0, None)];
        let layout = st.row_layout(&st.current_tab().left, st.active_view());
        assert_eq!((layout.original(0), layout.position(0)), (1, Some(1)));
        let tiles = st.row_layout(&st.current_tab().left, ViewStyle::Tiles);
        assert_eq!(tiles.device_sections.as_ref().unwrap().len(), 2);
        assert!(st.row_layout(&st.current_tab().left, ViewStyle::LargeIcons).device_sections.is_none());
        st.collapsed_groups.insert("网络位置".into());
        st.invalidate_layouts();
        let layout = st.row_layout(&st.current_tab().left, ViewStyle::Columns);
        assert_eq!(layout.count(), 1);
        assert_eq!(layout.position(0), None);
        let details = st.row_layout(&st.current_tab().left, ViewStyle::Details);
        assert_eq!(details.count(), 2);
        assert!(details.device_sections.is_none());
        st.current_tab_mut().left.search_active = true;
        let results = st.row_layout(&st.current_tab().left, ViewStyle::Columns);
        assert!(results.device_sections.is_none());
    }

    #[test]
    fn d18_recursive_folder_sizes_defaults_false_and_d4_extension_width_and_toggle() {
        let mut st = LumaFilesState::new("C:\\Users\\Demo".into());
        assert!(!st.recursive_folder_sizes);
        assert_eq!(DetailsColumnWidths::default().extension, 96.0);
        assert!(st.toggle_extra_column("System.Author"));
        assert_eq!(st.extra_columns, vec!["System.Author".to_string()]);
        assert!(!st.toggle_extra_column("System.Author"));
        assert!(st.extra_columns.is_empty());
    }

    #[test]
    fn quicklook_reopens_from_current_frame_without_changing_anchor() {
        let mut st = LumaFilesState::new(r"C:\Users\Demo".into());
        st.motion_level = MotionLevel::Full;
        st.open_popup(ActivePopup::QuickLookModal);
        st.trigger_modal_open(120., 80.);
        for _ in 0..20 { st.step_ui_anims(1. / 60.); }
        st.close_quicklook();
        st.step_ui_anims(0.05);
        let before = st.modal_anim.progress.value;
        assert!(before > 0. && before < 1.);
        st.open_popup(ActivePopup::QuickLookModal);
        st.trigger_modal_open(400., 300.);
        assert_eq!(st.modal_anim.progress.value, before);
        assert_eq!((st.modal_anim.origin_x, st.modal_anim.origin_y), (120., 80.));
        st.step_ui_anims(1. / 60.);
        assert!(st.modal_anim.progress.value > before);
        for _ in 0..20 { st.step_ui_anims(1. / 60.); }
        assert_eq!(st.active_popup, ActivePopup::QuickLookModal);
        assert_eq!(st.modal_anim.progress.value, 1.);
    }

    #[test]
    fn quicklook_close_animates_to_origin_and_snaps_when_motion_off() {
        let mut st = LumaFilesState::new("C:\\Users\\Demo".into());
        st.motion_level = MotionLevel::Full;
        st.open_popup(ActivePopup::QuickLookModal);
        st.trigger_modal_open(240.0, 180.0);
        while st.step_ui_anims(1.0 / 60.0) {}
        assert_eq!(st.active_popup, ActivePopup::QuickLookModal);
        assert!(!st.closing_quicklook);
        assert!((st.modal_anim.progress.value - 1.0).abs() < 0.01);

        st.quick_look_hold_mode = true;
        st.close_quicklook();
        assert!(!st.quick_look_hold_mode);
        assert!(st.closing_quicklook);
        assert_eq!(st.active_popup, ActivePopup::QuickLookModal);
        assert!(st.modal_anim.active);

        // Step midway: should still be closing with progress decreasing
        let _ = st.step_ui_anims(0.05);
        assert!(st.closing_quicklook);
        assert!(st.modal_anim.progress.value < 1.0);

        // Step to completion: clears closing_quicklook and active_popup
        for _ in 0..30 {
            st.step_ui_anims(1.0 / 60.0);
        }
        assert!(!st.closing_quicklook);
        assert_eq!(st.active_popup, ActivePopup::None);

        // MotionLevel::Off closes immediately
        st.motion_level = MotionLevel::Off;
        st.open_popup(ActivePopup::QuickLookModal);
        st.quick_look_hold_mode = true;
        st.close_quicklook();
        assert!(!st.quick_look_hold_mode);
        assert!(!st.closing_quicklook);
        assert_eq!(st.active_popup, ActivePopup::None);
    }

    #[test]
    fn path_depth_computes_virtual_drive_and_unc_levels() {
        assert_eq!(path_depth(""), 0);
        assert_eq!(path_depth("shell:ThisPc"), 0);
        assert_eq!(path_depth("shell:RecycleBinFolder"), 0);
        assert_eq!(path_depth("C:"), 1);
        assert_eq!(path_depth("C:\\"), 1);
        assert_eq!(path_depth("C:\\Users"), 2);
        assert_eq!(path_depth("C:\\Users\\"), 2);
        assert_eq!(path_depth("C:\\Users\\Alice\\Documents"), 4);
        assert_eq!(path_depth("\\\\server\\share"), 2);
        assert_eq!(path_depth("\\\\server\\share\\sub"), 3);
    }
}


include!("inspection.rs");

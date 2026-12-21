//! Platform-independent dual-mode `Alt+Tab` switcher, `Alt+\`` same-app cycler,
//! and per-window temporary alias tags (`Agent`, `终端`, `调试`, custom).

use shell_protocol::{MonitorId, WindowId};
use std::collections::HashMap;

// 单页缩略图使用 32 MiB 像素预算，最小按每张 96 × 64 预留。
pub const PREVIEW_PAGE_PIXELS: usize = 8 * 1024 * 1024;
pub const MAX_PAGE_PREVIEWS: usize = PREVIEW_PAGE_PIXELS / (96 * 64);

pub fn preview_bounds(count: usize) -> (u32, u32) {
    let pixels = PREVIEW_PAGE_PIXELS / count.clamp(1, MAX_PAGE_PREVIEWS);
    let scale = (pixels as f64 / (720. * 460.)).sqrt().min(1.);
    ((720. * scale) as u32, (460. * scale) as u32)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SwitcherWindowItem {
    pub id: WindowId,
    pub title: String,
    pub app_group: String,
    pub monitor: MonitorId,
    pub monitor_tag: String,
    pub icon_key: Option<u64>,
    pub alias: Option<String>,
    pub is_minimized: bool,
}

impl SwitcherWindowItem {
    pub fn display_title(&self) -> String {
        if let Some(alias) = &self.alias
            && !alias.is_empty()
        {
            format!("[{alias}] {}", self.title)
        } else {
            self.title.clone()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppGroupBucket {
    pub app_name: String,
    pub icon_key: Option<u64>,
    pub window_indices: Vec<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AltTabViewMode {
    Mru,
    AppGroups,
}

/// Built-in quick alias presets for one-click right-click tagging of multi-instance windows.
pub const ALIAS_PRESETS: &[&str] = &["Agent", "终端", "调试", "文档", "构建"];

#[derive(Debug, Default)]
pub struct AltTabState {
    pub visible: bool,
    pub view_mode: AltTabViewMode,
    pub items: Vec<SwitcherWindowItem>,
    pub groups: Vec<AppGroupBucket>,
    pub selected_idx: usize,
    pub hovered_group_idx: Option<usize>,
    /// Most-recently-used window focus history (index 0 = current foreground, 1 = previous).
    mru_order: Vec<WindowId>,
    /// Temporary user-assigned window alias tags (cleared when window closes).
    aliases: HashMap<WindowId, String>,
}

impl Default for AltTabViewMode {
    fn default() -> Self {
        Self::Mru
    }
}

impl AltTabState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Records a foreground focus change into the MRU stack.
    pub fn record_focus(&mut self, id: WindowId) {
        self.mru_order.retain(|&w| w != id);
        self.mru_order.insert(0, id);
        if self.mru_order.len() > 64 {
            self.mru_order.truncate(64);
        }
    }

    /// Removes a closed window from MRU history and clears its temporary alias.
    pub fn remove_window(&mut self, id: WindowId) {
        self.mru_order.retain(|&w| w != id);
        self.aliases.remove(&id);
    }

    pub fn set_alias(&mut self, id: WindowId, alias: Option<String>) {
        match alias {
            Some(a) if !a.trim().is_empty() => {
                self.aliases.insert(id, a.trim().chars().take(16).collect());
            }
            _ => {
                self.aliases.remove(&id);
            }
        }
    }

    pub fn alias_for(&self, id: WindowId) -> Option<&str> {
        self.aliases.get(&id).map(|s| s.as_str())
    }

    /// Orders candidate windows by MRU history (most recently focused first).
    pub fn sort_by_mru(&self, mut candidates: Vec<SwitcherWindowItem>) -> Vec<SwitcherWindowItem> {
        for item in &mut candidates {
            item.alias = self.aliases.get(&item.id).cloned();
        }
        candidates.sort_by_key(|item| {
            self.mru_order
                .iter()
                .position(|&w| w == item.id)
                .unwrap_or(usize::MAX)
        });
        candidates
    }

    /// Fast-tap `Alt+Tab` (< 180ms): returns the previous MRU window immediately without UI.
    pub fn fast_switch_target(&self, candidates: Vec<SwitcherWindowItem>) -> Option<WindowId> {
        let ordered = self.sort_by_mru(candidates);
        ordered.get(1).or_else(|| ordered.first()).map(|w| w.id)
    }

    /// `Alt+\`` (backtick): cycles to the next window belonging to the same app group as the
    /// currently focused window.
    pub fn same_app_next_target(
        &self,
        active: Option<WindowId>,
        candidates: Vec<SwitcherWindowItem>,
    ) -> Option<WindowId> {
        let ordered = self.sort_by_mru(candidates);
        let current = active
            .and_then(|aid| ordered.iter().find(|w| w.id == aid))
            .or_else(|| ordered.first())?;
        let group = &current.app_group;
        let peers: Vec<WindowId> = ordered
            .iter()
            .filter(|w| w.app_group.eq_ignore_ascii_case(group))
            .map(|w| w.id)
            .collect();
        if peers.len() <= 1 {
            return None;
        }
        let pos = peers.iter().position(|&id| id == current.id).unwrap_or(0);
        Some(peers[(pos + 1) % peers.len()])
    }

    /// Opens the expanded dual-view `Alt+Tab` overlay (MRU + App Groups).
    pub fn open(&mut self, candidates: Vec<SwitcherWindowItem>, reverse: bool) {
        self.items = self.sort_by_mru(candidates);
        self.rebuild_groups();
        self.visible = !self.items.is_empty();
        self.view_mode = AltTabViewMode::Mru;
        self.hovered_group_idx = None;
        if self.items.len() >= 2 {
            self.selected_idx = if reverse {
                self.items.len() - 1
            } else {
                1
            };
        } else {
            self.selected_idx = 0;
        }
    }

    pub fn step_selection(&mut self, delta: isize) {
        let len = self.items.len();
        if len == 0 {
            self.selected_idx = 0;
            return;
        }
        self.selected_idx = (self.selected_idx as isize + delta).rem_euclid(len as isize) as usize;
    }

    pub fn select_index(&mut self, idx: usize) {
        if idx < self.items.len() {
            self.selected_idx = idx;
        }
    }

    pub fn hover_group(&mut self, group_idx: Option<usize>) {
        self.hovered_group_idx = group_idx;
        if let Some(gi) = group_idx
            && let Some(bucket) = self.groups.get(gi)
            && let Some(&first_win) = bucket.window_indices.first()
        {
            self.selected_idx = first_win;
        }
    }

    pub fn selected_window(&self) -> Option<&SwitcherWindowItem> {
        self.items.get(self.selected_idx)
    }

    pub fn close(&mut self, commit: bool) -> Option<WindowId> {
        if !self.visible {
            return None;
        }
        self.visible = false;
        self.hovered_group_idx = None;
        if commit {
            self.items.get(self.selected_idx).map(|w| w.id)
        } else {
            None
        }
    }

    fn rebuild_groups(&mut self) {
        self.groups.clear();
        let mut map: HashMap<String, usize> = HashMap::new();
        for (idx, item) in self.items.iter().enumerate() {
            let key = item.app_group.to_lowercase();
            if let Some(&gi) = map.get(&key) {
                self.groups[gi].window_indices.push(idx);
            } else {
                let gi = self.groups.len();
                map.insert(key, gi);
                self.groups.push(AppGroupBucket {
                    app_name: item.app_group.clone(),
                    icon_key: item.icon_key,
                    window_indices: vec![idx],
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk(hwnd: isize, title: &str, group: &str) -> SwitcherWindowItem {
        SwitcherWindowItem {
            id: WindowId::new(hwnd, 1),
            title: title.to_string(),
            app_group: group.to_string(),
            monitor: MonitorId(1),
            monitor_tag: "主屏".to_string(),
            icon_key: None,
            alias: None,
            is_minimized: false,
        }
    }

    #[test]
    fn fast_tap_mru_and_same_app_backtick_and_aliases() {
        let mut st = AltTabState::new();
        let w1 = WindowId::new(1, 1);
        let w2 = WindowId::new(2, 1);
        let w3 = WindowId::new(3, 1);
        st.record_focus(w1);
        st.record_focus(w2);
        st.record_focus(w3);
        st.set_alias(w1, Some("Agent".into()));

        let list = || {
            vec![
                mk(1, "Terminal 1", "WindowsTerminal"),
                mk(2, "Edge", "msedge"),
                mk(3, "Terminal 2", "WindowsTerminal"),
            ]
        };

        // MRU order: w3 (current), w2 (previous), w1
        assert_eq!(st.fast_switch_target(list()), Some(w2));

        // Alt+` cycles from w3 -> w1 (both WindowsTerminal)
        assert_eq!(st.same_app_next_target(Some(w3), list()), Some(w1));

        // Open overlay selects previous window (w2) and builds 2 app groups
        st.open(list(), false);
        assert_eq!(st.selected_window().unwrap().id, w2);
        assert_eq!(st.groups.len(), 2);
        assert_eq!(st.items[2].display_title(), "[Agent] Terminal 1");

        // Cleanup alias on close
        st.remove_window(w1);
        assert_eq!(st.alias_for(w1), None);
    }
}

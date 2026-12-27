//! 标签移交只传视图状态，目录内容由接收窗口重新读取。
use crate::state::PaneState;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Snapshot {
    back: Vec<String>,
    forward: Vec<String>,
    selected: HashSet<String>,
    primary: Option<String>,
    anchor: Option<String>,
    x: f32,
    y: f32,
    pub query: String,
    // 旧版按此字段决定是否传搜索根，新版始终使用各窗格路径。
    local: bool,
    #[serde(default)]
    draft: String,
    #[serde(default)]
    pub loaded: usize,
}
impl Snapshot {
    pub fn capture(p: &PaneState) -> Self {
        Self {
            back: p.history_back.clone(),
            forward: p.history_forward.clone(),
            selected: p.selected_paths.clone(),
            primary: p.primary_selected.clone(),
            anchor: p
                .selection_anchor
                .and_then(|i| p.entries.get(i))
                .map(|r| r.full_path.to_string_lossy().into_owned()),
            x: p.details_scroll_x,
            y: p.scroll_y,
            query: if p.search_active && !p.content_pending {
                p.search_query.clone()
            } else {
                String::new()
            },
            local: true,
            draft: if p.content_pending { p.search_query.clone() } else { String::new() },
            loaded: if p.structured_search && !p.content_pending {
                p.entries.len()
            } else {
                0
            },
        }
    }
    /// 连续交换时沿用尚未恢复的页和选择，不能用过渡中的空列表覆盖。
    pub fn for_swap(p: &PaneState) -> Self {
        let mut snapshot = Self::capture(p);
        if let Some((request, waiting)) = &p.handoff
            && *request == p.active_request_id
            && waiting.query == snapshot.query
            && !p.content_pending
        {
            snapshot.loaded = snapshot.loaded.max(waiting.loaded);
            if p.selected_paths.is_empty() && p.primary_selected.is_none() {
                snapshot.selected.clone_from(&waiting.selected);
                snapshot.primary.clone_from(&waiting.primary);
                snapshot.anchor.clone_from(&waiting.anchor);
                snapshot.x = waiting.x;
                snapshot.y = waiting.y;
            }
        }
        snapshot
    }

    pub fn queue(mut self, p: &mut PaneState) {
        p.history_back = std::mem::take(&mut self.back);
        p.history_forward = std::mem::take(&mut self.forward);
        p.search_query = self.query.clone();
        p.content_pending = self.query.is_empty() && !self.draft.is_empty();
        if p.content_pending {
            p.search_query = std::mem::take(&mut self.draft);
            p.search_status = CONTENT_PROMPT.into();
        }
        p.handoff = Some((p.active_request_id, self));
    }
    pub fn restore(p: &mut PaneState) {
        let Some((request, s)) = p.handoff.take() else {
            return;
        };
        if request != p.active_request_id || p.error_message.is_some() {
            return;
        }
        let found: HashSet<_> = p
            .entries
            .iter()
            .map(|r| r.full_path.to_string_lossy())
            .collect();
        p.selected_paths = s
            .selected
            .into_iter()
            .filter(|t| found.contains(t.as_str()))
            .collect();
        p.primary_selected = s
            .primary
            .filter(|t| found.contains(t.as_str()))
            .or_else(|| p.selected_paths.iter().min().cloned());
        p.selection_anchor = s
            .anchor
            .or_else(|| p.primary_selected.clone())
            .and_then(|path| {
                p.entries
                    .iter()
                    .position(|r| r.full_path.to_string_lossy() == path)
            });
        p.details_scroll_x = s.x.max(0.);
        p.scroll_y = s.y.max(0.);
        p.scroll_target_y = p.scroll_y;
        tracing::debug!(target:"luma_files::handoff",count=p.selected_paths.len(),scroll_y=p.scroll_y,back=p.history_back.len(),forward=p.history_forward.len(),"restored");
    }
}
pub const CONTENT_PROMPT: &str = "按 Enter 搜索正文";
pub const LIMIT: usize = 8 * 1024 * 1024;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn repeated_swap_preserves_waiting_page_until_request_changes() {
        let mut p = PaneState::new("scope");
        p.search_active = true;
        p.structured_search = true;
        p.search_query = "ext:txt".into();
        p.history_back.push("prev".into());
        let mut original = Snapshot::capture(&p);
        original.loaded = 500;
        original.selected.insert("target".into());
        original.primary = Some("target".into());
        original.anchor = Some("target".into());
        original.y = 850.;
        original.clone().queue(&mut p);
        assert_eq!(Snapshot::for_swap(&p), original);
        p.primary_selected = Some("changed".into());
        assert_eq!(Snapshot::for_swap(&p).primary.as_deref(), Some("changed"));
        p.active_request_id += 1;
        assert_eq!(Snapshot::for_swap(&p).loaded, 0);
    }

    #[test]
    fn content_draft_is_never_executed_by_receiver() {
        let mut a = PaneState::new(r"D:\scope");
        a.search_query = "content:report".into();
        a.content_pending = true;
        for was_active in [false, true] {
            a.search_active = was_active;
            let snapshot = Snapshot::capture(&a);
            assert!(snapshot.query.is_empty());
            let mut b = PaneState::new(&a.current_path);
            snapshot.queue(&mut b);
            Snapshot::restore(&mut b);
            assert_eq!(b.search_query, a.search_query);
            assert!(b.content_pending && !b.search_active);
        }
        a.content_pending = false;
        let submitted = Snapshot::capture(&a);
        assert_eq!(submitted.query, a.search_query);
        assert!(submitted.local && submitted.draft.is_empty());
    }

    #[test]
    fn transfer_restores_both_stacks_but_not_deleted_files() {
        let mut a = PaneState::new(r"D:\a");
        a.history_back.push("C:\\".into());
        a.history_forward.push("E:\\".into());
        a.scroll_y = 184.;
        a.details_scroll_x = 61.;
        a.selected_paths.insert("missing".into());
        let mut b = PaneState::new(r"D:\a");
        Snapshot::capture(&a).queue(&mut b);
        Snapshot::restore(&mut b);
        assert_eq!(b.history_forward, a.history_forward);
        assert_eq!(b.history_back, a.history_back);
        assert_eq!((b.scroll_y, b.details_scroll_x), (184., 61.));
        assert!(b.selected_paths.is_empty());
        Snapshot::capture(&a).queue(&mut b);
        b.active_request_id += 1;
        b.scroll_y = 0.;
        Snapshot::restore(&mut b);
        assert_eq!(b.scroll_y, 0.);
    }
}

// 每次移交独占一个会话内事件。旧窗口不回执时源标签仍保留。
#[cfg(windows)]
pub mod receipt {
    use windows::{
        Win32::{
            Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0},
            System::{
                Com::CoCreateGuid,
                Threading::{
                    CreateEventW, EVENT_MODIFY_STATE, OpenEventW, SetEvent, WaitForSingleObject,
                },
            },
        },
        core::HSTRING,
    };
    fn name(id: u128) -> HSTRING {
        format!(r"Local\LumaFiles.Tab.{id:032x}").into()
    }
    pub struct Receipt(HANDLE);
    impl Drop for Receipt {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
    impl Receipt {
        pub fn new() -> windows::core::Result<(Self, u128)> {
            unsafe {
                let id = CoCreateGuid()?.to_u128();
                Ok((Self(CreateEventW(None, true, false, &name(id))?), id))
            }
        }
        pub fn wait(&self) -> bool {
            unsafe { WaitForSingleObject(self.0, 14000) == WAIT_OBJECT_0 }
        }
    }
    pub fn confirm(id: u128) {
        unsafe {
            if let Ok(handle) = OpenEventW(EVENT_MODIFY_STATE, false, &name(id)) {
                let event = Receipt(handle);
                let _ = SetEvent(event.0);
            }
        }
    }
    #[test]
    fn only_matching_transfer_is_confirmed() {
        let (first, id) = Receipt::new().unwrap();
        let (other, _) = Receipt::new().unwrap();
        confirm(id);
        assert!(first.wait());
        assert_ne!(unsafe { WaitForSingleObject(other.0, 0) }, WAIT_OBJECT_0);
    }
}

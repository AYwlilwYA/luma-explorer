//! 文件窗口快捷键。弹层、编辑框和输入法的处理优先。
use crate::state::{InputFocus, normalize_path_key};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Window,
    Folder,
    Tab(usize),
    Cycle(bool),
    FitColumns,
    Reveal,
    Focus(bool),
    Maximize,
}

pub fn shortcut(
    vk: u16,
    ctrl: bool,
    shift: bool,
    alt: bool,
    focus: InputFocus,
    blocked: bool,
) -> Option<Action> {
    if blocked
        || alt
        || matches!(
            focus,
            InputFocus::InlineRename | InputFocus::ColumnChooserSearch
        )
    {
        return None;
    }
    match (ctrl, shift, vk) {
        (false, _, 0x75) => Some(Action::Focus(shift)),
        (false, false, 0x7a) => Some(Action::Maximize),
        (true, _, 0x09) => Some(Action::Cycle(shift)),
        (true, false, 0x31..=0x39) => Some(Action::Tab((vk - 0x31) as usize)),
        _ if focus != InputFocus::None => None,
        (true, false, 0x4e) => Some(Action::Window),
        (true, true, 0x4e) => Some(Action::Folder),
        (true, true, 0x45) => Some(Action::Reveal),
        (true, false, 0x6b) => Some(Action::FitColumns),
        _ => None,
    }
}

pub fn target(action: Action, current: usize, count: usize) -> Option<usize> {
    if count == 0 || current >= count {
        return None;
    }
    match action {
        Action::Tab(i) => (i < count).then_some(i),
        Action::Cycle(true) => Some(if current == 0 { count - 1 } else { current - 1 }),
        Action::Cycle(false) => Some((current + 1) % count),
        _ => None,
    }
}

pub const MAX_DEPTH: usize = 128;
pub type Tree = Vec<(String, Vec<(String, String)>)>;

/// 只读取从卷根到当前位置的祖先层级，不递归遍历卷。当前路径超过首批时仍保留。
pub fn branch(path: &Path, hidden: bool) -> Tree {
    let mut ancestors: Vec<_> = path.ancestors().collect();
    ancestors.reverse();
    ancestors
        .windows(2)
        .map(|pair| {
            let parent = pair[0];
            let child = pair[1];
            let child_key = normalize_path_key(&child.to_string_lossy());
            let mut children = Vec::new();
            if let Ok(read) = std::fs::read_dir(parent) {
                for item in read.flatten().take(4096) {
                    if !item.file_type().is_ok_and(|ft| ft.is_dir()) {
                        continue;
                    }
                    let name = item.file_name().to_string_lossy().into_owned();
                    if !hidden
                        && (name.starts_with(['.', '$'])
                            || name.eq_ignore_ascii_case("System Volume Information"))
                    {
                        continue;
                    }
                    let full = item.path().to_string_lossy().into_owned();
                    if normalize_path_key(&full) != child_key {
                        children.push((name, full));
                        if children.len() == 47 {
                            break;
                        }
                    }
                }
            }
            if let Some(name) = child.file_name() {
                children.push((
                    name.to_string_lossy().into_owned(),
                    child.to_string_lossy().into_owned(),
                ));
            }
            children.sort_by_cached_key(|(name, _)| name.to_ascii_lowercase());
            (normalize_path_key(&parent.to_string_lossy()), children)
        })
        .collect()
}

#[derive(Default)]
pub struct AddressCycle {
    session: u64,
    paths: Vec<String>,
    index: usize,
    history: bool,
}

impl AddressCycle {
    pub fn replace(
        &mut self,
        session: u64,
        paths: Vec<String>,
        backwards: bool,
        history: bool,
    ) -> Option<String> {
        self.paths = paths;
        self.session = session;
        self.history = history;
        self.index = if backwards {
            self.paths.len().saturating_sub(1)
        } else {
            0
        };
        self.paths.get(self.index).cloned()
    }

    pub fn step(
        &mut self,
        session: u64,
        text: &str,
        backwards: bool,
        history: bool,
    ) -> Option<String> {
        if self.session != session
            || self.history != history
            || self.paths.get(self.index)?.as_str() != text
        {
            return None;
        }
        self.index = target(Action::Cycle(backwards), self.index, self.paths.len())?;
        self.paths.get(self.index).cloned()
    }
}

pub fn recent(pane: &crate::state::PaneState, draft: &str) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    seen.insert(normalize_path_key(draft));
    let mut paths: Vec<_> = pane
        .history_back
        .iter()
        .rev()
        .chain(pane.history_forward.iter().rev())
        .filter(|p| seen.insert(normalize_path_key(p)))
        .take(64)
        .cloned()
        .collect();
    if !paths.is_empty() {
        paths.push(draft.to_owned());
    }
    paths
}

#[derive(Debug, Clone)]
pub struct AddressQuery {
    pub tab: u64,
    pub pane: crate::state::PaneId,
    pub session: u64,
    pub text: String,
    pub base: String,
    pub reverse: bool,
    pub suggest: bool,
    pub dirs_only: bool,
    pub hidden: bool,
}

impl AddressQuery {
    pub fn current(&self, state: &crate::state::LumaFilesState) -> bool {
        let tab = state.current_tab();
        state.editing_address()
            && state.address_submit_seq == self.session
            && tab.id == self.tab
            && tab.active_pane == self.pane
            && tab.active().current_path == self.base
            && state.address_input.text == self.text
    }

    fn candidates(&self) -> Vec<String> {
        let raw = self.text.trim().trim_matches('"');
        let (parent, prefix) = match raw.rfind(['/', '\\']) {
            Some(i) => (&raw[..=i], &raw[i + 1..]),
            None => ("", raw),
        };
        let root = if parent.is_empty() { "." } else { parent };
        let crate::state::AddressTarget::Probe(dir) =
            crate::state::resolve_address_input(root, &self.base)
        else {
            return vec![];
        };
        if !dir.is_absolute() {
            return vec![];
        }
        let prefix = prefix.to_lowercase();
        let Ok(entries) = std::fs::read_dir(dir) else {
            return vec![];
        };
        let mut matches = Vec::new();
        for item in entries.flatten() {
            let Some(name) = item.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if !name.to_lowercase().starts_with(&prefix) {
                continue;
            }
            if !self.hidden
                && !prefix.starts_with(['.', '$'])
                && (name.starts_with(['.', '$'])
                    || name.eq_ignore_ascii_case("System Volume Information"))
            {
                continue;
            }
            let folder = item.file_type().is_ok_and(|ft| ft.is_dir());
            if self.dirs_only && !folder { continue; }
            let separator = if folder { "\\" } else { "" };
            matches.push((!folder, format!("{parent}{name}{separator}")));
            if matches.len() == 256 {
                break;
            }
        }
        matches.sort_by_cached_key(|(file, name)| (*file, name.to_lowercase()));
        matches.into_iter().map(|(_, v)| v).collect()
    }
}

#[derive(Default)]
pub struct AddressJobs {
    tx: Option<std::sync::mpsc::Sender<AddressQuery>>,
}

impl AddressJobs {
    pub fn submit(
        &mut self,
        query: AddressQuery,
        sink: crate::engine_worker::win::EventHandle,
    ) -> bool {
        if self.tx.is_none() {
            let (tx, rx) = std::sync::mpsc::channel::<AddressQuery>();
            if std::thread::Builder::new()
                .name("files-completion".into())
                .spawn(move || {
                    while let Ok(mut query) = rx.recv() {
                        while let Ok(newer) = rx.try_recv() { query = newer; }
                        let paths = query.candidates();
                        sink.send(crate::engine_worker::win::WorkerEvent::AddressChoices {
                            query,
                            paths,
                        });
                    }
                })
                .is_err()
            {
                return false;
            }
            self.tx = Some(tx);
        }
        self.tx
            .as_ref()
            .is_some_and(|tx| tx.send(query).is_ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn completion_rejects_edits_and_new_sessions() {
        let mut cycle = AddressCycle::default();
        assert_eq!(
            cycle
                .replace(4, vec!["甲".into(), "乙".into()], false, false)
                .as_deref(),
            Some("甲")
        );
        assert_eq!(cycle.step(4, "甲", true, false).as_deref(), Some("乙"));
        assert!(cycle.step(4, "丙", false, false).is_none());
        assert!(cycle.step(4, "乙", false, true).is_none());
        assert!(cycle.step(5, "乙", false, false).is_none());
        assert!(cycle.replace(7, vec![], true, false).is_none());
    }

    #[test]
    fn history_is_per_pane_and_draft_is_recoverable() {
        let mut pane = crate::state::PaneState::new("C:\\");
        pane.history_back = vec!["D:\\".into(), "c:\\tmp".into(), "C:\\TMP".into()];
        pane.history_forward = vec!["E:\\".into()];
        assert_eq!(
            recent(&pane, "输入中"),
            ["C:\\TMP", "D:\\", "E:\\", "输入中"]
        );
    }

    #[test]
    fn address_completion_is_bound_to_the_active_editor() {
        let mut state = crate::state::LumaFilesState::new("C:\\".into());
        state.input_focus = InputFocus::AddressBar;
        state.address_input.set_all("工具", false);
        let query = AddressQuery {
            tab: state.current_tab().id,
            pane: state.current_tab().active_pane,
            session: state.address_submit_seq,
            base: "C:\\".into(),
            text: "工具".into(),
            hidden: false,
            reverse: false, suggest:false,dirs_only:false,
        };
        assert!(query.current(&state));
        state.clear_input_focus();
        assert!(!query.current(&state));
        state.input_focus = InputFocus::AddressBar;
        state.invalidate_address_submit();
        assert!(!query.current(&state));
    }

    #[test]
    fn bounded_tab_cycle_and_numbers() {
        assert_eq!(target(Action::Cycle(true), 0, 4), Some(3));
        assert_eq!(target(Action::Cycle(false), 3, 4), Some(0));
        assert_eq!(target(Action::Cycle(true), 0, 1), Some(0));
        assert_eq!(target(Action::Tab(8), 2, 8), None);
        assert_eq!(target(Action::Tab(8), 2, 9), Some(8));
        assert_eq!(target(Action::Cycle(false), 0, 0), None);
    }

    #[test]
    fn respects_ime_modals_and_layout_shortcuts() {
        for (vk, ctrl, shift, action) in [
            (0x4e, true, false, Action::Window),
            (0x4e, true, true, Action::Folder),
            (0x45, true, true, Action::Reveal),
            (0x6b, true, false, Action::FitColumns),
            (0x09, true, true, Action::Cycle(true)),
            (0x09, true, false, Action::Cycle(false)),
            (0x75, false, false, Action::Focus(false)),
            (0x75, false, true, Action::Focus(true)),
            (0x7a, false, false, Action::Maximize),
            (0x39, true, false, Action::Tab(8)),
        ] {
            assert_eq!(
                shortcut(vk, ctrl, shift, false, InputFocus::None, false),
                Some(action)
            );
            assert_eq!(
                shortcut(vk, ctrl, shift, true, InputFocus::None, false),
                None
            );
            assert_eq!(
                shortcut(vk, ctrl, shift, false, InputFocus::InlineRename, false),
                None
            );
            assert_eq!(
                shortcut(vk, ctrl, shift, false, InputFocus::None, true),
                None
            );
        }
        assert_eq!(
            shortcut(0x31, true, true, false, InputFocus::None, false),
            None
        );
        assert_eq!(
            shortcut(0x4e, true, true, false, InputFocus::SearchBox, false),
            None
        );
        assert_eq!(
            shortcut(0x75, false, true, false, InputFocus::AddressBar, false),
            Some(Action::Focus(true))
        );
    }

    #[test]
    fn reveal_keeps_selected_hidden_child() {
        let target = std::env::temp_dir()
            .join(".luma-nav-nonexistent")
            .join(".navigation-test");
        let tree = branch(&target, false);
        assert!(
            tree.last()
                .unwrap()
                .1
                .iter()
                .any(|(n, _)| n == ".navigation-test")
        );
    }
}

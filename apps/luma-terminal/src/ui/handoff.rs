use super::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const MAX_BYTES: usize = 128 * 1024;
const MAX_PANES: usize = 128;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Snapshot {
    version: u8,
    normal: [i32; 4],
    maximized: bool,
    minimized: bool,
    foreground: bool,
    font: u16,
    active: usize,
    tabs: Vec<(u64, Option<Split>)>,
    grids: BTreeMap<u64, Point>,
}

fn invalid() -> windows::core::Error {
    windows::core::Error::new(E_INVALIDARG, "终端界面状态与运行中的会话不匹配")
}

impl Snapshot {
    // 布局中每个窗格必须恰好对应宿主清单中的一个会话。
    fn valid(&self, ids: &[u64]) -> bool {
        let [x, y, right, bottom] = self.normal;
        if self.version != 1
            || self.active >= self.tabs.len()
            || !(10..=34).contains(&self.font)
            || !right
                .checked_sub(x)
                .is_some_and(|v| (1..=65535).contains(&v))
            || !bottom
                .checked_sub(y)
                .is_some_and(|v| (1..=65535).contains(&v))
            || x == CW_USEDEFAULT
            || y == CW_USEDEFAULT
            || ids.len() > MAX_PANES
            || self.grids.len() != ids.len()
            || !self.grids.keys().copied().eq(ids.iter().copied())
            || self.grids.iter().any(|(&id, &(rows, cols))| {
                id == 0
                    || id >= u64::MAX - MAX_PANES as u64
                    || !(2..=512).contains(&rows)
                    || !(10..=1024).contains(&cols)
            })
        {
            return false;
        }
        let mut seen = BTreeSet::new();
        for &(primary, split) in &self.tabs {
            if !seen.insert(primary) {
                return false;
            }
            if let Some(split) = split
                && !(split.ratio > 0. && split.ratio < 1. && seen.insert(split.other))
            {
                return false;
            }
        }
        seen.into_iter().eq(ids.iter().copied())
    }

    fn decode(bytes: &[u8], ids: &[u64]) -> Result<Self> {
        if bytes.len() > MAX_BYTES {
            return Err(invalid());
        }
        let state: Self = serde_json::from_slice(bytes).map_err(|_| invalid())?;
        if !state.valid(ids) {
            return Err(invalid());
        }
        Ok(state)
    }

    pub(super) fn receive() -> Result<Option<Self>> {
        crate::bridge::handoff_state()
            .map(|bytes| Self::decode(&bytes, &crate::bridge::restore_ids()))
            .transpose()
    }

    // 使用与取值相同的工作区坐标，先布置隐藏窗口，确认接管后再显示。
    pub(super) fn position(&self, hwnd: HWND) -> Result<()> {
        let [left, top, right, bottom] = self.normal;
        let placement = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            flags: if self.maximized && self.minimized {
                WPF_RESTORETOMAXIMIZED
            } else {
                WINDOWPLACEMENT_FLAGS(0)
            },
            showCmd: SW_HIDE.0 as u32,
            ptMinPosition: POINT { x: -1, y: -1 },
            ptMaxPosition: POINT { x: -1, y: -1 },
            rcNormalPosition: RECT {
                left,
                top,
                right,
                bottom,
            },
        };
        unsafe { SetWindowPlacement(hwnd, &placement) }
    }

    pub(super) fn show_mode(&self) -> SHOW_WINDOW_CMD {
        if self.minimized {
            SW_SHOWMINNOACTIVE
        } else if self.maximized {
            SW_SHOWMAXIMIZED
        } else if self.foreground {
            SW_SHOWNORMAL
        } else {
            SW_SHOWNOACTIVATE
        }
    }

    pub(super) fn font(&self) -> f32 {
        self.font as f32
    }
}

impl App {
    pub(super) fn handoff(&self) -> Option<Vec<u8>> {
        if self.overlay()
            || self.gesturing()
            || self.pending.is_some()
            || self.surrogate.is_some()
            || crate::bridge::switching()
        {
            return None;
        }
        let mut placement = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        unsafe { GetWindowPlacement(self.hwnd, &mut placement) }.ok()?;
        let r = placement.rcNormalPosition;
        let mut grids = BTreeMap::new();
        let mut ids = HashMap::new();
        for (&local, term) in &self.terms {
            let id = term.session.as_ref()?.bridge_id()?;
            if grids.insert(id, term.parser.screen().size()).is_some() {
                return None;
            }
            ids.insert(local, id);
        }
        let mut tabs = Vec::with_capacity(self.tabs.tabs.len());
        for tab in &self.tabs.tabs {
            let mut split = self.splits.get(&tab.id).copied();
            if let Some(s) = &mut split {
                s.other = *ids.get(&s.other)?;
            }
            tabs.push((*ids.get(&tab.id)?, split));
        }
        let state = Snapshot {
            version: 1,
            normal: [r.left, r.top, r.right, r.bottom],
            maximized: unsafe { IsZoomed(self.hwnd).as_bool() }
                || placement.flags.contains(WPF_RESTORETOMAXIMIZED),
            minimized: unsafe { IsIconic(self.hwnd).as_bool() },
            foreground: unsafe { GetForegroundWindow() == self.hwnd },
            font: self.font as u16,
            active: self.tabs.active_idx,
            tabs,
            grids,
        };
        if !state.valid(&state.grids.keys().copied().collect::<Vec<_>>()) {
            return None;
        }
        let bytes = serde_json::to_vec(&state).ok()?;
        (bytes.len() <= MAX_BYTES).then_some(bytes)
    }

    pub(super) fn reopen(&mut self) {
        if let Some(state) = self.handoff() {
            crate::bridge::reopen(state);
        } else {
            self.notice("当前无法安全重建界面，请先检查会话和弹窗");
        }
    }

    // 按宿主队列顺序重新连接，再按原界面顺序建立标签和分屏。
    pub(super) fn attach_layout(&mut self, state: &Snapshot) -> Result<()> {
        let ids = crate::bridge::restore_ids();
        let shells = crate::bridge::restore_shells();
        if !crate::bridge::is_view() || ids.len() != shells.len() || !state.valid(&ids) {
            return Err(invalid());
        }
        for (id, (shell, (title, color))) in ids.into_iter().zip(shells) {
            let term = Terminal::open(shell, &self.cwd, state.grids[&id]);
            if term.session.as_ref().and_then(|s| s.bridge_id()) != Some(id) {
                return Err(invalid());
            }
            self.terms.insert(id, term);
            self.tab_menu.set_style(id, title, color);
        }
        if !crate::bridge::restore_ids().is_empty() {
            return Err(invalid());
        }
        for &(id, split) in &state.tabs {
            let i = self
                .tabs
                .add_tab(self.terms[&id].shell.title(), TabIconKind::Code, false);
            self.tabs.tabs[i].id = id;
            if let Some(split) = split {
                self.splits.insert(id, split);
            }
        }
        self.tabs.next_id = self
            .tabs
            .next_id
            .max(state.grids.last_key_value().ok_or_else(invalid)?.0 + 1);
        self.tabs.select(state.active);
        self.show_active();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Snapshot {
        Snapshot {
            version: 1,
            normal: [-1400, 72, -136, 715],
            maximized: true,
            minimized: false,
            foreground: true,
            font: 21,
            active: 0,
            tabs: vec![
                (
                    17,
                    Some(Split {
                        other: 3,
                        axis: Axis::Rows,
                        ratio: 0.375,
                        second: true,
                    }),
                ),
                (12, None),
            ],
            grids: BTreeMap::from([(3, (20, 100)), (12, (43, 114)), (17, (11, 100))]),
        }
    }

    #[test]
    fn handoff_preserves_reordered_tabs_and_active_pane() {
        let data = serde_json::to_vec(&sample()).unwrap();
        let state = Snapshot::decode(&data, &[3, 12, 17]).unwrap();
        let (primary, split) = state.tabs[state.active];
        let split = split.unwrap();
        assert_eq!(
            (primary, split.focused(primary), state.tabs[1].0),
            (17, 3, 12)
        );
        assert_eq!((split.axis, split.ratio), (Axis::Rows, 0.375));
        assert_eq!(state.font(), 21.);
        assert_eq!(state.normal, [-1400, 72, -136, 715]);
        assert_eq!(state.show_mode(), SW_SHOWMAXIMIZED);
        assert_eq!(state.grids[&17], (11, 100));
    }

    #[test]
    fn handoff_rejects_missing_extra_or_duplicate_sessions_before_attach() {
        let mut state = sample();
        for ids in [&[3, 17][..], &[3, 12, 18], &[3, 12, 17, 40], &[3, 3, 17]] {
            assert!(!state.valid(ids));
        }
        state.tabs[1].0 = 3;
        assert!(!state.valid(&[3, 12, 17]));
        state.tabs.clear();
        state.grids.clear();
        assert!(!state.valid(&[]));
    }

    #[test]
    fn handoff_rejects_malformed_window_grid_and_split() {
        let ids = [3, 12, 17];
        assert!(Snapshot::decode(&vec![0; MAX_BYTES + 1], &ids).is_err());
        assert!(Snapshot::decode(b"{}", &ids).is_err());
        let mut state = sample();
        state.active = 2;
        assert!(!state.valid(&ids));
        state = sample();
        state.normal = [i32::MIN, 0, i32::MAX, 640];
        assert!(!state.valid(&ids));
        state = sample();
        state.font = 0;
        assert!(!state.valid(&ids));
        state = sample();
        state.grids.insert(12, (65535, 0));
        assert!(!state.valid(&ids));
        state = sample();
        state.tabs[0].1.as_mut().unwrap().ratio = f32::NAN;
        assert!(!state.valid(&ids));
    }
}

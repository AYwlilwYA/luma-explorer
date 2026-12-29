//! 桌面文件夹内的按下目标和双击归并。
use shell_core::desktop_grid::DesktopGridState;

pub struct Press {
    pub folder: usize,
    pub slot: usize,
    pub overlay: bool,
    pub dragging: bool,
    pub origin: (f32, f32),
    folder_id: String,
    child_id: String,
    path: String,
}

impl Press {
    pub fn child(
        grid: &DesktopGridState,
        folder: usize,
        slot: usize,
        overlay: bool,
    ) -> Option<&String> {
        let ids = &grid.nodes.get(folder)?.folder_item_ids;
        if overlay {
            // 展开层绘制时跳过了已失效的成员。
            ids.iter()
                .filter(|id| grid.all_items.contains_key(*id))
                .nth(slot)
        } else {
            ids.get(slot)
        }
    }
    pub fn begin(
        grid: &DesktopGridState,
        folder: usize,
        slot: usize,
        overlay: bool,
        origin: (f32, f32),
    ) -> Option<Self> {
        let child_id = Self::child(grid, folder, slot, overlay)?.clone();
        let path = grid.all_items.get(&child_id)?.path.clone();
        Some(Self {
            folder,
            slot,
            overlay,
            origin,
            dragging: false,
            folder_id: grid.nodes.get(folder)?.id.clone(),
            child_id,
            path,
        })
    }
    pub fn moved(&self, x: f32, y: f32) -> bool {
        (x - self.origin.0).abs() > 6. || (y - self.origin.1).abs() > 6.
    }
    pub fn valid(&self, grid: &DesktopGridState) -> bool {
        grid.nodes
            .get(self.folder)
            .is_some_and(|f| f.id == self.folder_id)
            && Self::child(grid, self.folder, self.slot, self.overlay) == Some(&self.child_id)
            && grid
                .all_items
                .get(&self.child_id)
                .is_some_and(|item| item.path == self.path)
    }
    pub fn outside(&self, grid: &DesktopGridState, x: f32, y: f32) -> bool {
        if self.overlay { return false; }
        let Some(n) = grid.nodes.get(self.folder) else { return false };
        let dx = x - n.pos_x.value - n.wave_x.value;
        let dy = y - n.pos_y.value - n.wave_y.value;
        dx < -8. || dy < -8. || dx > n.width_spring.value + 8. || dy > n.height_spring.value + 8.
    }

    pub fn preview<T>(&self, items: &mut Vec<T>, hit: Option<(usize, usize)>, overlay: bool) {
        if self.dragging && self.overlay == overlay
            && let Some((folder, to)) = hit
            && folder == self.folder && to != self.slot && self.slot.max(to) < items.len()
        {
            let item = items.remove(self.slot);
            items.insert(to, item);
        }
    }

    pub fn reorder(&self, grid: &mut DesktopGridState, hit: Option<(usize, usize)>) -> bool {
        let Some((folder, slot)) = hit else { return false };
        if !self.dragging || folder != self.folder || slot == self.slot || !self.valid(grid) {
            return false;
        }
        let Some(id) = Self::child(grid, folder, slot, self.overlay) else { return false };
        let ids = &grid.nodes[folder].folder_item_ids;
        let Some(from) = ids.iter().position(|s| *s == self.child_id) else { return false };
        let Some(to) = ids.iter().position(|s| s == id) else { return false };
        let f = &mut grid.nodes[folder];
        let item = f.folder_item_ids.remove(from);
        f.folder_item_ids.insert(to, item);
        f.scale.snap(1.035);
        f.scale.set_target(1.);
        true
    }

    pub fn finish(
        self,
        grid: &DesktopGridState,
        hit: Option<(usize, usize)>,
        x: f32,
        y: f32,
    ) -> Option<String> {
        (!self.dragging && hit == Some((self.folder, self.slot)) && !self.moved(x, y) && self.valid(grid))
            .then_some(self.path)
    }
}

#[derive(Default)]
enum FollowUp {
    #[default]
    Idle,
    Waiting {
        at: u32,
        pt: (i32, i32),
        radius: (u32, u32),
        window: u32,
    },
    Paired,
}
impl FollowUp {
    fn handle(&mut self, msg: u32, at: u32, pt: (i32, i32)) -> bool {
        use windows::Win32::UI::WindowsAndMessaging::*;
        match *self {
            Self::Idle => false,
            Self::Paired if msg == WM_LBUTTONUP => {
                *self = Self::Idle;
                true
            }
            Self::Paired => {
                if msg == WM_LBUTTONDOWN {
                    *self = Self::Idle;
                }
                false
            }
            Self::Waiting {
                at: start,
                pt: origin,
                radius,
                window,
            } => {
                if at.wrapping_sub(start) > window
                    || pt.0.abs_diff(origin.0) > radius.0
                    || pt.1.abs_diff(origin.1) > radius.1
                {
                    *self = Self::Idle;
                } else if msg == WM_LBUTTONDOWN {
                    *self = Self::Paired;
                    return true;
                } else if msg != WM_MOUSEMOVE {
                    *self = Self::Idle;
                }
                false
            }
        }
    }
}
thread_local! { static NEXT:std::cell::Cell<FollowUp>=const {std::cell::Cell::new(FollowUp::Idle)}; }

// 应用可能在两击之间被激活。用现有指针回调归并同一位置的一对按下和抬起。
pub fn arm(at: u32, pt: (i32, i32)) {
    use windows::Win32::UI::{Input::KeyboardAndMouse::GetDoubleClickTime, WindowsAndMessaging::*};
    unsafe {
        NEXT.set(FollowUp::Waiting {
            at,
            pt,
            window: GetDoubleClickTime(),
            radius: (
                GetSystemMetrics(SM_CXDOUBLECLK).max(2) as u32 / 2,
                GetSystemMetrics(SM_CYDOUBLECLK).max(2) as u32 / 2,
            ),
        });
    }
}
pub fn paired(msg: u32, at: u32, pt: (i32, i32)) -> bool {
    let mut state = NEXT.take();
    let consumed = state.handle(msg, at, pt);
    NEXT.set(state);
    consumed
}
#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::*;
    #[test]
    fn click_requires_the_original_child_and_no_drag() {
        let mut g = DesktopGridState::new(900., 700.);
        let items = ["a", "b"].map(|s| shell_core::DesktopItemInput {
            id: s.into(),
            path: s.into(),
            label: s.into(),
            is_dir: false,
            is_special: false,
        });
        g.sync_items(
            items.to_vec(),
            &Default::default(),
            &[shell_core::DesktopFolderInput {
                id: "folder:1".into(),
                title: "Apps".into(),
                col: 0,
                row: 0,
                span_cols: 2,
                span_rows: 2,
                item_ids: vec!["a".into(), "b".into()],
            }],
            false,
        );
        for expanded in [false, true] {
            let press = || Press::begin(&g, 0, 0, expanded, (10., 10.)).unwrap();
            assert_eq!(
                press().finish(&g, Some((0, 0)), 12., 11.).as_deref(),
                Some("a")
            );
            assert!(press().finish(&g, Some((0, 1)), 10., 10.).is_none());
            assert!(press().finish(&g, Some((0, 0)), 20., 10.).is_none());
        }
        for expanded in [false, true] {
            let mut drag = Press::begin(&g, 0, 0, expanded, (10., 10.)).unwrap();
            drag.dragging = true;
            let mut view = vec!["a", "b"];
            drag.preview(&mut view, Some((0, 1)), expanded);
            assert_eq!(view, ["b", "a"]);
            assert_eq!(g.export_folders()[0].item_ids, ["a", "b"]);
            assert!(!drag.reorder(&mut g, None));
            assert!(drag.reorder(&mut g, Some((0, 1))));
            assert_eq!(g.export_folders()[0].item_ids, view);
            assert!(!drag.reorder(&mut g, Some((0, 1))));
            let mut back = Press::begin(&g, 0, 1, expanded, (10., 10.)).unwrap();
            back.dragging = true;
            assert!(back.reorder(&mut g, Some((0, 0))));
            assert!(back.finish(&g, Some((0, 1)), 10., 10.).is_none());
        }
        let press = Press::begin(&g, 0, 0, true, (10., 10.)).unwrap();
        g.nodes[0].folder_item_ids.swap(0, 1);
        assert!(!press.valid(&g));
        g.all_items.remove("b");
        assert_eq!(Press::child(&g, 0, 0, true).map(String::as_str), Some("a"));
    }
    fn waiting() -> FollowUp {
        FollowUp::Waiting {
            at: u32::MAX - 50,
            pt: (-100, 20),
            window: 400,
            radius: (2, 2),
        }
    }
    #[test]
    fn double_click_pairs_only_once() {
        let mut s = waiting();
        assert!(!s.handle(WM_MOUSEMOVE, 0, (-101, 21)));
        assert!(s.handle(WM_LBUTTONDOWN, 50, (-100, 20)));
        assert!(s.handle(WM_LBUTTONUP, 600, (-80, 100)));
        assert!(!s.handle(WM_LBUTTONDOWN, 620, (-100, 20)));
    }
    #[test]
    fn movement_another_button_and_expiration_cancel_pairing() {
        for (msg, time, x) in [
            (WM_MOUSEMOVE, 2, -103),
            (WM_RBUTTONDOWN, 5, -100),
            (WM_LBUTTONDOWN, 351, -100),
        ] {
            let mut s = waiting();
            assert!(!s.handle(msg, time, (x, 20)));
            assert!(!s.handle(WM_LBUTTONDOWN, time + 2, (-100, 20)));
        }
    }
}

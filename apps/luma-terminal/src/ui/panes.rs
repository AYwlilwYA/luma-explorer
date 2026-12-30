use super::*;

const GUTTER: f32 = 10.;
const MIN_WIDTH: f32 = 120.;
const MIN_HEIGHT: f32 = 70.;


#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum Axis {
    Columns,
    Rows,
}

#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Split {
    pub(super) other: u64,
    pub axis: Axis,
    pub(super) ratio: f32,
    pub second: bool,
}

impl Split {
    fn new(other: u64, axis: Axis) -> Self {
        Self {
            other,
            axis,
            ratio: 0.5,
            second: true,
        }
    }

    pub(super) fn owns_activity(self, terms: &HashMap<u64, Terminal>) -> bool {
        terms.get(&self.other).is_some_and(|t| t.activity)
    }

    pub(super) fn focused(self, primary: u64) -> u64 {
        if self.second { self.other } else { primary }
    }

    fn extents(self, body: RectF) -> (f32, f32, f32) {
        let (extent, limit) = match self.axis {
            Axis::Columns => (body.w, MIN_WIDTH),
            Axis::Rows => (body.h, MIN_HEIGHT),
        };
        let span = (extent - GUTTER).max(1.);
        let bound = limit.min(span / 2.);
        (span, bound, span - bound)
    }

    fn adjust(&mut self, body: RectF, x: f32, y: f32) {
        let (span, low, high) = self.extents(body);
        let pos = match self.axis {
            Axis::Columns => x - body.x,
            Axis::Rows => y - body.y,
        };
        self.ratio = (pos - GUTTER / 2.).clamp(low, high) / span;
    }

    fn layout(self, body: RectF) -> (RectF, RectF, RectF) {
        let (span, low, high) = self.extents(body);
        let d = (span * self.ratio).round().clamp(low, high);
        let (x, y) = (body.x, body.y);
        match self.axis {
            Axis::Columns => (
                RectF::new(x, y, d, body.h),
                RectF::new(x + d, y, GUTTER, body.h),
                RectF::new(x + d + GUTTER, y, span - d, body.h),
            ),
            Axis::Rows => (
                RectF::new(x, y, body.w, d),
                RectF::new(x, y + d, body.w, GUTTER),
                RectF::new(x, y + d + GUTTER, body.w, span - d),
            ),
        }
    }

    fn direction(self, vk: u32) -> Option<bool> {
        match (self.axis, vk) {
            (Axis::Columns, 0x25) | (Axis::Rows, 0x26) => Some(false),
            (Axis::Columns, 0x27) | (Axis::Rows, 0x28) => Some(true),
            _ => None,
        }
    }
}

impl App {
    pub(super) fn open_profile_menu(&mut self){
        let split=self.split_info().is_some();
        let items=[
            ("PowerShell","Ctrl + Shift + T"),("命令提示符","Ctrl + Shift + D"),
            (if split{"左右排列"}else{"左右分屏"},"Alt + Shift + +"),
            (if split{"上下排列"}else{"上下分屏"},"Alt + Shift + −"),
            (if split{"关闭当前窗格"}else{"关闭当前标签"},"Ctrl + Shift + W"),
            ("重建界面","Ctrl + Shift + F5"),("设置","Ctrl + ,"),("新建窗口","Ctrl + Shift + N")
        ].into_iter().enumerate().map(|(i,(name,key))|luma_ui::LumaMenuItem::action_owned(i.to_string(),name,key)).collect();
        let b=self.profile();
        self.profile_menu.show_dropdown(1,RectF::new(b.right()-262.,b.y,262.,b.h),RectF::new(0.,0.,self.w,self.h),items);
    }
    pub(super) fn menu_action(&mut self, index:usize) {
        match Some(index) {
            Some(0) => self.add(Shell::PowerShell),
            Some(1) => self.add(Shell::Cmd),
            Some(2) => self.split(Axis::Columns),
            Some(3) => self.split(Axis::Rows),
            Some(4) => self.close_pane(),
            Some(5) => self.reopen(),
            Some(6) => self.open_settings(),
            Some(7) => self.new_window(),
            _ => {}
        }
    }
    pub(super) fn tab_id(&self) -> u64 {
        self.tabs.tabs[self.tabs.active_idx].id
    }
    pub(super) fn split_info(&self) -> Option<Split> {
        self.splits.get(&self.tab_id()).copied()
    }
    pub(super) fn id(&self) -> u64 {
        let id = self.tab_id();
        self.split_info().map_or(id, |s| s.focused(id))
    }
    pub(super) fn focused(&self) -> Option<u64> {
        focused_id(&self.tabs, self.focus)
            .map(|id| self.splits.get(&id).map_or(id, |s| s.focused(id)))
    }
    fn body(&self) -> RectF {
        RectF::new(0., HEAD, self.w.max(1.), (self.h - HEAD - FOOT).max(1.))
    }
    pub(super) fn panes(&self) -> [(u64, RectF); 2] {
        let primary = self.tab_id();
        let body = self.body();
        if let Some(split) = self.split_info() {
            let (first, _, other) = split.layout(body);
            [(primary, first), (split.other, other)]
        } else {
            [(primary, body), (primary, RectF::new(0., 0., 0., 0.))]
        }
    }
    pub(super) fn active_rect(&self) -> RectF {
        self.panes()[usize::from(self.split_info().is_some_and(|s| s.second))].1
    }
    pub(super) fn divider(&self) -> Option<(Axis, RectF)> {
        self.split_info().map(|s| (s.axis, s.layout(self.body()).1))
    }
    pub(super) fn divider_at(&self, x: f32, y: f32) -> Option<Axis> {
        if self.menu || self.pending.is_some() {
            return None;
        }
        self.divider()
            .filter(|(_, r)| r.contains(x, y))
            .map(|(axis, _)| axis)
    }
    pub(super) fn grid_for(&self, pane: RectF) -> Point {
        (
            ((pane.h - (TOP - HEAD) - 5.) / self.dy()).clamp(2., 512.) as u16,
            ((pane.w - LEFT * 2.) / self.dx()).clamp(10., 1024.) as u16,
        )
    }
    pub(super) fn resize_visible(&mut self) {
        if self.tabs.tabs.is_empty() {
            return;
        }
        for (id, rect) in self.panes() {
            if rect.w > 0. {
                let grid = self.grid_for(rect);
                if let Some(term) = self.terms.get_mut(&id) {
                    term.resize(grid);
                }
            }
        }
    }
    pub(super) fn split(&mut self, axis: Axis) {
        self.cancel_gesture();
        let old = self.focused();
        let primary = self.tab_id();
        if let Some(split) = self.splits.get_mut(&primary) {
            if split.axis != axis {
                split.axis = axis;
                split.ratio = 0.5;
                self.resize_visible();
            } else {
                self.notice("已分成两个窗格，可以拖动分隔线调整大小");
            }
            return;
        }
        let shell = self.active().shell;
        let other = self.tabs.next_id;
        self.tabs.next_id += 1;
        let split = Split::new(other, axis);
        let grid = self.grid_for(split.layout(self.body()).2);
        let pane = Terminal::open(shell, &self.cwd, grid);
        if pane.session.is_none() {
            self.notice("新窗格启动失败，请检查会话数量");
            return;
        }
        self.terms.insert(other, pane);
        self.splits.insert(primary, split);
        self.after_activation(old);
    }
    pub(super) fn remove_pane(&mut self) {
        self.cancel_gesture();
        let primary = self.tab_id();
        let old = self.focused();
        let Some(split) = self.splits.remove(&primary) else {
            self.close(self.tabs.active_idx);
            return;
        };
        let keep = if split.second { primary } else { split.other };
        let tab = &mut self.tabs.tabs[self.tabs.active_idx];
        self.tab_menu.transfer(primary, keep);
        tab.id = keep;
        self.after_activation(old);
        self.terms.remove(&split.focused(primary));
    }
    pub(super) fn drop_pair(&mut self, primary: u64) {
        if let Some(split) = self.splits.remove(&primary) {
            self.terms.remove(&split.other);
        }
        self.terms.remove(&primary);
    }
    fn focus_pane(&mut self, second: bool) {
        if self.split_info().is_none_or(|s| s.second == second) {
            return;
        }
        let old = self.focused();
        let id = self.tab_id();
        if let Some(split) = self.splits.get_mut(&id) {
            split.second = second;
        }
        self.after_activation(old);
    }
    pub(super) fn focus_direction(&mut self, vk: u32) -> bool {
        if let Some(which) = self
            .split_info()
            .and_then(|s| s.direction(vk).filter(|&target| s.second != target))
        {
            self.cancel_gesture();
            self.focus_pane(which);
            return true;
        }
        false
    }
    pub(super) fn click_pane(&mut self, x: f32, y: f32) -> bool {
        if self.divider_at(x, y).is_some() {
            self.resizing_pane = true;
            unsafe {
                let _ = SetCapture(self.hwnd);
            }
            return false;
        }
        if self.split_info().is_some() {
            self.focus_pane(self.panes()[1].1.contains(x, y));
        }
        true
    }
    pub(super) fn drag_divider(&mut self, x: f32, y: f32) {
        let primary = self.tab_id();
        let body = self.body();
        if let Some(s) = self.splits.get_mut(&primary) {
            s.adjust(body, x, y);
            self.resize_visible();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn split_boundaries_are_stable_and_do_not_intersect() {
        for axis in [Axis::Columns, Axis::Rows] {
            let mut split = Split::new(19, axis);
            for body in [
                RectF::new(0., HEAD, 630., 242.),
                RectF::new(0., HEAD, 1250.4, 681.6),
            ] {
                for position in [-900., 0., 140., 830., 2000.] {
                    split.adjust(body, position, position);
                    let (a, divider, b) = split.layout(body);
                    assert!(
                        a.w >= MIN_WIDTH
                            && a.h >= MIN_HEIGHT
                            && b.w >= MIN_WIDTH
                            && b.h >= MIN_HEIGHT
                    );
                    match axis {
                        Axis::Rows => {
                            assert_eq!(a.bottom(), divider.y);
                            assert_eq!(divider.bottom(), b.y);
                            assert!((b.bottom() - body.bottom()).abs() < 0.001);
                        }
                        Axis::Columns => {
                            assert_eq!(a.right(), divider.x);
                            assert_eq!(divider.right(), b.x);
                            assert!((b.right() - body.right()).abs() < 0.001);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn directional_focus_matches_layout() {
        for (axis, first, other) in [(Axis::Columns, 0x25, 0x27), (Axis::Rows, 0x26, 0x28)] {
            let mut s = Split::new(11, axis);
            assert_eq!(s.focused(3), 11);
            s.second = s.direction(first).unwrap();
            assert_eq!(s.focused(3), 3);
            s.second = s.direction(other).unwrap();
            assert_eq!(s.focused(3), 11);
            assert!(s.direction(0x41).is_none());
        }
    }
}

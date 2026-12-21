use super::*;
use luma_ui::{DialogHit, LumaDialog};

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Target {
    Window,
    Tab(u64),
    Pane(u64),
    Others(u64),
}
#[derive(Default)]
pub(super) struct Confirm {
    pub target: Option<Target>,
    view: LumaDialog,
    captured: bool,
}
impl Confirm {
    fn begin(&mut self, target: Target, count: usize) {
        if self.target.is_some() {
            return;
        }
        let scope = match target {
            Target::Window => "整个窗口",
            Target::Tab(_) => "这个标签页",
            Target::Others(_) => "其他标签页",
            Target::Pane(_) => "这个窗格",
        };
        self.target = Some(target);
        self.view.open_guarded(
            format!("关闭{scope}？"),
            format!("将结束 {count} 个运行中的会话。\n未保存的工作可能丢失。"),
            "结束并关闭",
        );
    }
    fn choose(&mut self, action: DialogHit) -> Option<Target> {
        let target = self.target.take()?;
        self.view.close();
        (action == DialogHit::Confirm).then_some(target)
    }
}
impl App {
    pub(super) fn request_close_others(&mut self, id: u64) {
        self.ask_close(Target::Others(id));
    }
    pub(super) fn close(&mut self, index: usize) {
        if let Some(t) = self.tabs.tabs.get(index) {
            self.ask_close(Target::Tab(t.id))
        }
    }
    pub(super) fn close_pane(&mut self) {
        if self.split_info().is_some() {
            self.ask_close(Target::Pane(self.id()))
        } else {
            self.close(self.tabs.active_idx)
        }
    }
    fn running_for(&self, target: Target) -> usize {
        self.terms
            .iter()
            .filter(|(id, t)| {
                if t.session.is_none() {
                    return false;
                }
                let owns = |tab: u64| {
                    tab == **id || self.splits.get(&tab).is_some_and(|s| s.other == **id)
                };
                match target {
                    Target::Window => true,
                    Target::Pane(p) => p == **id,
                    Target::Tab(tab) => owns(tab),
                    Target::Others(keep) => !owns(keep),
                }
            })
            .count()
    }
    pub(super) fn ask_close(&mut self, target: Target) {
        if self.confirm.target.is_some() || self.approved {
            return;
        }
        self.cancel_settings_pointer();
        self.cancel_gesture();
        self.menu = false;
        self.dismiss_tabs();
        self.dismiss_paste();
        self.surrogate = None;
        let count = self.running_for(target);
        if count == 0 {
            self.finish_close(target)
        } else {
            tracing::debug!(count, "close_dialog_open");
            self.confirm.begin(target, count)
        }
    }
    fn finish_close(&mut self, target: Target) {
        match target {
            Target::Window => {
                self.approved = true;
                self.command(SC_CLOSE);
            }
            Target::Tab(id) => {
                if let Some(idx) = self.tabs.tabs.iter().position(|t| t.id == id) {
                    if self.tabs.tabs.len() == 1 {
                        self.finish_close(Target::Window)
                    } else {
                        self.remove_tab(idx)
                    }
                }
            }
            Target::Pane(id) => {
                if self.id() == id && self.split_info().is_some() {
                    self.remove_pane()
                }
            }
            Target::Others(keep) => {
                if !self.tabs.tabs.iter().any(|t| t.id == keep) {
                    return;
                }
                for i in (0..self.tabs.tabs.len()).rev() {
                    if self.tabs.tabs[i].id != keep {
                        self.remove_tab(i)
                    }
                }
            }
        }
    }
    fn close_viewport(&self) -> RectF {
        RectF::new(0., 0., self.w, self.h)
    }
    pub(super) fn cancel_close_pointer(&mut self) {
        self.confirm.view.cancel_pointer();
        if std::mem::take(&mut self.confirm.captured) {
            unsafe {
                if GetCapture() == self.hwnd {
                    let _ = ReleaseCapture();
                }
            }
        }
    }
    fn apply_close_action(&mut self, action: DialogHit) {
        self.cancel_close_pointer();
        if let Some(target) = self.confirm.choose(action) {
            self.finish_close(target)
        }
    }
    pub(super) fn confirm_key(&mut self, vk: u32, repeated: bool) {
        if let Some(action) = self.confirm.view.key(vk, repeated) {
            self.apply_close_action(action)
        }
    }
    pub(super) fn confirm_click(&mut self, x: f32, y: f32) {
        let vp = self.close_viewport();
        if self.confirm.view.press(vp, x, y) {
            unsafe {
                let _ = SetCapture(self.hwnd);
                self.confirm.captured = GetCapture() == self.hwnd;
            }
            if !self.confirm.captured {
                self.cancel_close_pointer()
            }
        }
    }
    pub(super) fn confirm_release(&mut self, x: f32, y: f32) {
        let vp = self.close_viewport();
        if !self.confirm.captured || unsafe { GetCapture() != self.hwnd } {
            self.cancel_close_pointer();
            return;
        }
        let action = self.confirm.view.release(vp, x, y);
        self.cancel_close_pointer();
        if let Some(action) = action {
            self.apply_close_action(action)
        }
    }
    pub(super) fn confirm_move(&mut self, x: f32, y: f32) {
        let vp = self.close_viewport();
        self.confirm.view.pointer_move(vp, x, y);
    }
    pub(super) fn confirm_leave(&mut self) {
        self.confirm.view.leave()
    }
    pub(super) fn tick_close(&mut self, dt: f32) -> bool {
        self.confirm.view.step(dt)
    }
    pub(super) fn draw_confirm(&self, c: &LumaCanvas, p: &LumaPalette) {
        c.draw_dialog(self.close_viewport(), &self.confirm.view, None, p);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_confirmation_keeps_original_target() {
        for target in [
            Target::Window,
            Target::Tab(2),
            Target::Pane(3),
            Target::Others(7),
        ] {
            let mut guard = Confirm::default();
            guard.begin(target, 2);
            guard.begin(Target::Window, 3);
            assert_eq!(guard.target, Some(target));
            assert_eq!(guard.choose(DialogHit::Confirm), Some(target));
            assert_eq!(guard.choose(DialogHit::Confirm), None);
            guard.begin(target, 1);
            let cancel = guard.view.key(13, false).unwrap();
            assert_eq!(guard.choose(cancel), None);
            assert_eq!(guard.target, None);
        }
    }
    #[test]
    fn opener_release_and_repeated_close_do_not_approve() {
        let mut guard = Confirm::default();
        guard.begin(Target::Tab(1), 1);
        let vp = RectF::new(0., 0., 630., 320.);
        assert_eq!(guard.view.release(vp, 453., 214.), None);
        guard.begin(Target::Window, 1);
        assert_eq!(guard.target, Some(Target::Tab(1)));
        assert_eq!(guard.view.key(13, true), None);
        assert_eq!(guard.view.key(27, false), Some(DialogHit::Cancel));
    }
}

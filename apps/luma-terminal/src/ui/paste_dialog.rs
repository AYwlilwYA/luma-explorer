use super::*;
use luma_ui::{DialogHit, LumaDialog};

#[derive(Default)]
pub(super) struct PasteDialog {
    view: LumaDialog,
    target: Option<u64>,
    captured: bool,
}

impl PasteDialog {
    // 警告框只保存固定文案和目标窗格编号。
    fn show(&mut self, target: u64) {
        self.target = Some(target);
        self.view.open_warning(
            "粘贴多行文本？",
            "剪贴板中包含换行符。\n粘贴后可能直接执行命令。",
            "粘贴  Enter",
        );
        self.view.cancel_label = "取消  Esc".into();
    }

    fn finish(&mut self, action: DialogHit, target: u64) -> bool {
        let confirmed =
            self.view.open && self.target.take() == Some(target) && action == DialogHit::Confirm;
        self.view.close();
        confirmed
    }
}

impl App {
    fn paste_viewport(&self) -> RectF {
        RectF::new(0., 0., self.w, self.h)
    }

    pub(super) fn open_paste(&mut self, text: String) {
        self.cancel_gesture();
        self.cancel_paste_pointer();
        self.menu = false;
        self.surrogate = None;
        let id = self.id();
        self.paste_dialog.show(id);
        self.pending = Some(text);
        tracing::debug!("paste_dialog_open");
    }

    fn release_paste_capture(&mut self) {
        if std::mem::take(&mut self.paste_dialog.captured) {
            unsafe {
                if GetCapture() == self.hwnd {
                    let _ = ReleaseCapture();
                }
            }
        }
    }

    pub(super) fn cancel_paste_pointer(&mut self) {
        self.paste_dialog.view.cancel_pointer();
        self.release_paste_capture();
    }

    pub(super) fn dismiss_paste(&mut self) {
        self.pending = None;
        self.paste_dialog.target = None;
        self.cancel_paste_pointer();
        if self.paste_dialog.view.open {
            self.paste_dialog.view.close();
            tracing::debug!("paste_dialog_cancel");
        }
    }

    fn paste_action(&mut self, action: DialogHit) {
        let id = self.id();
        let confirmed = self.paste_dialog.finish(action, id);
        let text = self.pending.take();
        self.release_paste_capture();
        if confirmed
            && let Some(text) = text
            && self.active().session.is_some()
        {
            tracing::debug!("paste_dialog_confirm");
            self.paste(&text);
        } else {
            tracing::debug!("paste_dialog_cancel");
        }
    }

    pub(super) fn paste_key(&mut self, vk: u32, repeated: bool) {
        if let Some(event) = self.paste_dialog.view.key(vk, repeated) {
            self.paste_action(event);
        }
    }

    pub(super) fn paste_press(&mut self, x: f32, y: f32) {
        let vp = self.paste_viewport();
        if self.paste_dialog.view.press(vp, x, y) {
            unsafe {
                let _ = SetCapture(self.hwnd);
                self.paste_dialog.captured = GetCapture() == self.hwnd;
            }
            if !self.paste_dialog.captured {
                self.paste_dialog.view.cancel_pointer();
            }
        }
    }

    pub(super) fn paste_move(&mut self, x: f32, y: f32) {
        let vp = self.paste_viewport();
        self.paste_dialog.view.pointer_move(vp, x, y);
    }

    pub(super) fn paste_leave(&mut self) {
        self.paste_dialog.view.leave();
    }

    pub(super) fn paste_release(&mut self, x: f32, y: f32) {
        let vp = self.paste_viewport();
        if !self.paste_dialog.captured || unsafe { GetCapture() != self.hwnd } {
            self.cancel_paste_pointer();
            return;
        }
        let event = self.paste_dialog.view.release(vp, x, y);
        self.release_paste_capture();
        if let Some(action) = event {
            self.paste_action(action);
        }
    }

    pub(super) fn tick_paste(&mut self, dt: f32) -> bool {
        if self.paste_dialog.view.open
            && (self.pending.is_none()
                || self.paste_dialog.target != Some(self.id())
                || self.active().session.is_none())
        {
            self.dismiss_paste();
            return true;
        }
        self.paste_dialog.view.step(dt)
    }

    pub(super) fn draw_paste(&self, c: &LumaCanvas, p: &LumaPalette) {
        c.draw_dialog(self.paste_viewport(), &self.paste_dialog.view, None, p);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paste_can_only_commit_once_in_originating_pane() {
        let mut d = PasteDialog::default();
        d.show(1);
        assert!(d.finish(DialogHit::Confirm, 1));
        assert!(!d.finish(DialogHit::Confirm, 1));
        d.show(2);
        assert!(!d.finish(DialogHit::Confirm, 3));
        d.show(4);
        assert!(!d.finish(DialogHit::Cancel, 4));
        assert!(!d.finish(DialogHit::Confirm, 4));
    }
}

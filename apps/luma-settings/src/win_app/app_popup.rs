use super::*;
use luma_ui::{LumaPopover, PopoverAction, PopoverContent};
use sys_backend::InstalledAppEntry;

#[derive(Default)]
pub(super) struct AppPopup {
    pub(super) panel: LumaPopover,
    pub(super) key: Option<u64>,
    confirm: bool,
    folder: bool,
}

fn content(app: &InstalledAppEntry, folder: bool, confirming: bool) -> PopoverContent {
    if confirming {
        return PopoverContent {
            title: app.name.clone(),
            subtitle: "要启动此应用的卸载程序吗？".into(),
            rows: vec![],
            primary: Some("确认卸载".into()),
            secondary: Some("取消".into()),
            danger: true,
        };
    }
    let mut rows = Vec::new();
    for (label, text) in [("版本", &app.version), ("发布者", &app.publisher)] {
        if !text.trim().is_empty() {
            rows.push((label.to_string(), text.clone()));
        }
    }
    if let Some(date) = app.install_date {
        rows.push(("安装日期".into(), app_sort::date(date)));
    }
    if let Some(size) = app.estimated_kib {
        rows.push(("估算大小".into(), app_sort::size(size)));
    }
    PopoverContent {
        title: app.name.clone(),
        subtitle: if app.system_component {
            "系统组件"
        } else {
            "已安装的桌面应用"
        }
        .into(),
        rows,
        primary: Some(
            if folder {
                "打开位置"
            } else {
                "程序和功能"
            }
            .into(),
        ),
        secondary: (!app.system_component && !app.uninstall_cmd.is_empty()).then(|| "卸载…".into()),
        danger: false,
    }
}

impl AppState {
    pub(super) fn popup_bounds(&self) -> RectF {
        let (side, _, _) = self.panel_layout().content();
        RectF::new(
            side,
            TOP + TITLE_BAR_H,
            self.width_dip - side,
            (self.height_dip - TITLE_BAR_H - TOP - FOOT).max(1.),
        )
    }
    fn installed_app(&self, key: u64) -> Option<&InstalledAppEntry> {
        self.data
            .installed
            .iter()
            .find(|a| matches!(Page::app(a),Page::App(id,_) if id==key))
    }
    pub(super) fn open_app_popup(&mut self, key: u64) {
        let Some(item) = self.installed_app(key) else {
            return;
        };
        let folder = self.app_icons.directory(key).is_some();
        let details = content(item, folder, false);
        let vp = self.popup_bounds();
        let anchor = self
            .hits
            .iter()
            .find_map(|h| match h.action {
                Action::Visit(Page::App(id, _)) if key == id => Some(h.rect.translate(0.0, TITLE_BAR_H)),
                _ => None,
            })
            .unwrap_or_else(|| {
                RectF::new(vp.x + vp.w * 0.5 - 60., vp.y + vp.h * 0.5 - 20., 120., 40.)
            });
        self.focus_search(false);
        self.confirm = None;
        self.hover_deck.set_hovered(None);
        self.scroll.jump_to(self.scroll.offset());
        self.popup.key = Some(key);
        self.popup.confirm = false;
        self.popup.folder = folder;
        self.popup
            .panel
            .set_spring_params(self.ui_tokens.stiffness, self.ui_tokens.damping);
        self.popup
            .panel
            .set_click_feedback(self.ui_tokens.ripple_strength, self.ripples.style());
        self.popup.panel.open(anchor, details);
        self.render();
    }
    fn popup_action(&mut self, action: PopoverAction) {
        let Some(key) = self.popup.key else { return };
        let Some(item) = self.installed_app(key) else {
            self.popup.panel.close();
            return;
        };
        let can_remove = !item.system_component && !item.uninstall_cmd.is_empty();
        match action {
            PopoverAction::Close => self.popup.panel.close(),
            PopoverAction::Secondary if can_remove => {
                let confirm = !self.popup.confirm;
                let details = content(item, self.popup.folder, confirm);
                self.popup.confirm = confirm;
                self.popup.panel.replace(details);
            }
            PopoverAction::Primary if self.popup.confirm && can_remove => {
                let command = Action::Uninstall(item.name.clone(), item.uninstall_cmd.clone());
                self.popup.panel.close();
                self.start_job(2, Some(command));
            }
            PopoverAction::Primary if !self.popup.confirm => {
                self.popup.panel.close();
                if self.popup.folder {
                    if let Err(error) = self.app_icons.open_folder(key) {
                        self.report(Err(error));
                    }
                } else {
                    self.launch_system(system_launch::Request::Page(SystemUi::Native(NativeTarget::Programs)));
                }
            }
            _ => {}
        }
    }
}

pub(super) fn intercept(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{WM_LBUTTONDBLCLK, WM_RBUTTONDOWN, WM_RBUTTONUP};
    if !matches!(
        msg,
        WM_MOUSEMOVE
            | WM_MOUSELEAVE
            | WM_MOUSEWHEEL
            | WM_XBUTTONUP
            | WM_KEYDOWN
            | WM_CHAR
            | WM_SYSKEYDOWN
            | WM_LBUTTONUP
            | WM_LBUTTONDOWN
            | WM_LBUTTONDBLCLK
            | WM_RBUTTONDOWN
            | WM_RBUTTONUP
    ) {
        return false;
    }
    if msg == WM_SYSKEYDOWN && !matches!(w.0, 0x25 | 0x27) {
        return false;
    }
    let mut capture = false;
    let handled = APP.with(|cell| {
        let Ok(mut guard) = cell.try_borrow_mut() else {
            return false;
        };
        let Some(app) = guard.as_mut() else {
            return false;
        };
        if !app.popup.panel.visible() {
            return false;
        }
        let vp = app.popup_bounds();
        let x = px_to_dip(l.0 as i16, app.dpi);
        let y = px_to_dip((l.0 >> 16) as i16, app.dpi);
        if msg == WM_LBUTTONDOWN {
            app.ensure_anim_timer();
        }
        let panel = &mut app.popup.panel;
        let event = match msg {
            WM_KEYDOWN => panel.key(
                w.0 as u16,
                unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0,
                l.0 & (1 << 30) != 0,
            ),
            WM_XBUTTONUP | WM_SYSKEYDOWN => Some(PopoverAction::Close),
            WM_MOUSELEAVE => {
                panel.leave();
                app.cursor_pos = None;
                app.tracking_mouse = false;
                None
            }
            WM_MOUSEMOVE => {
                app.cursor_pos = Some((x, y));
                panel.pointer_move(vp, x, y);
                app.ensure_anim_timer();
                return true;
            }
            WM_LBUTTONDOWN => {
                capture = panel.press(vp, x, y);
                None
            }
            WM_LBUTTONUP => panel.release(vp, x, y),
            _ => return true,
        };
        if let Some(event) = event {
            app.popup_action(event);
        }
        app.render();
        true
    });
    if capture {
        let _ = unsafe { SetCapture(hwnd) };
    }
    if handled && msg == WM_LBUTTONUP {
        let _ = unsafe { ReleaseCapture() };
    }
    handled
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn information_opens_before_any_uninstall() {
        let mut app = InstalledAppEntry {
            name: "样例".into(),
            uninstall_cmd: "mock".into(),
            install_date: Some(20251120),
            estimated_kib: Some(2048),
            ..Default::default()
        };
        let info = content(&app, true, false);
        assert_eq!(info.primary.as_deref(), Some("打开位置"));
        assert!(info.rows.iter().any(|(label, value)| label == "安装日期" && value == "2025-11-20"));
        assert!(info.rows.iter().any(|(label, value)| label == "估算大小" && value == "2.0 MB"));
        assert!(!info.danger);
        assert!(content(&app, false, true).danger);
        app.system_component = true;
        assert!(content(&app, false, false).secondary.is_none());
    }
}

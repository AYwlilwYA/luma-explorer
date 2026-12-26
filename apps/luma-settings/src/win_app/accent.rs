use super::*;
use luma_ui::color_picker::{Event, rgb};

impl AppState {
    pub(super) fn accent_value(&self) -> u32 {
        luma_ui::theme::accent_rgb().unwrap_or_else(|| {
            rgb(luma_ui::theme::accent_index()
                .and_then(|i| luma_ui::theme::ACCENT_PRESETS.get(i))
                .map(|v| v.1)
                .unwrap_or_else(|| self.palette().accent))
        })
    }
}

pub(super) fn intercept(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> bool {
    if !luma_ui::color_picker::handles(msg) {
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
        let Some(p) = app.picker.as_mut() else {
            return false;
        };
        let (consume, result) = p.input(
            app.canvas.as_ref(),
            (app.width_dip, app.height_dip, app.dpi),
            msg,
            w,
            l,
            sys_backend::copy,
            sys_backend::paste,
        );
        if !consume {
            return false;
        }
        capture = matches!(
            msg,
            WM_LBUTTONDOWN | windows::Win32::UI::WindowsAndMessaging::WM_LBUTTONDBLCLK
        );
        if let Some(event) = result {
            p.close();
            if p.done() {
                app.picker = None;
            }
            if let Event::Apply(n) = event {
                let saved = sys_backend::save_rgb(n);
                if std::env::var("LUMA_SETTINGS_TRACE").as_deref() == Ok("1") {
                    eprintln!("settings accent saved={}", saved.is_ok());
                }
                app.report(
                    saved
                        .map(|_| format!("已应用强调色 #{n:06X}"))
                        .map_err(|e| format!("强调色保存失败 · {e}")),
                );
            }
        }
        app.render();
        true
    });
    if capture {
        unsafe {
            let _ = SetCapture(hwnd);
        }
    }
    if handled && msg == WM_LBUTTONUP {
        unsafe {
            let _ = ReleaseCapture();
        }
    }
    handled
}

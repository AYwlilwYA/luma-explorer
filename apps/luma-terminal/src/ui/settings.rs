use super::*;
use crate::palette::SCHEMES;
use luma_ui::{
    scheme_picker::ColorScheme,
    settings::{SettingsEvent, TerminalOptions, TerminalSettings},
};

const SHORTCUTS: &[(&str, &str)] = &[
    ("打开终端设置", "Ctrl + ,"),
    ("新建终端窗口", "Ctrl + Shift + N"),
    ("重命名当前标签", "Ctrl + Shift + R"),
    ("打开标签右键菜单", "Shift + F10"),
    ("新建 PowerShell 标签", "Ctrl + Shift + T"),
    ("新建命令提示符标签", "Ctrl + Shift + D"),
    ("下一个 / 上一个标签", "Ctrl + Tab / Ctrl + Shift + Tab"),
    ("定位到标签", "Ctrl + 1 至 9"),
    ("左右 / 上下分屏", "Alt + Shift + 加号 / 减号"),
    ("切换窗格", "Alt + 方向键"),
    ("关闭当前窗格或标签", "Ctrl + Shift + W"),
    ("插入 / 覆盖", "Insert"),
    ("复制选区 / 无选区粘贴", "鼠标右键"),
    ("复制 / 粘贴", "Ctrl + Shift + C / V"),
    ("滚动历史记录", "Shift + Page Up / Page Down"),
    ("放大 / 缩小 / 重置字号", "Ctrl + 加号 / 减号 / 0"),
    ("重建界面并接回会话", "Ctrl + Shift + F5"),
];

impl From<&Prefs> for TerminalOptions {
    fn from(d: &Prefs) -> Self {
        Self {
            scheme: d.scheme,
            font: d.font,
            font_family: d.font_family.clone(),
            bright_bold: d.bright_bold,
            blink: d.blink,
            default_cmd: d.default_cmd,
            history: d.history,
            confirm_paste: d.confirm_paste,
        }
    }
}
impl From<TerminalOptions> for Prefs {
    fn from(d: TerminalOptions) -> Self {
        Self {
            scheme: d.scheme,
            font: d.font,
            font_family: d.font_family.clone(),
            bright_bold: d.bright_bold,
            blink: d.blink,
            default_cmd: d.default_cmd,
            history: d.history,
            confirm_paste: d.confirm_paste,
        }
    }
}

fn panel(prefs: &Prefs) -> TerminalSettings {
    let schemes = SCHEMES
        .iter()
        .map(|s| ColorScheme {
            name: s.name,
            ansi: s.ansi,
            back: s.back,
            ink: s.ink,
            cursor: s.cursor,
        })
        .collect();
    TerminalSettings::new(
        prefs.into(),
        schemes,
        SHORTCUTS,
        [
            r"PS D:\src> cargo check",
            "Finished  编译通过  +18  -4",
            r"PS D:\src>",
        ],
    )
}
impl App {
    pub(super) fn open_settings(&mut self) {
        if let Some(page) = &mut self.settings {
            if page.reverse_exit((&self.prefs).into()) {
                tracing::debug!("settings_reverse_exit");
            }
            return;
        }
        self.dismiss_tabs();
        self.cancel_gesture();
        self.menu = false;
        self.surrogate = None;
        self.pending = None;
        self.settings = Some(panel(&self.prefs));
        self.resize_settings();
        tracing::debug!("settings_open");
    }
    pub(super) fn resize_settings(&mut self) {
        if let Some(page) = &mut self.settings
            && page.set_bounds(RectF::new(0., HEAD, self.w, (self.h - HEAD).max(0.)))
        {
            self.release_settings_capture();
        }
    }
    fn retire_settings(&mut self) {
        if let Some(page) = &mut self.settings {
            page.begin_exit();
            if page.finished() { self.settings = None; }
        }
    }
    fn settings_event(&mut self, event: Option<SettingsEvent>) {
        match event {
            Some(SettingsEvent::Cancel) => {
                self.retire_settings();
                tracing::debug!("settings_cancel");
            }
            Some(SettingsEvent::Save(draft)) => match self.commit_prefs(draft.into()) {
                Ok(()) => {
                    self.retire_settings();
                    tracing::debug!("settings_saved");
                }
                Err(msg) => {
                    if let Some(page) = &mut self.settings {
                        page.set_error(msg);
                    }
                    tracing::warn!("settings_save_failed");
                }
            },
            None => {}
        }
    }
    pub(super) fn settings_key(&mut self, vk: u32, ctrl: bool, shift: bool) {
        let event = self.settings.as_mut().and_then(|p| p.key(vk, ctrl, shift));
        if vk == 27 {
            self.release_settings_capture();
        }
        self.settings_event(event);
    }
    pub(super) fn settings_press(&mut self, x: f32, y: f32) {
        if self.settings.as_mut().is_some_and(|p| p.press(x, y)) {
            unsafe {
                let _ = SetCapture(self.hwnd);
            }
        }
    }
    pub(super) fn settings_release(&mut self, x: f32, y: f32) {
        let event = self.settings.as_mut().and_then(|p| p.release(x, y));
        self.settings_event(event);
        self.release_settings_capture();
    }
    fn release_settings_capture(&self) {
        unsafe {
            if GetCapture() == self.hwnd {
                let _ = ReleaseCapture();
            }
        }
    }
    pub(super) fn cancel_settings_pointer(&mut self) {
        if let Some(page) = &mut self.settings {
            page.cancel_pointer();
            self.release_settings_capture();
        }
    }
    pub(super) fn draw_settings(&self, c: &LumaCanvas, p: &LumaPalette) {
        if let Some(page) = &self.settings {
            page.draw(c, p);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn settings_roundtrip_and_cancel() {
        let prefs = Prefs {
            scheme: 16,
            font: 19,
            font_family: "Consolas".into(),
            default_cmd: true,
            history: 4000,
            confirm_paste: false,
            bright_bold: false,
            blink: false,
        };
        let mut page = panel(&prefs);
        page.set_bounds(RectF::new(0., 46., 1100., 654.));
        let Some(SettingsEvent::Save(draft)) = page.key(0x53, true, false) else {
            panic!()
        };
        assert_eq!(Prefs::from(draft), prefs);
        page.key(0x25, false, false);
        assert_eq!(page.key(27, false, false), Some(SettingsEvent::Cancel));
        assert_eq!(prefs.scheme, 16);
        assert_eq!(Prefs::from(TerminalOptions::default()), Prefs::default());
    }
}

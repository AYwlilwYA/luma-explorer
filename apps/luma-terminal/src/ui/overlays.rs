use super::*;
impl App {
    pub(super) fn commit_prefs(&mut self, value: Prefs) -> std::result::Result<(), String> {
        value.save()?;
        value.apply();
        self.cursor = true;
        self.blink = Instant::now();
        let font_changed = self.prefs.font != value.font;
        let family_changed = self.prefs.font_family != value.font_family;
        self.prefs = value;
        if font_changed {
            self.zoom(0.);
        } else if family_changed {
            self.surface = None;
            let _ = self.resize();
        }
        self.notice("终端设置已保存");
        Ok(())
    }
    pub(super) fn overlay(&self) -> bool {
        self.settings.is_some()
            || self.confirm.target.is_some()
            || self.tab_overlay()
            || self.approved
    }
    pub(super) fn context_tab(&mut self, index: usize) {
        let x = self
            .hits
            .iter()
            .find_map(|h| matches!(h.kind,TabBarHitKind::Select(i) if i==index).then_some(h.rect.x))
            .unwrap_or(self.strip().x);
        self.open_tab_menu(index, x, HEAD + 4.);
    }
    pub(super) fn new_window(&mut self) {
        if crate::commands::launch_window(None, &self.cwd).is_err() {
            self.notice("启动新窗口失败")
        }
    }
    pub(super) fn paint_overlays(&self, c: &LumaCanvas, p: &LumaPalette) {
        if self.settings.is_some() {
            self.draw_settings(c, p)
        } else {
            self.draw_tab_menu(c, p)
        }
        self.draw_confirm(c, p);
    }
}

impl App {
    pub(super) fn sync_titles(&mut self) -> bool {
        let changed = self.sync_labels();
        self.synced_styles
            .retain(|id, _| self.terms.contains_key(id));
        for tab in &self.tabs.tabs {
            let style = self.tab_menu.style_ref(tab.id);
            if self
                .synced_styles
                .get(&tab.id)
                .map(|s| (s.0.as_deref(), s.1))
                != Some(style)
                && let Some(pty) = self.terms.get(&tab.id).and_then(|t| t.session.as_ref())
            {
                let style = (style.0.map(str::to_owned), style.1);
                pty.style(&style);
                self.synced_styles.insert(tab.id, style);
            }
        }
        changed
    }
    pub(super) fn execute_command(&mut self, action: crate::commands::Action) -> isize {
        use crate::commands::Action;
        if self.overlay() || self.gesturing() || self.pending.is_some() {
            return 0;
        }
        self.menu = false;
        let count = self.tabs.tabs.len();
        let i = self.tabs.active_idx;
        match action {
            Action::Window { cmd, cwd } => {
                if !cwd.is_absolute() || crate::commands::launch_window(cmd, &cwd).is_err() {
                    self.notice("启动新窗口失败");
                    return 0;
                }
            }
            Action::Close => self.close(i),
            Action::ClosePane => self.close_pane(),
            Action::Focus(j) if j < count => self.activate(j),
            Action::Cycle(next) => self.activate(if next {
                (i + 1) % count
            } else {
                (i + count - 1) % count
            }),
            Action::Split(rows) => self.split(if rows { Axis::Rows } else { Axis::Columns }),
            Action::SwitchUi(version) => {
                if !version.is_empty() && !crate::commands::valid_version(&version) {
                    return 0;
                }
                let Some(state) = self.handoff() else {
                    return 0;
                };
                if !crate::bridge::request_switch(Some(version), state) {
                    return 0;
                }
                self.notice("正在接入新版界面");
            }
            Action::Settings => self.open_settings(),
            Action::Rename(name)
                if name.chars().count() <= 64 && !name.chars().any(char::is_control) =>
            {
                let id = self.tab_id();
                let color = self.tab_menu.style_ref(id).1;
                self.tab_menu.set_style(id, Some(name), color);
            }
            Action::New { cmd, cwd } => {
                let shell = match cmd {
                    Some(true) => Shell::Cmd,
                    Some(false) => Shell::PowerShell,
                    None => self.active().shell,
                };
                let old = if let Some(dir) = cwd {
                    if !dir.is_absolute() {
                        return 0;
                    }
                    Some(std::mem::replace(&mut self.cwd, dir))
                } else {
                    None
                };
                self.add(shell);
                if let Some(dir) = old {
                    self.cwd = dir;
                }
                if self.tabs.tabs.len() == count {
                    return 0;
                }
            }
            _ => return 0,
        }
        self.sync_titles();
        if self.confirm.target.is_some() { 2 } else { 1 }
    }
}

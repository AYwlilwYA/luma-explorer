//! 文件关联页面只写入 Luma 内部选择。
use super::*;
use platform_win32::open_with as api;
use std::sync::mpsc::{self, Receiver, TryRecvError};

pub(super) const TIMER: usize = 10;
pub(super) const PRESETS: [&str; 5] = [".txt", ".pdf", ".jpg", ".mp4", ".mp3"];

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Event {
    Focus,
    Submit,
    Preset(&'static str),
    Clear(String),
    Select(String, String, String),
}
impl Event {
    pub(super) fn writes(&self) -> bool {
        matches!(self, Self::Clear(_) | Self::Select(..))
    }
}

type Status = Result<(String, Option<String>), String>;
struct Reply {
    ext: String,
    status: Status,
    choices: Result<Vec<(String, String)>, String>,
    saved: Option<Result<String, String>>,
}

pub(super) struct State {
    pub(super) field: TextFieldState,
    reply: Option<Reply>,
    job: Option<(bool, Receiver<Reply>)>,
    requested: String,
    queued: Option<String>,
}
impl Default for State {
    fn default() -> Self {
        let mut field = TextFieldState::new(64);
        field.insert_str(PRESETS[0]);
        Self {
            field,
            reply: None,
            job: None,
            requested: String::new(),
            queued: None,
        }
    }
}

fn verified(
    result: Result<(), String>,
    status: &Status,
    expected: Option<&str>,
) -> Result<String, String> {
    result?;
    let (_, actual) = status
        .as_ref()
        .map_err(|e| format!("无法回读打开方式 · {e}"))?;
    if actual.as_deref() != expected {
        return Err("回读结果不一致，请刷新后重试".into());
    }
    Ok(if expected.is_some() {
        "已更新 Luma 内的打开方式"
    } else {
        "Luma 已恢复跟随 Windows"
    }
    .into())
}

fn query(input: String, change: Option<Event>) -> Reply {
    let ext = match api::normalized(&input) {
        Ok(v) => v,
        Err(e) => {
            return Reply {
                ext: input,
                status: Err(e.clone()),
                choices: Err(e),
                saved: None,
            };
        }
    };
    let write = match &change {
        Some(Event::Clear(key)) if key == &ext => Some((api::clear(&ext), None)),
        Some(Event::Select(key, id, title)) if key == &ext => {
            Some((api::select(&ext, id), Some(title.as_str())))
        }
        Some(_) => Some((Err("扩展名已变化，请重新选择".into()), None)),
        None => None,
    };
    let status = api::status(&ext);
    let saved = write.map(|(result, expected)| verified(result, &status, expected));
    let choices = if status.is_ok() {
        api::choices(&ext)
    } else {
        Ok(Vec::new())
    };
    if std::env::var("LUMA_SETTINGS_TRACE").as_deref() == Ok("1") {
        eprintln!(
            "settings defaults write={} read_ok={} choices_ok={} verified={}",
            change.is_some(),
            status.is_ok(),
            choices.is_ok(),
            saved.as_ref().is_none_or(Result::is_ok)
        );
    }
    Reply {
        ext,
        status,
        choices,
        saved,
    }
}

impl State {
    fn set_text(&mut self, text: &str) {
        self.field.clear();
        self.field.insert_str(text);
    }
    pub(super) fn rows(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        let mut push = |title: String, detail: String, widget: Widget| {
            let mut row = Row::new(2, title, detail, widget).at(Page::Defaults);
            row.id = 280_000_000 + rows.len() as u32 * 8;
            rows.push(row);
        };
        push(
            "文件扩展名".into(),
            String::new(),
            Widget::Extension(Action::Defaults(Event::Focus)),
        );
        let system = Widget::Button(
            "打开设置",
            Action::SystemUi(SystemUi::Native(NativeTarget::DefaultApps)),
        );
        if let Some((write, _)) = &self.job {
            push(
                if *write {
                    "正在保存并回读…"
                } else {
                    "正在查询关联应用…"
                }
                .into(),
                "系统默认应用需要在 Windows 设置中确认。".into(),
                Widget::Info,
            );
            return rows;
        }
        let Some(data) = &self.reply else {
            push(
                "选择文件类型".into(),
                "输入扩展名后按回车查询，或直接选择常用类型。".into(),
                Widget::Info,
            );
            return rows;
        };
        let ext = &data.ext;
        if self.field.text.trim() != ext {
            push(
                "扩展名已更改".into(),
                "按回车或点击查询，查看当前类型的打开方式。".into(),
                Widget::Info,
            );
            return rows;
        }
        let (windows, local) = match &data.status {
            Ok(pair) => pair,
            Err(error) => {
                push("无法读取打开方式".into(), error.clone(), Widget::Warning);
                push(
                    "Windows 默认应用".into(),
                    "在系统设置中选择应用并确认更改。".into(),
                    system,
                );
                return rows;
            }
        };
        push(
            format!("Windows 默认应用  ·  {ext}  ·  {windows}"),
            "在 Windows 设置中选择并确认，返回后自动刷新。".into(),
            system,
        );
        if let Some(title) = local {
            push(
                format!("Luma 默认应用  ·  {title}"),
                format!("仅影响 Luma 中的 {ext} 文件，清除后跟随 Windows。"),
                Widget::Button("清除", Action::Defaults(Event::Clear(ext.clone()))),
            );
        } else {
            push(
                format!("Luma 跟随 Windows  ·  {windows}"),
                "从下方选择其他应用，只改变 Luma 内的打开方式。".into(),
                Widget::Info,
            );
        }
        match &data.choices {
            Err(e) => push("无法列出可用应用".into(), e.clone(), Widget::Warning),
            Ok(list) if list.is_empty() => push(
                "没有可选应用".into(),
                "安装支持此类型的程序后刷新。".into(),
                Widget::Info,
            ),
            Ok(list) => {
                for (id, title) in list {
                    push(
                        title.clone(),
                        format!("用此应用打开 Luma 中的 {ext} 文件"),
                        Widget::Button(
                            "选用",
                            Action::Defaults(Event::Select(ext.clone(), id.clone(), title.clone())),
                        ),
                    );
                }
            }
        }
        rows
    }
}

impl AppState {
    pub(super) fn refresh_defaults(&mut self) {
        if self.defaults.job.is_none() {
            self.query_defaults(None);
        }
    }
    fn query_defaults(&mut self, change: Option<Event>) {
        let input = self.defaults.field.text.trim().to_string();
        if let Some((write, _)) = &self.defaults.job {
            if change.is_none() && !write {
                self.defaults.queued = Some(input);
            } else {
                self.report(Err("请等待打开方式操作完成".into()));
            }
            return;
        }
        let (tx, rx) = mpsc::channel();
        let writing = change.is_some();
        self.defaults.requested.clone_from(&input);
        if unsafe { SetTimer(Some(self.hwnd), TIMER, 80, None) } == 0 {
            self.report(Err("无法接收打开方式结果，未执行操作".into()));
            return;
        }
        if std::thread::Builder::new()
            .name("settings-open-with".into())
            .spawn(move || {
                let _ = tx.send(query(input, change));
            })
            .is_err()
        {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER);
            }
            self.report(Err("无法启动打开方式任务".into()));
            return;
        }
        self.defaults.job = Some((writing, rx));
        self.confirm = None;
        if self.page == Page::Defaults {
            self.filter_rows();
            self.selected = None;
            self.scroll.jump_to(0.);
            self.render();
        }
    }
    pub(super) fn poll_defaults(&mut self) {
        let Some((_, rx)) = &self.defaults.job else {
            return;
        };
        let reply = match rx.try_recv() {
            Ok(r) => Some(r),
            Err(TryRecvError::Empty) => return,
            Err(_) => None,
        };
        self.defaults.job = None;
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER);
        }
        if let Some(next) = self.defaults.queued.take() {
            if next == self.defaults.field.text.trim() {
                self.query_defaults(None);
                return;
            }
        }
        if let Some(mut data) = reply {
            if let Some(saved) = data.saved.take() {
                self.report(saved);
            }
            if self.defaults.field.text.trim() == self.defaults.requested
                && !self.defaults.field.focused
            {
                self.defaults.set_text(&data.ext);
            }
            self.defaults.reply = Some(data);
        } else {
            self.defaults.reply = None;
            self.report(Err("打开方式查询中断，请刷新后核对".into()));
        }
        if self.page == Page::Defaults {
            self.filter_rows();
        }
        self.render();
    }
    pub(super) fn default_action(&mut self, event: Event) {
        match event {
            Event::Focus => {
                self.defaults.field.set_focused(true);
                self.ensure_anim_timer();
                self.defaults.field.select_all();
                self.selected = Some(0);
                unsafe {
                    let _ = SetTimer(Some(self.hwnd), ID_CARET_TIMER, 500, None);
                }
            }
            Event::Submit => self.query_defaults(None),
            Event::Preset(ext) => {
                if matches!(self.defaults.job, Some((true, _))) {
                    return;
                }
                self.defaults.set_text(ext);
                self.query_defaults(None);
            }
            change => self.query_defaults(Some(change)),
        }
    }
    pub(super) fn default_input(
        &mut self,
        msg: u32,
        key: u16,
        ctrl: bool,
        shift: bool,
        repeat: bool,
    ) -> bool {
        if self.page != Page::Defaults || !self.search.text.trim().is_empty() || self.search.focused
        {
            return false;
        }
        if !self.defaults.field.focused {
            if msg == WM_CHAR && key == b'.' as u16 && !ctrl && self.confirm.is_none() {
                self.default_action(Event::Focus);
            } else {
                return false;
            }
        }
        let field = &mut self.defaults.field;
        if msg == WM_CHAR {
            if !ctrl
                && key >= 32
                && key != 127
                && let Some(ch) = char::from_u32(key as u32)
            {
                field.insert_char(ch);
            }
        } else {
            match key {
                0x0d if !repeat => {
                    self.execute_action(Action::Defaults(Event::Submit));
                    return true;
                }
                0x1b | 0x09 | 0x28 => {
                    field.set_focused(false);
                    self.focus_search(false);
                    self.selected = Some(0);
                }
                0x46 if ctrl => {
                    self.focus_search(true);
                }
                0x41 if ctrl => field.select_all(),
                0x43 if ctrl => {
                    let _ = sys_backend::copy(&field.selected_text());
                }
                0x58 if ctrl => {
                    if sys_backend::copy(&field.selected_text()) {
                        field.delete_selection();
                    }
                }
                0x56 if ctrl => {
                    if let Some(s) = sys_backend::paste() {
                        field.insert_str(&s);
                    }
                }
                0x08 => field.backspace(),
                0x2e => field.delete_forward(),
                0x25 => field.move_left(shift),
                0x27 => field.move_right(shift),
                0x24 => field.move_home(shift),
                0x23 => field.move_end(shift),
                _ => return true,
            }
        }
        self.filter_rows();
        self.render();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn defaults_distinguish_system_and_luma_and_guard_stale_rows() {
        let mut state = State::default();
        state.set_text(".xyz");
        state.reply = Some(Reply {
            ext: ".xyz".into(),
            status: Ok(("系统应用".into(), Some("本地应用".into()))),
            choices: Ok(vec![("one".into(), "候选应用".into())]),
            saved: None,
        });
        let rows = state.rows();
        assert_eq!(rows.len(), 4);
        assert!(rows[1].title.contains("系统应用"));
        assert!(rows[2].title.contains("本地应用"));
        assert!(rows[2].guarded() && rows[3].guarded());
        assert_eq!(
            rows[3].action(),
            Some(Action::Defaults(Event::Select(
                ".xyz".into(),
                "one".into(),
                "候选应用".into()
            )))
        );
        state.set_text(".pdf");
        assert!(!state.rows().iter().any(Row::guarded));
    }
    #[test]
    fn defaults_require_verified_selection_and_clear() {
        let before = Ok(("system".into(), None));
        let after = Ok(("system".into(), Some("local".into())));
        assert!(verified(Ok(()), &before, None).is_ok());
        assert!(verified(Ok(()), &after, None).is_err());
        assert!(verified(Ok(()), &after, Some("local")).is_ok());
        assert!(verified(Ok(()), &before, Some("local")).is_err());
        assert!(verified(Err("拒绝".into()), &after, Some("local")).is_err());
        assert!(verified(Ok(()), &Err("读取失败".into()), None).is_err());
    }
}

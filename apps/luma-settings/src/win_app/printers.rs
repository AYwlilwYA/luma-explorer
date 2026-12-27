use super::*;
use platform_win32::printers::{
    PrintJob, Printer, QueueCommand, list, manage_job, queue_jobs, set_default,
};
use std::sync::mpsc::{self, Receiver, TryRecvError};

pub(super) const TIMER: usize = 8;
type Reply = Result<Vec<Printer>, String>;
#[derive(Default)]
pub(super) struct State {
    data: Option<Reply>,
    pending: Option<Receiver<Reply>>,
    queue: Option<(String, Result<Vec<PrintJob>, String>)>,
    reading: Option<Receiver<QueueReply>>,
    expanded: Option<PrintJob>,
    confirming: bool,
    changing: bool,
}

fn print_dialog(name: &str, op: u8) -> Result<(), String> {
    let flag = match op {
        1 => "/e",
        _ => return Err("不支持的打印操作".into()),
    };
    if name.is_empty() || name.contains(['\0', '"', '\n', '\r']) {
        return Err("打印机名称不可用".into());
    }
    let mut dir = [0; 1024];
    let len =
        unsafe { windows::Win32::System::SystemInformation::GetSystemDirectoryW(Some(&mut dir)) }
            as usize;
    if !(1..dir.len()).contains(&len) {
        return Err("无法定位打印组件".into());
    }
    let dir = std::path::PathBuf::from(String::from_utf16_lossy(&dir[..len]));
    std::process::Command::new(dir.join("rundll32.exe"))
        .current_dir(&dir)
        .args(["printui.dll,PrintUIEntry", flag, "/n", name])
        .spawn()
        .map(|_| ())
        .map_err(|_| "无法打开打印机窗口".into())
}

impl State {
    pub(super) fn rows(&self) -> Vec<Row> {
        let items = match &self.data {
            Some(Ok(list)) if !list.is_empty() => list
                .iter()
                .map(|item| {
                    let status = if item.problem {
                        "需要处理"
                    } else if item.jobs > 0 {
                        "队列中"
                    } else {
                        "暂无任务"
                    };
                    Row::new(
                        6,
                        &item.name,
                        if item.jobs > 0 {
                            format!("{status}  ·  {} 个任务", item.jobs)
                        } else {
                            status.to_owned()
                        },
                        Widget::Button("队列", Action::Printer(item.name.clone(), 0)),
                    )
                })
                .collect(),
            Some(Err(e)) => vec![Row::new(
                6,
                "打印服务不可用",
                e,
                Widget::Button("重试", Action::Refresh),
            )],
            Some(Ok(_)) => vec![Row::new(
                6,
                "尚未安装打印机",
                "可从 Windows 添加网络或本地打印机",
                Widget::Info,
            )],
            None => vec![Row::new(
                6,
                "读取打印队列…",
                "正在查找已安装的打印机",
                Widget::Info,
            )],
        };
        let mut rows: Vec<Row> = items;
        rows.push(Row::new(
            6,
            "添加打印机或扫描仪",
            "Windows  ·  发现新设备和配置驱动",
            Widget::Link(
                LumaIcon::Plus,
                Action::SystemUi(SystemUi::Native(NativeTarget::Printers)),
            ),
        ));
        for (n, row) in rows.iter_mut().enumerate() {
            row.page = Page::Printers;
            row.id = 235_000_000 + n as u32 * 8;
        }
        rows
    }

    pub(super) fn widget(&self, name: &str) -> PanelWidget<Action> {
        if let Some(Ok(items)) = &self.data
            && let Some(item) = items.iter().find(|p| p.name == name)
        {
            let op = |n| Action::Printer(name.into(), n);
            return PanelWidget::Printer {
                default: item.default,
                problem: item.problem,
                queue: op(0),
                preferences: op(1),
                set_default: op(2),
            };
        }
        PanelWidget::Warning
    }
}
use luma_ui::control_panel::PanelWidget;

impl AppState {
    pub(super) fn refresh_printers(&mut self) {
        self.printer_action(String::new(), 3);
    }
    pub(super) fn printer_action(&mut self, name: String, op: u8) {
        if self.page != Page::Printers {
            return;
        }
        if op == 1 {
            if let Err(e) = print_dialog(&name, op) {
                self.report(Err(e))
            }
            return;
        }
        if self.printers.pending.is_some() {
            if op == 2 {
                self.report(Err("请等待上次打印机操作完成".into()));
            }
            return;
        }
        let (tx, rx) = mpsc::channel();
        if std::thread::Builder::new()
            .name("settings-print".into())
            .spawn(move || {
                let result = if op == 2 {
                    set_default(&name).and_then(|_| list())
                } else {
                    list()
                };
                let _ = tx.send(result);
            })
            .is_err()
        {
            self.report(Err("无法读取打印机".into()));
            return;
        }
        self.printers.pending = Some(rx);
        unsafe {
            let _ = SetTimer(Some(self.hwnd), TIMER, 150, None);
        }
    }
    pub(super) fn poll_printers(&mut self) {
        if self.pressed_id.is_some() {
            return;
        }
        self.poll_queue();
        let Some(job) = &self.printers.pending else {
            if self.printers.reading.is_none() {
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), TIMER);
                }
            }
            return;
        };
        let value = match job.try_recv() {
            Err(TryRecvError::Empty) => return,
            Err(_) => Err("打印服务未响应".into()),
            Ok(v) => v,
        };
        self.printers.pending = None;
        self.printers.data = Some(value);
        if self.page == Page::Printers {
            self.filter_rows();
            self.render();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn printer_cards_distinguish_queue_and_preferences() {
        let s = State {
            data: Some(Ok(vec![Printer {
                name: "Local A".into(),
                jobs: 3,
                problem: true,
                default: false,
            }])),
            ..Default::default()
        };
        let rows = s.rows();
        assert_eq!(rows.len(), 2);
        assert!(rows[0].detail.contains("需要处理"));
        assert!(matches!(
            s.widget("Local A"),
            PanelWidget::Printer {
                queue: Action::Printer(_, 0),
                preferences: Action::Printer(_, 1),
                set_default: Action::Printer(_, 2),
                ..
            }
        ));
        assert!(print_dialog("", 1).is_err());
    }
}

type QueueReply = (
    String,
    Result<Vec<PrintJob>, String>,
    Option<Result<(), String>>,
);
#[derive(Debug, Clone, PartialEq)]
pub(super) enum JobAction {
    Toggle(PrintJob),
    Confirm(PrintJob),
    Apply(PrintJob, QueueCommand),
}

impl State {
    pub(super) fn leave_queue(&mut self) {
        self.expanded = None;
        self.confirming = false;
        self.queue = None;
    }

    pub(super) fn queue_rows(&self, name: &str) -> Vec<Row> {
        let mut rows = vec![Row::new(
            6,
            "打印队列",
            name,
            Widget::Button("刷新", Action::Refresh),
        )];
        match self
            .queue
            .as_ref()
            .filter(|(n, _)| n == name)
            .map(|(_, v)| v)
        {
            None => rows.push(Row::new(
                6,
                "正在读取任务",
                "等待打印服务响应",
                Widget::Info,
            )),
            Some(Err(error)) => rows.push(Row::new(
                6,
                "无法读取队列",
                error,
                Widget::Button("重试", Action::Refresh),
            )),
            Some(Ok(jobs)) if jobs.is_empty() => rows.push(Row::new(
                6,
                "队列为空",
                "新的打印任务会自动显示在这里",
                Widget::Info,
            )),
            Some(Ok(jobs)) => {
                for job in jobs {
                    let open = self.expanded.as_ref().is_some_and(|j| j.same_job(job));
                    let pages = if job.pages > 0 {
                        format!("{} / {} 页", job.printed, job.pages)
                    } else if job.printed > 0 {
                        format!("已打印 {} 页", job.printed)
                    } else {
                        "页数待定".into()
                    };
                    let title = if job.document.is_empty() {
                        format!("打印任务 #{}", job.id)
                    } else {
                        job.document.clone()
                    };
                    let mut details = format!("{} · {pages} · #{}", job.state(), job.id);
                    if !job.owner.is_empty() {
                        details.push_str(&format!(" · {}", job.owner));
                    }
                    let button = |title, act| Widget::Button(title, Action::Queue(act));
                    rows.push(Row::new(
                        6,
                        title,
                        details,
                        if job.finished() {
                            Widget::Info
                        } else {
                            button(
                                if open { "收起" } else { "管理" },
                                JobAction::Toggle(job.clone()),
                            )
                        },
                    ));
                    if !open || job.finished() {
                        continue;
                    }
                    if self.changing {
                        rows.push(Row::new(6, "正在处理", "正在核对队列状态", Widget::Info));
                    } else if self.confirming {
                        rows.push(Row::new(
                            6,
                            "取消后无法恢复",
                            &job.document,
                            button(
                                "确认取消",
                                JobAction::Apply(job.clone(), QueueCommand::Cancel),
                            ),
                        ));
                        rows.push(Row::new(
                            6,
                            "保留打印任务",
                            "返回任务操作",
                            button("保留", JobAction::Confirm(job.clone())),
                        ));
                    } else {
                        let (text, cmd) = if job.paused() {
                            ("继续", QueueCommand::Resume)
                        } else {
                            ("暂停", QueueCommand::Pause)
                        };
                        rows.push(Row::new(
                            6,
                            "打印进度",
                            &job.document,
                            button(text, JobAction::Apply(job.clone(), cmd)),
                        ));
                        rows.push(Row::new(
                            6,
                            "取消打印",
                            "仅移除此任务",
                            button("取消打印", JobAction::Confirm(job.clone())),
                        ));
                    }
                }
            }
        }
        for (i, r) in rows.iter_mut().enumerate() {
            r.page = Page::PrintQueue(name.into());
            r.id = 236_000_000 + i as u32 * 8;
        }
        rows
    }
}
impl AppState {
    pub(super) fn queue_action(&mut self, action: JobAction) {
        let Page::PrintQueue(name) = &self.page else {
            return;
        };
        if self.printers.changing {
            return;
        }
        let job = match &action {
            JobAction::Toggle(j) | JobAction::Confirm(j) | JobAction::Apply(j, _) => j,
        };
        if !self
            .printers
            .queue
            .as_ref()
            .is_some_and(|(n, r)| n == name && r.as_ref().is_ok_and(|jobs| jobs.contains(job)))
        {
            return;
        }
        let open = self
            .printers
            .expanded
            .as_ref()
            .is_some_and(|old| old.same_job(job));
        match action {
            JobAction::Toggle(j) => {
                self.printers.expanded = (!open).then_some(j);
                self.printers.confirming = false;
            }
            JobAction::Confirm(_) if open => self.printers.confirming = !self.printers.confirming,
            JobAction::Apply(j, cmd)
                if open && self.printers.confirming == (cmd == QueueCommand::Cancel) =>
            {
                self.request_queue(Some((j, cmd)));
            }
            _ => return,
        }
        self.filter_rows();
        self.render();
    }
    pub(super) fn request_queue(&mut self, edit: Option<(PrintJob, QueueCommand)>) {
        let Page::PrintQueue(name) = &self.page else {
            return;
        };
        if self.printers.changing || (self.printers.reading.is_some() && edit.is_none()) {
            return;
        }
        let name = name.clone();
        let (tx, rx) = mpsc::channel();
        let changing = edit.is_some();
        if std::thread::Builder::new()
            .name("settings-print-queue".into())
            .spawn(move || {
                let result = edit.map(|(job, cmd)| manage_job(&name, &job, cmd));
                let snapshot = queue_jobs(&name);
                if snapshot.is_err() || result.as_ref().is_some_and(Result::is_err) {
                    eprintln!(
                        "luma-settings: print_queue refresh_failed={} edit={changing}",
                        snapshot.is_err()
                    );
                }
                let _ = tx.send((name, snapshot, result));
            })
            .is_err()
        {
            self.report(Err("无法启动队列读取".into()));
            return;
        }
        self.printers.reading = Some(rx);
        self.printers.changing = changing;
        unsafe {
            let _ = SetTimer(Some(self.hwnd), TIMER, 150, None);
        }
    }
    fn poll_queue(&mut self) {
        let Some(rx) = &self.printers.reading else {
            return;
        };
        let result = rx.try_recv();
        if matches!(result, Err(TryRecvError::Empty)) {
            return;
        }
        self.printers.reading = None;
        self.printers.changing = false;
        let Page::PrintQueue(current) = &self.page else {
            return;
        };
        let (name, snapshot, edit) =
            result.unwrap_or_else(|_| (current.clone(), Err("读取打印任务中断".into()), None));
        if &name != current {
            self.request_queue(None);
            return;
        }
        let same = self
            .printers
            .queue
            .as_ref()
            .is_some_and(|(n, data)| n == current && data == &snapshot);
        if same && edit.is_none() {
            return;
        }
        if !self.printers.expanded.as_ref().is_some_and(|old| {
            snapshot
                .as_ref()
                .is_ok_and(|v| v.iter().any(|j| j.same_job(old) && !j.finished()))
        }) {
            self.printers.expanded = None;
            self.printers.confirming = false;
        }
        self.printers.queue = Some((name, snapshot));
        if let Some(outcome) = edit {
            self.printers.confirming = false;
            if let Err(e) = outcome {
                self.report(Err(e));
            }
        }
        self.filter_rows();
        self.render();
    }
}

#[test]
fn queue_confirmation_keeps_the_second_click_safe() {
    let mut job = PrintJob::default();
    job.id = 123;
    let mut state = State::default();
    state.queue = Some(("lab".into(), Ok(vec![job.clone()])));
    state.expanded = Some(job);
    let rows = state.queue_rows("lab");
    assert!(matches!(
        rows[3].widget,
        Widget::Button(_, Action::Queue(JobAction::Confirm(_)))
    ));
    state.confirming = true;
    let rows = state.queue_rows("lab");
    assert!(matches!(
        rows[3].widget,
        Widget::Button("保留", Action::Queue(JobAction::Confirm(_)))
    ));
    assert!(matches!(
        rows[2].widget,
        Widget::Button(_, Action::Queue(JobAction::Apply(_, QueueCommand::Cancel)))
    ));
    assert_eq!(state.queue_rows("other").len(), 2);
    state.leave_queue();
    assert!(!state.confirming && state.expanded.is_none() && state.queue.is_none());
}

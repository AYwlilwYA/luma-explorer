use super::*;
use platform_win32::printers::{Printer, list, set_default};
use std::sync::mpsc::{self, Receiver, TryRecvError};

pub(super) const TIMER: usize = 8;
type Reply = Result<Vec<Printer>, String>;
#[derive(Default)]
pub(super) struct State {
    data: Option<Reply>,
    pending: Option<Receiver<Reply>>,
}

fn print_dialog(name: &str, op: u8) -> Result<(), String> {
    let flag = match op {
        0 => "/o",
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
        if op < 2 {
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
        let Some(job) = &self.printers.pending else {
            return;
        };
        let value = match job.try_recv() {
            Err(TryRecvError::Empty) => return,
            Err(_) => Err("打印服务未响应".into()),
            Ok(v) => v,
        };
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER);
        }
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

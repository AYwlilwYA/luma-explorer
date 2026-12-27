use luma_ui::{LumaDialog, dialog::ReportTone};
use std::{collections::VecDeque, path::PathBuf, sync::Arc};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    Complete,
    Partial(u64),
    Skipped,
    Failed,
    DeviceError(u32),
    CloudError(&'static str),
    CloudWaiting(&'static str),
    Unknown,
    Stopped,
    Pending,
}

impl Outcome {
    fn label(self) -> &'static str {
        match self {
            Self::Complete => "已完成",
            Self::Partial(_) => "部分完成",
            Self::Skipped => "已跳过",
            Self::CloudWaiting(_) => "等待同步",
            Self::Failed | Self::CloudError(_) | Self::DeviceError(_) => "失败",
            Self::Unknown => "未确认",
            Self::Stopped => "已中止",
            Self::Pending => "未开始",
        }
    }
}

#[derive(Debug)]
pub(crate) struct Report {
    pub id: u64,
    pub verb: &'static str,
    pub destination: PathBuf,
    pub sources: Arc<Vec<PathBuf>>,
    pub outcomes: Vec<Outcome>,
    pub reason: Option<String>,
    pub summary: String,
}

pub(super) fn device_failure(code: u32) -> String {
    let why = match code {
        0x80070070 | 0x80270032 | 0x80270033 => "目标空间不足",
        0x80070005 | 0x80270021 | 0x80270022 => "无权访问，请解锁设备并允许文件传输",
        0x80070002 | 0x80070003 | 0x80270023 => "文件或目录已移除",
        0x80070015 | 0x8007048f | 0x8007001f => "设备未就绪，请检查连接",
        0x80070020 => "文件被占用",
        0x80270027 => "源文件被占用，请关闭后重试",
        0x80270028 => "目标文件被占用，请关闭后重试",
        0x80270024 => "目标目录已移除，请重新选择",
        0x8027000d => "文件超过目标存储支持的大小",
        0x8027003f => "目标只读，请检查写入权限",
        0x80070050 | 0x800700b7 => "同名项目已存在",
        _ => "传输失败，请检查设备连接和剩余空间",
    };
    format!("{why} (0x{code:08X})")
}

impl Report {
    pub fn new(
        id: u64,
        verb: &'static str,
        destination: PathBuf,
        sources: Arc<Vec<PathBuf>>,
        outcomes: Vec<Outcome>,
        reason: Option<String>,
    ) -> Self {
        let mut counts = [0usize; 8];
        for item in &outcomes {
            counts[match item {
                Outcome::Complete => 0,
                Outcome::Partial(_) => 1,
                Outcome::Skipped => 2,
                Outcome::Failed | Outcome::CloudError(_) | Outcome::DeviceError(_) => 3,
                Outcome::Unknown => 6,
                Outcome::CloudWaiting(_) => 7,
                Outcome::Stopped => 4,
                Outcome::Pending => 5,
            }] += 1;
        }
        counts[5] += sources.len().saturating_sub(outcomes.len());
        let summary = [
            "已完成",
            "部分完成",
            "跳过",
            "失败",
            "中止",
            "未开始",
            "未确认",
            "等待同步",
        ]
        .into_iter()
        .zip(counts)
        .filter(|(_, n)| *n > 0)
        .map(|(label, n)| format!("{label} {n}"))
        .collect::<Vec<_>>()
        .join("  ·  ");
        tracing::debug!(target:"luma_files::results", id, ?counts, "finished");
        Self {
            id,
            verb,
            destination,
            sources,
            outcomes,
            reason,
            summary,
        }
    }

    fn outcome(&self, i: usize) -> Outcome {
        self.outcomes.get(i).copied().unwrap_or(Outcome::Pending)
    }

    fn detail(&self, i: usize) -> String {
        let parent = || {
            self.sources[i]
                .parent()
                .unwrap_or(self.sources[i].as_path())
                .display()
                .to_string()
        };
        match self.outcome(i) {
            Outcome::Partial(n) => format!("目录内跳过 {n} 项"),
            Outcome::Failed | Outcome::Stopped => self
                .reason
                .clone()
                .unwrap_or_else(|| "操作中断，请核对已写入内容".into()),
            Outcome::Pending => self
                .reason
                .clone()
                .filter(|_| self.verb.starts_with("设备"))
                .unwrap_or_else(|| "任务已停止，未处理此项".into()),
            Outcome::Unknown => self.reason.clone().unwrap_or_else(|| {
                if self.verb == "设备删除" {
                    "设备未确认，请刷新目录核对删除结果".into()
                } else {
                    "设备未确认，请核对两端内容后再试".into()
                }
            }),
            Outcome::CloudError(reason) | Outcome::CloudWaiting(reason) => reason.into(),
            Outcome::DeviceError(code) => device_failure(code),
            _ => parent(),
        }
    }

    pub fn text(&self) -> String {
        use std::fmt::Write;
        let mut text = format!(
            "{} #{} → {}\r\n{}\r\n",
            self.verb,
            self.id,
            self.destination.display(),
            self.summary
        );
        if let Some(reason) = &self.reason {
            let _ = write!(text, "{reason}\r\n");
        }
        for (i, path) in self.sources.iter().enumerate() {
            let status = self.outcome(i);
            let _ = write!(text, "{}\t{}", status.label(), path.display());
            if matches!(
                status,
                Outcome::Partial(_)
                    | Outcome::Unknown
                    | Outcome::DeviceError(_)
                    | Outcome::CloudError(_)
                    | Outcome::CloudWaiting(_)
            ) {
                let _ = write!(text, "\t{}", self.detail(i));
            }
            text.push_str("\r\n");
        }
        text
    }
}

#[derive(Default)]
pub(crate) struct History {
    reports: VecDeque<Arc<Report>>,
    // 浏览期间固定顺序，新完成的任务在下次打开时显示。
    visible: Vec<Arc<Report>>,
    page: usize,
    capacity: usize,
}

impl History {
    pub fn push(&mut self, r: Arc<Report>) {
        self.reports.push_front(r);
        self.reports.truncate(8);
    }
    pub fn available(&self) -> bool {
        !self.reports.is_empty()
    }
    pub fn close(&mut self) {
        self.visible.clear();
    }
    pub fn active(&self) -> bool {
        !self.visible.is_empty()
    }
    pub fn open(&mut self, height: f32) {
        self.visible = self.reports.iter().cloned().collect();
        self.page = 0;
        self.capacity = (((height - 212.) / 48.).floor() as usize).clamp(1, 6);
    }
    fn pages(&self, r: &Report) -> usize {
        r.sources.len().div_ceil(self.capacity).max(1)
    }
    fn current(&self) -> (&Report, usize) {
        let mut p = self.page;
        for r in &self.visible {
            let pages = self.pages(r);
            if p < pages {
                return (r, p);
            }
            p -= pages;
        }
        unreachable!()
    }
    pub fn text(&self) -> String {
        self.current().0.text()
    }
    pub fn show(&mut self, dialog: &mut LumaDialog, step: isize) {
        let total = self.visible.iter().map(|r| self.pages(r)).sum::<usize>();
        if total == 0 {
            return;
        }
        self.page = self.page.saturating_add_signed(step).min(total - 1);
        let (r, p) = self.current();
        let start = p * self.capacity;
        let rows = r
            .sources
            .iter()
            .enumerate()
            .skip(start)
            .take(self.capacity)
            .map(|(i, path)| {
                let outcome = r.outcome(i);
                let tone = match outcome {
                    Outcome::Failed | Outcome::CloudError(_) | Outcome::DeviceError(_) => {
                        ReportTone::Danger
                    }
                    Outcome::Partial(_)
                    | Outcome::Stopped
                    | Outcome::Unknown
                    | Outcome::CloudWaiting(_) => ReportTone::Warning,
                    Outcome::Complete => ReportTone::Success,
                    _ => ReportTone::Muted,
                };
                let name = path
                    .file_name()
                    .unwrap_or(path.as_os_str())
                    .to_string_lossy()
                    .into_owned();
                (outcome.label().into(), name, r.detail(i), tone)
            })
            .collect();
        let title = format!(
            "{}记录  #{}     ·     第 {} / {} 页",
            r.verb,
            r.id,
            self.page + 1,
            total
        );
        let sub = format!("{}\n目标  {}", r.summary, r.destination.display());
        dialog.open_report(
            &title,
            &sub,
            rows,
            self.capacity.min(r.sources.len().max(1)),
            self.page > 0,
            self.page + 1 < total,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn device_failure_lists_unconfirmed_and_translates_error_codes() {
        let mut r = Report::new(
            17,
            "设备复制",
            "手机".into(),
            Arc::new(vec!["一".into(), "二".into(), "三".into()]),
            vec![
                Outcome::Complete,
                Outcome::DeviceError(0x80070070),
                Outcome::Unknown,
            ],
            None,
        );
        let text = r.text();
        assert!(text.contains("已完成 1") && text.contains("失败 1") && text.contains("未确认 1"));
        assert!(text.contains("目标空间不足 (0x80070070)"));
        assert!(text.contains("未确认\t三"));
        r.reason = Some("连接中断，请检查目标文件".into());
        assert!(r.detail(2).contains("连接中断"));
        assert!(!r.detail(0).contains("连接中断"));
        r.outcomes[1] = Outcome::DeviceError(0x80270027);
        assert!(r.text().contains("源文件被占用，请关闭后重试 (0x80270027)"));
    }

    fn sample(id: u64) -> Arc<Report> {
        let paths = (0..9)
            .map(|i| PathBuf::from(format!("dir/{i}.txt")))
            .collect();
        Arc::new(Report::new(
            id,
            "复制",
            "target".into(),
            Arc::new(paths),
            vec![
                Outcome::Complete,
                Outcome::Partial(3),
                Outcome::Skipped,
                Outcome::Failed,
            ],
            Some("出错".into()),
        ))
    }
    #[test]
    fn reports_count_selected_items_and_preserve_unstarted_paths() {
        let r = sample(3);
        assert!(r.summary.contains("未开始 5"));
        assert!(r.text().contains("目录内跳过 3 项"));
        assert!(r.text().contains("未开始\tdir/8.txt"));
        assert_eq!(r.text().matches("失败\t").count(), 1);
    }
    #[test]
    fn history_keeps_active_pages_stable_across_completion() {
        let mut h = History::default();
        for i in 1..=9 {
            h.push(sample(i));
        }
        h.open(640.);
        let mut dialog = LumaDialog::default();
        h.show(&mut dialog, 1);
        h.push(sample(10));
        assert_eq!(h.current().0.id, 9);
        h.show(&mut dialog, 1);
        assert_eq!(h.current().0.id, 8);
        h.show(&mut dialog, 999);
        assert_eq!(h.current().0.id, 2);
        h.close();
        h.open(640.);
        assert_eq!(h.current().0.id, 10);
    }
}

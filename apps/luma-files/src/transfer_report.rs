use luma_ui::{LumaDialog, dialog::ReportTone};
use std::{collections::VecDeque, path::PathBuf, sync::Arc};

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

#[derive(Debug)]
pub(crate) struct DeviceTask {
    pub cancel: Arc<AtomicBool>,
    pub current: Arc<AtomicUsize>,
    pub id: usize,
    submitted: AtomicBool,
    deleting: bool,
    total: usize,
    checked: AtomicUsize,
    dispatched: AtomicBool,
}

impl DeviceTask {
    pub fn cancelled(&self) -> bool { self.cancel.load(Ordering::Acquire) }
    pub fn stop(&self) { self.cancel.store(true, Ordering::Release); }
    pub fn checked(&self) { self.checked.fetch_add(1, Ordering::Relaxed); }
    pub fn submit(&self) { self.submitted.store(true, Ordering::Release); }
    pub fn submitted(&self) -> bool { self.submitted.load(Ordering::Acquire) }
    pub fn dispatch(&self) { self.dispatched.store(true, Ordering::Release); }
    pub fn footer(&self, compact: bool) -> String {
        let action = if self.deleting { "设备删除" } else { "设备复制" };
        if self.cancelled() { return self.progress(); }
        let total = self.total;
        if !self.dispatched.load(Ordering::Acquire) {
            let checked = self.checked.load(Ordering::Acquire);
            return format!("设备核对 {checked}/{total} · 取消");
        }
        let current = self.current.load(Ordering::Acquire);
        if current == 0 { return format!("{action} · 准备中 · 取消"); }
        if compact { return format!("{action} {current}/{total} · 取消"); }
        format!("{action} · 第 {current}/{total} 项 · 取消")
    }
    pub fn progress(&self) -> String {
        let action = if self.deleting { "设备删除" } else { "设备复制" };
        if self.cancelled() { return format!("{action} · 正在取消"); }
        if self.dispatched.load(Ordering::Acquire) {
            let current = self.current.load(Ordering::Acquire);
            if current == 0 { return format!("取消{action} · 准备 {} 项", self.total); }
            return format!("取消{action} · 第 {current}/{} 项", self.total);
        }
        format!("取消{action} · 核对 {}/{}", self.checked.load(Ordering::Relaxed), self.total)
    }
}

#[derive(Debug, Default)]
pub(crate) struct DeviceSlot(std::sync::Weak<DeviceTask>, Option<(usize, String)>);

impl DeviceSlot {
    pub fn active(&self) -> Option<Arc<DeviceTask>> { self.0.upgrade() }

    pub fn changed(&mut self) -> bool {
        let now = self.active().filter(|t| t.submitted()).map(|t| (t.id, t.progress()));
        if now == self.1 { return false; }
        self.1 = now;
        true
    }

    pub fn cancel_id(&self, id: usize) -> bool {
        let Some(task) = self.active().filter(|t| t.id == id && t.submitted()) else { return false };
        task.stop();
        true
    }

    pub fn begin(&mut self, total: usize, deleting: bool) -> Option<Arc<DeviceTask>> {
        if self.active().is_some() || total == 0 { return None; }
        static NEXT: AtomicUsize = AtomicUsize::new(1);
        let task = Arc::new(DeviceTask {
            id: NEXT.fetch_add(1, Ordering::Relaxed), submitted: AtomicBool::new(false),
            current: Arc::new(AtomicUsize::new(0)),
            cancel: Arc::new(AtomicBool::new(false)), total, deleting,
            checked: AtomicUsize::new(0), dispatched: AtomicBool::new(false),
        });
        self.0 = Arc::downgrade(&task);
        Some(task)
    }
}

impl Drop for DeviceSlot {
    fn drop(&mut self) {
        if let Some(task) = self.active() { task.stop(); }
    }
}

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

// 协调线程在 join 后取回。工作线程异常退出时只将当前项保留为未确认。
#[derive(Clone, Default)]
pub(crate) struct Receipts(Arc<std::sync::Mutex<Vec<Outcome>>>);

impl Receipts {
    pub fn record<T>(&self, action: impl FnOnce() -> (T, Outcome)) -> T {
        let index = {
            let mut rows = self.0.lock().unwrap_or_else(|e| e.into_inner());
            rows.push(Outcome::Unknown);
            rows.len() - 1
        };
        let (result, outcome) = action();
        self.0.lock().unwrap_or_else(|e| e.into_inner())[index] = outcome;
        result
    }

    pub fn finish(self) -> Vec<Outcome> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(|e| e.into_inner()))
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
    incomplete: Vec<usize>,
    failed_check: bool,
    source_keys: Option<Vec<PathBuf>>,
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
        let incomplete = (0..sources.len())
            .filter(|&i| outcomes.get(i) != Some(&Outcome::Complete))
            .collect();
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
        let failed_check = verb.starts_with("设备") && outcomes.contains(&Outcome::Failed);
        Self {
            id,
            verb,
            destination,
            sources,
            outcomes,
            reason,
            summary,
            incomplete,
            failed_check,
            source_keys: None,
        }
    }

    // 设备目录使用会话令牌定位，显示路径只用于阅读和导出。
    pub fn with_source_keys(mut self, paths: Vec<PathBuf>) -> Self {
        self.source_keys = Some(paths);
        self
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
            Outcome::Pending if self.failed_check =>
                "本批核对未通过，此项未执行".into(),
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
        self.export(false)
    }

    fn export(&self, filtered: bool) -> String {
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
        if filtered {
            let _ = write!(text, "仅列出未完成项（{}）\r\n", self.incomplete.len());
        }
        let count = if filtered {
            self.incomplete.len()
        } else {
            self.sources.len()
        };
        for index in 0..count {
            let i = if filtered {
                self.incomplete[index]
            } else {
                index
            };
            let status = self.outcome(i);
            let path = &self.sources[i];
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
    filtered: Option<usize>,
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
        self.filtered = None;
    }
    pub fn active(&self) -> bool {
        !self.visible.is_empty()
    }
    pub fn open(&mut self, height: f32) {
        self.visible = self.reports.iter().cloned().collect();
        self.page = 0;
        self.filtered = None;
        self.capacity = (((height - 236.) / 48.).floor() as usize).clamp(1, 6);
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
        let r = self.current().0;
        if self.filtered.is_some() {
            r.export(true)
        } else {
            r.text()
        }
    }
    pub fn unfinished_sources(&self) -> std::collections::HashSet<&std::path::Path> {
        if !self.active() || self.filtered.is_none() { return Default::default(); }
        let report = self.current().0;
        let keys = report.source_keys.as_deref().unwrap_or(report.sources.as_slice());
        report.incomplete.iter().filter_map(|&i| keys.get(i).map(PathBuf::as_path)).collect()
    }

    pub fn toggle_filter(&mut self, dialog: &mut LumaDialog) {
        if !self.active() || self.current().0.incomplete.is_empty() {
            return;
        }
        self.filtered = if self.filtered.is_some() {
            None
        } else {
            Some(0)
        };
        self.show(dialog, 0);
    }
    pub fn show(&mut self, dialog: &mut LumaDialog, step: isize) {
        if !self.active() {
            return;
        }
        let filtered = self.filtered.is_some();
        let (page, total) = if let Some(current) = self.filtered {
            let pages = self
                .current()
                .0
                .incomplete
                .len()
                .div_ceil(self.capacity)
                .max(1);
            let next = current.saturating_add_signed(step).min(pages - 1);
            self.filtered = Some(next);
            (next, pages)
        } else {
            let pages = self.visible.iter().map(|r| self.pages(r)).sum::<usize>();
            self.page = self.page.saturating_add_signed(step).min(pages - 1);
            (self.page, pages)
        };
        let (r, p) = self.current();
        let start = self.filtered.unwrap_or(p) * self.capacity;
        let len = if filtered {
            r.incomplete.len()
        } else {
            r.sources.len()
        };
        let rows = (start..(start + self.capacity).min(len))
            .map(|index| {
                let i = if filtered { r.incomplete[index] } else { index };
                let path = &r.sources[i];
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
        let title = format!("{}记录  #{}    ·    {} / {}", r.verb, r.id, page + 1, total);
        let note = r.reason.as_deref().unwrap_or(if filtered {
            "S 选中未完成源项，优先当前栏    ·    Ctrl+C 复制全部筛选页"
        } else if r.incomplete.is_empty() {
            "Ctrl+C 复制本次明细"
        } else {
            "F 筛选未完成项    ·    Ctrl+C 复制明细"
        });
        let sub = format!("{}\n目标  {}\n{}", r.summary, r.destination.display(), note);
        dialog.open_report(
            &title,
            &sub,
            rows,
            self.capacity.min(r.sources.len().max(1)),
            page > 0,
            page + 1 < total,
        );
        if !r.incomplete.is_empty() {
            dialog.report_filter(filtered, r.incomplete.len());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn device_footer_excludes_confirmation_and_rejects_stale_clicks() {
        let mut slot = DeviceSlot::default();
        let task = slot.begin(8, true).unwrap();
        let id = task.id;
        assert!(!slot.changed() && !slot.cancel_id(id));
        task.submit();
        assert!(slot.changed() && !slot.changed());
        task.dispatch();
        assert!(task.progress().contains("准备 8 项"));
        task.current.store(3, Ordering::Release);
        assert!(slot.changed() && task.progress().contains("第 3/8 项"));
        assert!(task.footer(true).contains("3/8"));
        drop(task);
        let second = slot.begin(8, false).unwrap();
        second.submit();
        assert!(!slot.cancel_id(id) && !second.cancelled());
        assert!(slot.cancel_id(second.id) && second.cancelled());
    }
    #[test]
    fn device_cancel_holds_slot_until_worker_returns() {
        let mut slot = DeviceSlot::default();
        assert!(slot.begin(0, false).is_none());
        let first = slot.begin(3, false).unwrap();
        first.checked();
        assert!(first.progress().contains("1/3"));
        first.dispatch();
        assert!(first.progress().contains("取消设备复制"));
        first.stop();
        assert!(first.progress().contains("正在取消"));
        assert!(slot.begin(1, true).is_none());
        drop(first);
        let second = slot.begin(1, true).unwrap();
        assert!(!second.cancelled() && second.progress().contains("设备删除"));
        drop(slot);
        assert!(second.cancelled());
    }
    #[test]
    fn interrupted_worker_keeps_receipts_and_only_marks_inflight_unknown() {
        let receipts = Receipts::default();
        let io = receipts.clone();
        let worker = std::thread::spawn(move || {
            io.record(|| ((), Outcome::Complete));
            io.record(|| ((), Outcome::Skipped));
            io.record::<()>(|| panic!("interrupted"));
        });
        assert!(worker.join().is_err());
        let r = Report::new(
            2,
            "复制",
            "共享".into(),
            Arc::new(vec!["一".into(), "二".into(), "三".into(), "四".into()]),
            receipts.finish(),
            Some("传输中断".into()),
        );
        assert_eq!(r.outcome(0), Outcome::Complete);
        assert_eq!(r.outcome(1), Outcome::Skipped);
        assert_eq!(r.outcome(2), Outcome::Unknown);
        assert_eq!(r.outcome(3), Outcome::Pending);
        assert!(r.export(true).contains("未确认\t三\t传输中断"));
        assert!(!r.export(true).contains("已完成\t一"));
    }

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
    fn reselect_uses_frozen_unfinished_device_keys_across_pages() {
        let mut history = History::default();
        let keys: Vec<_> = (0..9).map(|n| PathBuf::from(format!("shell:Devices/{n}"))).collect();
        let report = Arc::try_unwrap(sample(1)).ok().unwrap().with_source_keys(keys.clone());
        history.push(Arc::new(report));
        history.open(300.);
        assert!(history.unfinished_sources().is_empty());
        let mut dialog = LumaDialog::default();
        history.toggle_filter(&mut dialog);
        history.show(&mut dialog, 1);
        history.push(sample(2));
        let wanted = history.unfinished_sources();
        assert_eq!(wanted.len(), 8);
        assert!(!wanted.contains(keys[0].as_path()));
        assert!(wanted.contains(keys[8].as_path()));
        history.close();
        assert!(history.unfinished_sources().is_empty());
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
    fn filtered_pages_copy_only_incomplete_items_from_the_current_job() {
        let mut h = History::default();
        h.push(sample(6));
        h.push(sample(7));
        h.open(380.);
        let mut d = LumaDialog::default();
        h.show(&mut d, 1);
        let original = d.title.clone();
        assert!(d.message.contains("出错"));
        h.toggle_filter(&mut d);
        assert_eq!(d.report_filtered(), Some(true));
        assert!(d.title.ends_with("1 / 3"));
        h.show(&mut d, 99);
        assert!(d.title.ends_with("3 / 3"));
        assert_eq!(h.current().0.id, 7);
        let filtered = h.text();
        assert!(!filtered.contains("dir/0.txt"));
        assert!(filtered.contains("dir/1.txt") && filtered.contains("dir/8.txt"));
        assert_eq!(filtered.matches(".txt").count(), 8);
        h.toggle_filter(&mut d);
        assert_eq!(d.title, original);
        assert!(h.text().contains("dir/0.txt"));
        h.show(&mut d, 2);
        assert_eq!(h.current().0.id, 6);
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

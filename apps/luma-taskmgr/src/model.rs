use luma_ui::{
    ListCellTone as Tone, ListRowIcon, LumaListCell as Cell, LumaListColumn as Column,
    LumaListRow as Row, LumaListView, LumaSparkline, Rgba,
};
use std::{cmp::Ordering, path::PathBuf};

pub const MIB: f64 = 1048576.0;
pub const GIB: f64 = 1073741824.0;

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Key {
    pub pid: u32,
    pub born: u64,
}

/// 进程命令行采集状态，解析失败（含权限不足）统一标记为不可用。
#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub enum CmdLine {
    #[default]
    Pending,
    Available(String),
    Unavailable,
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ProcessGroup {
    App,
    #[default]
    Background,
    Windows,
}

impl ProcessGroup {
    pub fn label(self) -> &'static str {
        match self {
            Self::App => "应用",
            Self::Background => "后台进程",
            Self::Windows => "Windows 进程",
        }
    }
}

#[derive(Default, Debug, Clone)]
pub struct Task {
    pub key: Key,
    pub name: String,
    pub parent: u32,
    pub threads: u32,
    pub path: Option<PathBuf>,
    pub cmdline: CmdLine,
    pub cpu: Option<f64>,
    pub ram: Option<u64>,
    pub commit_bytes: Option<u64>,
    pub read: Option<f64>,
    pub write: Option<f64>,
    pub handles: Option<u32>,
    pub allowed: bool,
    pub user: String,
    pub session_id: u32,
    pub priority: u32,
    pub efficiency_mode: bool,
    pub suspended: bool,
    pub cpu_total_secs: f64,
    pub io_total_bytes: u64,
    pub gpu_pct: Option<f32>,
    pub gpu_engine: String,
    pub gpu_dedicated_bytes: Option<u64>,
    pub gpu_shared_bytes: Option<u64>,
    pub cpu_avg: Option<f64>,
    pub cycles: Option<u64>,
    pub peak_ram: Option<u64>,
    pub ram_delta: Option<i64>,
    pub page_faults: Option<u64>,
    pub page_faults_delta: Option<i64>,
    pub paged_pool: Option<u64>,
    pub nonpaged_pool: Option<u64>,
    pub io_read_ops: Option<u64>,
    pub io_write_ops: Option<u64>,
    pub io_other_ops: Option<u64>,
    pub io_read_bytes: Option<u64>,
    pub io_write_bytes: Option<u64>,
    pub io_other_bytes: Option<u64>,
    pub user_objects: Option<u32>,
    pub gdi_objects: Option<u32>,
    pub base_priority: i32,
    pub io_priority: Option<u32>,
    pub mem_priority: Option<u32>,
    pub platform_bits: Option<u8>,
    pub elevated: Option<bool>,
    pub uac_virtualized: Option<bool>,
    pub integrity_level: Option<u8>,
    pub protected: Option<bool>,
    pub group: ProcessGroup,
}

#[derive(Default, Debug, Clone)]
pub struct DiskTelemetry {
    pub disk_number: u32,
    pub name: String,
    pub model: String,
    #[allow(dead_code)]
    pub label: String,
    #[allow(dead_code)]
    pub fs: String,
    pub total_bytes: u64,
    pub free_bytes: u64,
    pub read_bps: f64,
    pub write_bps: f64,
    pub active_pct: f64,
    pub avg_response_ms: f64,
    pub is_system_disk: bool,
    pub has_pagefile: bool,
    pub media_type: String,
}

#[derive(Default, Debug, Clone)]
pub struct NetTelemetry {
    pub name: String,
    pub description: String,
    pub conn_type: String,
    pub link_mbps: u64,
    pub rx_bps: f64,
    pub tx_bps: f64,
    pub connected: bool,
    pub ipv4: String,
    pub ipv6: String,
}

#[derive(Default, Debug, Clone)]
pub struct GpuTelemetry {
    pub name: String,
    pub vram_dedicated_mb: u64,
    pub vram_shared_mb: u64,
    pub luid: u64,
    pub integrated: Option<bool>,
    pub possible_alias: bool,
    pub dedicated_bytes: Option<u64>,
    pub shared_bytes: Option<u64>,
    pub util_pct: Option<f32>,
    pub engines: [Option<f32>; 7],
    pub temp_c: Option<u32>,
    pub driver_version: String,
    pub driver_date: String,
}

pub fn gpu_percent(value: Option<f32>) -> String {
    match value {
        Some(v) if v > 0. && v < 0.1 => "<0.1%".into(),
        Some(v) if v > 0. && v < 1. => format!("{v:.1}%"),
        Some(v) => format!("{v:.0}%"),
        None => "—".into(),
    }
}

pub fn gpu_memory(bytes: Option<u64>, total_mb: u64) -> String {
    let used = match bytes {
        None => "—".to_string(),
        Some(b) if b > 0 && b < 1024 * 1024 => "<1".into(),
        Some(b) => format!("{:.0}", b as f64 / 1048576.),
    };
    if total_mb == 0 && bytes.is_none() {
        return "—".to_string();
    }
    if total_mb < 1024 || bytes.is_some_and(|v| v < 512 * 1024 * 1024) {
        return format!("{used}/{total_mb} MB");
    }
    let used = bytes.map(|v| format!("{:.2}", v as f64 / 1073741824.)).unwrap_or_else(|| "—".into());
    format!("{used}/{:.1} GB", total_mb as f64 / 1024.)
}

impl PerfTelemetry {
    pub fn busiest_gpu(&self) -> Option<f32> {
        self.gpus.iter().filter_map(|g| g.util_pct).reduce(f32::max)
    }
}

#[derive(Default, Debug, Clone)]
pub struct PerfTelemetry {
    pub cpu_name: String,
    pub base_ghz: f32,
    pub physical_cores: u32,
    pub sockets: u32,
    pub virtualization: bool,
    pub l1_kb: u32,
    pub l2_kb: u32,
    pub l3_kb: u32,
    pub per_core_cpu: Vec<f32>,
    pub commit_total: u64,
    pub commit_limit: u64,
    pub paged_pool: u64,
    pub nonpaged_pool: u64,
    pub kernel_total: u64,
    pub cached_bytes: u64,
    pub hardware_reserved_bytes: u64,
    pub disks: Vec<DiskTelemetry>,
    pub nets: Vec<NetTelemetry>,
    pub gpus: Vec<GpuTelemetry>,
}

#[derive(Default)]
pub struct Sample {
    pub tasks: Vec<Task>,
    pub cpu: Option<f64>,
    pub memory: Option<(u64, u64)>,
    pub cores: u32,
    pub uptime: u64,
    pub perf: PerfTelemetry,
}

#[derive(Default, Clone, Copy)]
pub struct Counters {
    pub time: u64,
    pub io: Option<(u64, u64)>,
}

pub fn rates(
    task: &mut Task,
    current: Counters,
    previous: Option<Counters>,
    seconds: f64,
    cores: u32,
) {
    let Some(prev) = previous else { return };
    if !(seconds.is_finite() && seconds > 0.0) || cores == 0 || task.key.born == 0 {
        return;
    }
    task.cpu = current
        .time
        .checked_sub(prev.time)
        .map(|ticks| (ticks as f64 / (100_000.0 * seconds * cores as f64)).min(100.0));
    if let (Some((r, w)), Some((r0, w0))) = (current.io, prev.io) {
        task.read = r.checked_sub(r0).map(|d| d as f64 / seconds);
        task.write = w.checked_sub(w0).map(|d| d as f64 / seconds);
    }
}

pub fn system_load(prev: (u64, u64), now: (u64, u64)) -> Option<f64> {
    let total = now.1.checked_sub(prev.1)?;
    let busy = total.checked_sub(now.0.checked_sub(prev.0)?)?;
    (total > 0).then(|| busy as f64 * 100.0 / total as f64)
}

pub fn percent(n: Option<f64>) -> String {
    n.map_or_else(|| "—".into(), |x| format!("{x:.1}%"))
}

pub fn size(n: Option<u64>) -> String {
    n.map_or_else(|| "—".into(), |x| format!("{:.1} MiB", x as f64 / MIB))
}

pub fn size_gb(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / GIB)
}

pub fn speed(n: Option<f64>) -> String {
    match n {
        None => "—".into(),
        Some(x) if x >= MIB => format!("{:.1} MiB/s", x / MIB),
        Some(x) if x >= 1024. => format!("{:.1} KiB/s", x / 1024.),
        Some(x) => format!("{x:.0} B/s"),
    }
}

pub fn net_speed(bps: f64) -> String {
    let mbps = (bps * 8.0) / 1_000_000.0;
    if mbps >= 1.0 {
        format!("{mbps:.1} Mbps")
    } else {
        let kbps = (bps * 8.0) / 1_000.0;
        format!("{kbps:.0} Kbps")
    }
}

pub fn priority_label(p: u32) -> &'static str {
    match p {
        0x0000_0100 => "实时",
        0x0000_0080 => "高",
        0x0000_8000 => "高于正常",
        0x0000_0020 => "正常",
        0x0000_4000 => "低于正常",
        0x0000_0040 => "低",
        _ => "正常",
    }
}

pub fn power_label(cpu: Option<f64>, io: f64) -> (&'static str, Tone) {
    let score = cpu.unwrap_or(0.0) + (io / MIB) * 0.4;
    if score >= 35.0 {
        ("非常高", Tone::Danger)
    } else if score >= 12.0 {
        ("高", Tone::Warning)
    } else if score >= 3.0 {
        ("中", Tone::Accent)
    } else if score >= 0.3 {
        ("低", Tone::Secondary)
    } else {
        ("极低", Tone::Muted)
    }
}

impl Task {
    /// 命令行显示文本：完整保留引号与参数，不可读时明确标记。
    pub fn cmdline_display(&self) -> String {
        match &self.cmdline {
            CmdLine::Available(s) if !s.trim().is_empty() => s.clone(),
            CmdLine::Available(_) | CmdLine::Pending => "—".into(),
            CmdLine::Unavailable => "不可用".into(),
        }
    }

    pub fn cmdline_sort_key(&self) -> String {
        self.cmdline_display().to_lowercase()
    }

    pub fn info(&self) -> String {
        format!(
            "{}\r\nPID {}\t父 PID {}\t线程 {}\t句柄 {}\r\nCPU {}\t工作集 {}\t读取 {}\t写入 {}\r\n{}\r\n命令行: {}",
            self.name,
            self.key.pid,
            self.parent,
            self.threads,
            self.handles.map_or_else(|| "—".into(), |n| n.to_string()),
            percent(self.cpu),
            size(self.ram),
            speed(self.read),
            speed(self.write),
            self.path
                .as_deref()
                .map_or_else(|| "路径不可用".into(), |p| p.display().to_string()),
            self.cmdline_display()
        )
    }

    pub fn matches(&self, q: &str) -> bool {
        q.is_empty()
            || self.name.to_lowercase().contains(q)
            || self.key.pid.to_string().contains(q)
            || self.user.to_lowercase().contains(q)
            || self
                .path
                .as_ref()
                .is_some_and(|p| p.to_string_lossy().to_lowercase().contains(q))
            || match &self.cmdline {
                CmdLine::Available(s) => s.to_lowercase().contains(q),
                _ => false,
            }
    }

    pub fn row_with_mode(&self, total_ram: u64, show_percent: bool) -> Row {
        let icon = if self.efficiency_mode {
            ListRowIcon::Leaf
        } else if self.allowed {
            ListRowIcon::App
        } else {
            ListRowIcon::Service
        };
        let cell = |s: String| {
            if s == "—" {
                Cell::text(s).with_tone(Tone::Muted)
            } else {
                Cell::text(s)
            }
        };
        let cpu_tone = match self.cpu {
            Some(x) if x >= 50. => Tone::Danger,
            Some(x) if x >= 10. => Tone::Warning,
            Some(x) if x >= 1. => Tone::Accent,
            Some(_) => Tone::Normal,
            None => Tone::Muted,
        };
        let io_rate = self.read.unwrap_or(0.0) + self.write.unwrap_or(0.0);
        let (pwr, pwr_tone) = power_label(self.cpu, io_rate);
        let status_txt = if self.suspended {
            "已挂起"
        } else if self.efficiency_mode {
            "效率模式"
        } else {
            "正在运行"
        };
        let status_tone = if self.suspended {
            Tone::Warning
        } else if self.efficiency_mode {
            Tone::Success
        } else {
            Tone::Secondary
        };
        let mem_txt = if show_percent && total_ram > 0 {
            self.ram
                .map(|r| format!("{:.1}%", r as f64 * 100.0 / total_ram as f64))
                .unwrap_or_else(|| "—".into())
        } else {
            size(self.ram)
        };
        let disk_txt = if self.read.is_some() || self.write.is_some() {
            speed(Some(io_rate))
        } else {
            "—".into()
        };
        let cmd_cell = match &self.cmdline {
            CmdLine::Available(s) if !s.trim().is_empty() => Cell::text(s).with_tone(Tone::Secondary),
            CmdLine::Unavailable => Cell::text("不可用").with_tone(Tone::Muted),
            _ => Cell::text("—").with_tone(Tone::Muted),
        };
        let publisher_txt = if self.group == ProcessGroup::Windows {
            "Microsoft Windows"
        } else {
            "—"
        };
        let mut row = Row::new(
            format!("{}-{}", self.key.pid, self.key.born),
            vec![
                Cell::text(&self.name),
                Cell::text(self.group.label()).with_tone(Tone::Secondary),
                Cell::text(status_txt).with_tone(status_tone),
                Cell::text(publisher_txt).with_tone(Tone::Muted),
                Cell::text(self.key.pid.to_string()).with_tone(Tone::Secondary),
                Cell::text(&self.name).with_tone(Tone::Secondary),
                cmd_cell,
                Cell::text(percent(self.cpu)).with_tone(cpu_tone),
                cell(mem_txt),
                cell(disk_txt),
                Cell::text("0 Mbps").with_tone(Tone::Muted),
                match self.gpu_pct {
                    Some(g) if g >= 25.0 => Cell::text(format!("{g:.1}%")).with_tone(Tone::Warning),
                    Some(g) if g >= 1.0 => Cell::text(format!("{g:.1}%")).with_tone(Tone::Accent),
                    Some(g) => Cell::text(format!("{g:.1}%")).with_tone(Tone::Secondary),
                    None => Cell::text("—").with_tone(Tone::Muted),
                },
                if self.gpu_engine.is_empty() {
                    Cell::text("—").with_tone(Tone::Muted)
                } else {
                    Cell::text(&self.gpu_engine).with_tone(Tone::Secondary)
                },
                Cell::text(pwr).with_tone(pwr_tone),
                Cell::text(pwr).with_tone(Tone::Muted),
            ],
        )
        .with_icon(icon)
        .with_icon_path_opt(self.path.as_ref().map(|p| p.to_string_lossy().into_owned()));
        if self.suspended {
            row = row.with_badge("已挂起", Tone::Warning);
        } else if self.efficiency_mode {
            row = row.with_badge("效率模式", Tone::Success);
        }
        row
    }
}

impl Sample {
    pub fn memory_pct(&self) -> Option<f64> {
        self.memory
            .filter(|&(_, all)| all > 0)
            .map(|(used, all)| used as f64 * 100. / all as f64)
    }

    pub fn io(&self) -> Option<(f64, f64)> {
        self.tasks
            .iter()
            .filter_map(|p| Some((p.read?, p.write?)))
            .reduce(|(a, b), (c, d)| (a + c, b + d))
    }
}

pub struct Table {
    pub tree: crate::tree::Tree,
    pub data: Sample,
    pub list: LumaListView,
    pub order: Vec<usize>,
    pub selected: Option<Key>,
    pub show_percent_values: bool,
}

impl Default for Table {
    fn default() -> Self {
        // 对齐 Win10/11 任务管理器全部 15 个进程列（默认展示常用列，表头右键可自由切换全部列与资源值格式）
        let cols: [(&str, &str, f32, f32, bool, bool); 15] = [
            ("name", "名称", 24., 130., true, false),
            ("type", "类型", 9., 68., false, false),
            ("status", "状态", 9., 66., true, false),
            ("publisher", "发布者", 12., 84., false, false),
            ("pid", "PID", 7., 52., true, true),
            ("proc_name", "进程名称", 13., 92., false, false),
            ("cmdline", "命令行", 20., 120., false, false),
            ("cpu", "CPU", 9., 60., true, true),
            ("mem", "内存", 11., 76., true, true),
            ("disk", "磁盘", 11., 102., true, true),
            ("net", "网络", 9., 104., true, true),
            ("gpu", "GPU", 8., 56., true, true),
            ("gpu_engine", "GPU 引擎", 10., 76., false, false),
            ("power", "电源使用情况", 10., 124., true, false),
            ("power_trend", "电源使用情况趋势", 11., 138., false, false),
        ];
        let mut list = LumaListView::new(
            cols.into_iter()
                .map(|(id, title, w, min_w, vis, right)| {
                    let mut c = Column::new(id, title, w)
                        .with_min_width(min_w)
                        .with_visible(vis);
                    if right {
                        c = c.right_aligned();
                    }
                    c
                })
                .collect(),
            vec![],
        );
        list.sort_col_idx = Some(7); // CPU 降序
        list.sort_asc = false;
        Self {
            tree: Default::default(),
            data: Sample::default(),
            list,
            order: vec![],
            selected: None,
            show_percent_values: false,
        }
    }
}

fn cmp<T: PartialOrd>(a: Option<T>, b: Option<T>, asc: bool) -> Ordering {
    match (a, b) {
        (Some(a), Some(b)) => if asc {
            a.partial_cmp(&b)
        } else {
            b.partial_cmp(&a)
        }
        .unwrap_or(Ordering::Equal),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        _ => Ordering::Equal,
    }
}

impl Table {
    pub fn refresh(&mut self, query: &str) {
        let q = query.trim().to_lowercase();
        let tasks = &self.data.tasks;
        self.order = (0..tasks.len()).collect();
        let asc = self.list.sort_asc;
        let col = self.list.sort_col_idx.unwrap_or(0);
        self.order.sort_unstable_by(|&i, &j| {
            let (a, b) = (&tasks[i], &tasks[j]);
            let io_a = a.read.or(a.write).map(|_| a.read.unwrap_or(0.0) + a.write.unwrap_or(0.0));
            let io_b = b.read.or(b.write).map(|_| b.read.unwrap_or(0.0) + b.write.unwrap_or(0.0));
            match col {
                0 | 5 => cmp(Some(&a.name), Some(&b.name), asc),
                1 => cmp(Some(a.group), Some(b.group), asc),
                2 => cmp(Some(a.efficiency_mode), Some(b.efficiency_mode), asc),
                4 => cmp(Some(a.key.pid), Some(b.key.pid), asc),
                6 => cmp(Some(a.cmdline_sort_key()), Some(b.cmdline_sort_key()), asc),
                7 => cmp(a.cpu, b.cpu, asc),
                8 => cmp(a.ram, b.ram, asc),
                9 => cmp(io_a, io_b, asc),
                11 => cmp(a.gpu_pct, b.gpu_pct, asc),
                12 => cmp(Some(&a.gpu_engine), Some(&b.gpu_engine), asc),
                _ => cmp(a.cpu, b.cpu, asc),
            }
            .then(a.key.pid.cmp(&b.key.pid))
        });
        self.tree.arrange(tasks, &mut self.order, &q);
        let total_ram = self.data.memory.map(|(_, all)| all).unwrap_or(0);
        let show_pct = self.show_percent_values;
        self.list.rows = self
            .order
            .iter()
            .map(|&i| {
                let mut row = tasks[i].row_with_mode(total_ram, show_pct);
                if self.tree.active {
                    let depth = self.tree.depth[i].min(4) as u8;
                    let has_children = !self.tree.children[i].is_empty();
                    let expanded = if has_children {
                        Some(!self.tree.closed.contains(&tasks[i].key))
                    } else {
                        None
                    };
                    row = row.with_indent(depth).with_expand_state(expanded);
                }
                row
            })
            .collect();
        self.select(self.selected);
    }

    pub fn sort(&mut self, col: usize, q: &str) {
        self.list.sort_asc = if Some(col) == self.list.sort_col_idx {
            !self.list.sort_asc
        } else {
            col <= 6
        };
        self.list.sort_col_idx = Some(col);
        self.list.scroll.jump_to(0.);
        self.refresh(q);
    }

    pub fn index(&self, key: Key) -> Option<usize> {
        self.order
            .iter()
            .position(|&i| self.data.tasks[i].key == key)
    }

    pub fn at(&self, n: usize) -> Option<&Task> {
        self.order.get(n).map(|&i| &self.data.tasks[i])
    }

    pub fn current(&self) -> Option<&Task> {
        self.at(self.index(self.selected?)?)
    }

    pub fn select(&mut self, key: Option<Key>) {
        self.list.selected_ids.clear();
        self.selected = key.filter(|&k| self.index(k).is_some());
        if let Some(i) = self.selected.and_then(|k| self.index(k)) {
            self.list.select_row(i, false)
        }
    }
}

pub struct History(pub [LumaSparkline; 5]);
impl Default for History {
    fn default() -> Self {
        Self([
            LumaSparkline::new("CPU", "%", 60, 0., 100.),
            LumaSparkline::new("物理内存", "%", 60, 0., 100.)
                .with_accent(Rgba::from_u8(157, 117, 245, 255)),
            LumaSparkline::new("进程 I/O", "MiB/s", 60, 0., 1.)
                .with_accent(Rgba::from_u8(21, 181, 146, 255)),
            LumaSparkline::new("进程读取", "MiB/s", 60, 0., 1.)
                .with_accent(Rgba::from_u8(21, 181, 146, 255)),
            LumaSparkline::new("进程写入", "MiB/s", 60, 0., 1.)
                .with_accent(Rgba::from_u8(227, 147, 52, 255)),
        ])
    }
}

impl History {
    pub fn push(&mut self, s: &Sample) {
        let io = s.io();
        let values = [
            s.cpu,
            s.memory_pct(),
            io.map(|(r, w)| (r + w) / MIB),
            io.map(|v| v.0 / MIB),
            io.map(|v| v.1 / MIB),
        ];
        for (i, (chart, value)) in self.0.iter_mut().zip(values).enumerate() {
            let Some(v) = value else { continue };
            if i >= 2 {
                chart.max_val = chart.max_val.max(v as f32)
            }
            chart.push_sample(v as f32);
            if i >= 2 {
                chart.max_val = (chart.peak() * 1.12).max(1.)
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskmgrPage {
    Processes,
    Performance,
    AppHistory,
    Startup,
    Users,
    Details,
    Services,
    Settings,
}

impl TaskmgrPage {
    pub const ALL: [Self; 8] = [
        Self::Processes,
        Self::Performance,
        Self::AppHistory,
        Self::Startup,
        Self::Users,
        Self::Details,
        Self::Services,
        Self::Settings,
    ];

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|&p| p == self).unwrap_or(0)
    }

    #[allow(dead_code)]
    pub fn title(self) -> &'static str {
        match self {
            Self::Processes => "进程",
            Self::Performance => "性能",
            Self::AppHistory => "应用历史记录",
            Self::Startup => "启动应用",
            Self::Users => "用户",
            Self::Details => "详细信息",
            Self::Services => "服务",
            Self::Settings => "设置",
        }
    }
}

#[derive(Debug, Clone)]
pub struct StartupEntry {
    pub name: String,
    pub command: String,
    pub publisher: String,
    pub enabled: bool,
    pub impact: String,
    pub source_scope: String, // "HKCU" | "HKLM" | "Folder"
    pub reg_value_name: String,
}

#[derive(Debug, Clone)]
pub struct UserSessionEntry {
    pub session_id: u32,
    pub user: String,
    pub state: String,
    #[allow(dead_code)]
    pub client_name: String,
    pub proc_count: usize,
    pub cpu_pct: f64,
    pub ram_bytes: u64,
    pub io_bps: f64,
}

#[derive(Debug, Clone)]
pub struct ServiceEntry {
    pub name: String,
    pub display_name: String,
    pub pid: u32,
    pub status: String,
    pub running: bool,
    pub start_type: String,
    pub group: String,
}

#[derive(Debug, Clone)]
pub struct AppHistoryEntry {
    pub name: String,
    pub path: Option<String>,
    pub cpu_secs: f64,
    pub io_bytes: u64,
    pub metered_bytes: u64,
    pub tile_updates: u32,
}

#[derive(Debug, Clone)]
pub struct TaskmgrSettings {
    pub follow_theme: bool,
    pub dark: bool,
    pub interval_ms: u32,
    pub paused: bool,
    pub always_on_top: bool,
    pub hide_when_minimized: bool,
    pub default_page: usize,
    pub group_by_type: bool,
    pub motion_mode: usize, // 0=减弱, 1=标准, 2=流畅
}

impl Default for TaskmgrSettings {
    fn default() -> Self {
        Self {
            follow_theme: true,
            dark: true,
            interval_ms: 1000,
            paused: false,
            always_on_top: false,
            hide_when_minimized: false,
            default_page: 0,
            group_by_type: true,
            motion_mode: 2,
        }
    }
}


pub fn format_cpu_time(secs: f64) -> String {
    if !secs.is_finite() || secs < 0.0 {
        return "—".into();
    }
    let total = secs as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    format!("{h}:{m:02}:{s:02}")
}

pub fn format_signed_bytes(delta: Option<i64>) -> String {
    match delta {
        None => "—".into(),
        Some(0) => "0 KB".into(),
        Some(v) => {
            let sign = if v > 0 { "+" } else { "-" };
            let abs = v.unsigned_abs();
            if abs >= 1024 * 1024 {
                format!("{sign}{:.1} MB", abs as f64 / MIB)
            } else {
                format!("{sign}{} KB", (abs + 512) / 1024)
            }
        }
    }
}

pub fn format_signed_i64(delta: Option<i64>) -> String {
    match delta {
        None => "—".into(),
        Some(0) => "0".into(),
        Some(v) if v > 0 => format!("+{v}"),
        Some(v) => v.to_string(),
    }
}

pub fn format_cycles(c: Option<u64>) -> String {
    match c {
        None => "—".into(),
        Some(v) if v >= 1_000_000_000 => format!("{:.2} G", v as f64 / 1e9),
        Some(v) if v >= 1_000_000 => format!("{:.1} M", v as f64 / 1e6),
        Some(v) if v >= 1_000 => format!("{:.1} K", v as f64 / 1e3),
        Some(v) => v.to_string(),
    }
}

pub fn io_priority_label(v: Option<u32>) -> &'static str {
    match v {
        Some(0) => "极低",
        Some(1) => "低",
        Some(2) => "正常",
        Some(3) => "高",
        Some(4) => "关键",
        _ => "—",
    }
}

pub fn integrity_label(v: Option<u8>) -> &'static str {
    match v {
        Some(0) => "不受信任",
        Some(1) => "低",
        Some(2) => "中",
        Some(3) => "高",
        Some(4) => "系统",
        _ => "—",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn task(pid: u32, born: u64) -> Task {
        Task {
            key: Key { pid, born },
            name: format!("用户{pid}.exe"),
            ..Task::default()
        }
    }
    #[test]
    fn selection_is_bound_to_start_time() {
        let mut t = Table::default();
        t.data.tasks = vec![task(4, 1), task(41, 2)];
        t.refresh("");
        let old = t.at(1).unwrap().key;
        t.select(Some(old));
        t.sort(1, "");
        t.sort(1, "");
        assert_eq!(t.current().unwrap().key, old);
        t.data.tasks[1].key.born += 1;
        t.refresh("");
        assert!(t.selected.is_none() && t.list.selected_ids.is_empty());
    }
    #[test]
    fn filtering_hides_actions_and_supports_paths() {
        let mut t = Table::default();
        let mut a = task(99, 1);
        a.path = Some(PathBuf::from(r"D:\玩具\A.EXE"));
        t.data.tasks = vec![a, task(50, 2)];
        t.refresh("玩具\\a");
        t.select(Some(t.at(0).unwrap().key));
        t.refresh("用户50.EXE");
        assert!(t.current().is_none());
        assert_eq!(t.order, vec![1]);
        t.refresh("99");
        assert_eq!(t.order, vec![0]);
    }
    #[test]
    fn missing_rates_are_always_last() {
        let mut t = Table::default();
        t.data.tasks = vec![task(1, 3), task(2, 4), task(3, 5)];
        t.data.tasks[1].cpu = Some(9.);
        t.data.tasks[2].cpu = Some(20.);
        t.refresh("");
        assert_eq!(t.order, vec![2, 1, 0]);
        t.sort(7, "");
        assert_eq!(t.order, vec![1, 2, 0]);
    }
    #[test]
    fn normalize_cpu_and_ignore_rolled_back_counters() {
        let mut p = task(1, 1);
        rates(
            &mut p,
            Counters {
                time: 20_000_000,
                io: Some((40, 4)),
            },
            Some(Counters {
                time: 0,
                io: Some((10, 6)),
            }),
            2.,
            4,
        );
        assert_eq!((p.cpu, p.read, p.write), (Some(25.), Some(15.), None));
        assert_eq!(system_load((40, 100), (65, 200)), Some(75.));
        assert_eq!(system_load((40, 100), (35, 200)), None);
        assert_eq!(system_load((40, 100), (40, 100)), None);
    }
    #[test]
    fn history_tracks_real_peaks_and_expires() {
        let mut h = History::default();
        let mut s = Sample::default();
        h.push(&s);
        assert!(h.0[2].samples.is_empty());
        let mut p = task(1, 1);
        p.read = Some(980. * MIB);
        p.write = Some(20. * MIB);
        s.tasks.push(p);
        h.push(&s);
        assert_eq!(h.0[2].peak(), 1000.);
        s.tasks[0].read = Some(0.);
        for _ in 0..60 {
            h.push(&s)
        }
        assert_eq!(h.0[2].peak(), 20.);
        assert_eq!(h.0[2].samples.len(), 60);
    }
}

#[test]
fn cmdline_column_displays_full_command_line_and_sorts_as_shown() {
    let task = |pid: u32, born: u64| Task {
        key: Key { pid, born },
        name: "LumaCmdAlpha.exe".into(),
        ..Task::default()
    };
    let mut zeta = task(10, 1);
    zeta.cmdline = CmdLine::Available(r#"C:\样例\工具.exe --who zeta "两 个""#.into());
    let mut alpha = task(20, 1);
    alpha.cmdline = CmdLine::Available(r#"C:\样例\工具.exe --who alpha "两 个""#.into());
    let mut denied = task(30, 1);
    denied.cmdline = CmdLine::Unavailable;
    let mut t = Table::default();
    t.data.tasks = vec![zeta, alpha, denied];
    t.list.sort_col_idx = Some(6);
    t.list.sort_asc = true;
    t.refresh("");
    let shown: Vec<&str> = t.list.rows.iter().map(|r| r.cells[6].text.as_str()).collect();
    assert_eq!(
        shown,
        vec![
            r#"C:\样例\工具.exe --who alpha "两 个""#,
            r#"C:\样例\工具.exe --who zeta "两 个""#,
            "不可用",
        ]
    );
    assert_eq!(t.data.tasks[0].cmdline_display(), r#"C:\样例\工具.exe --who zeta "两 个""#);
    assert!(t.data.tasks[0].matches("--who"));
    assert!(t.data.tasks[2].info().contains("命令行: 不可用"));
    t.list.sort_asc = false;
    t.refresh("");
    assert_eq!(t.list.rows[0].cells[6].text, "不可用");
    assert_eq!(t.list.rows[1].cells[6].text, r#"C:\样例\工具.exe --who zeta "两 个""#);
}

#[test]
fn gpu_summary_distinguishes_missing_idle_and_small_allocations() {
    let mut perf = PerfTelemetry::default();
    assert_eq!(gpu_percent(perf.busiest_gpu()), "—");
    perf.gpus.push(GpuTelemetry { util_pct: Some(0.), ..Default::default() });
    assert_eq!(gpu_percent(perf.busiest_gpu()), "0%");
    perf.gpus.push(GpuTelemetry { util_pct: Some(0.02), ..Default::default() });
    assert_eq!(gpu_percent(perf.busiest_gpu()), "<0.1%");
    assert_eq!(gpu_memory(Some(4 * 1048576), 128), "4/128 MB");
    assert_eq!(gpu_memory(None, 128), "—/128 MB");
    assert_eq!(gpu_memory(Some(0), 128), "0/128 MB");
}

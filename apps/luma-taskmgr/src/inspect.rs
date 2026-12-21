use crate::{
    model::{Key, MIB, Task, percent, priority_label, size, speed},
    sample::{self, Details},
    view::{Action, View},
};
use luma_ui::{
    ButtonTone, ListCellTone, ListRowIcon, ListViewHitKind, LumaCanvas, LumaKeyValueGrid,
    LumaKeyValueItem, LumaListCell, LumaListColumn, LumaListRow, LumaListView, LumaPalette,
    LumaSparkline, LumaTabBar, RectF as R, Rgba, TabBarHitKind, TabIconKind, TextFieldState,
    TextStyle as Font,
};
use std::sync::mpsc::{self, Receiver, Sender};
use windows::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    UI::WindowsAndMessaging::PostMessageW,
};

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Tab {
    Summary,
    Threads,
    Modules,
    Children,
    Services,
}

impl Tab {
    pub const TABS: [Self; 5] = [
        Self::Summary,
        Self::Threads,
        Self::Modules,
        Self::Children,
        Self::Services,
    ];
    pub fn query(self) -> bool {
        matches!(self, Self::Threads | Self::Modules | Self::Services)
    }
    pub fn index(self) -> usize {
        Self::TABS.iter().position(|&t| t == self).unwrap_or(0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Request {
    key: Key,
    tab: Tab,
    serial: u64,
}

pub struct Reader {
    tx: Sender<Request>,
    rx: Receiver<(Request, Details)>,
    serial: u64,
}

impl Reader {
    pub fn new(h: HWND, msg: u32) -> Option<Self> {
        let (tx, recv) = mpsc::channel::<Request>();
        let (send, rx) = mpsc::channel();
        let raw = h.0 as usize;
        std::thread::Builder::new()
            .name("luma-task-details".into())
            .spawn(move || {
                while let Ok(mut job) = recv.recv() {
                    while let Ok(newer) = recv.try_recv() {
                        job = newer;
                    }
                    let result = sample::details(job.key, job.tab);
                    if send.send((job, result)).is_err() {
                        break;
                    }
                    if unsafe { PostMessageW(Some(HWND(raw as _)), msg, WPARAM(0), LPARAM(0)) }
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .ok()?;
        Some(Self { tx, rx, serial: 0 })
    }

    pub fn request(&mut self, sheet: &mut Sheet) {
        if !sheet.tab.query() || sheet.pending.is_some() || sheet.exited {
            return;
        }
        self.serial = self.serial.wrapping_add(1);
        let job = Request {
            key: sheet.task.key,
            tab: sheet.tab,
            serial: self.serial,
        };
        if self.tx.send(job).is_ok() {
            sheet.pending = Some(job);
        } else {
            sheet.data = Some(Err("正在读取其他快照，按 F5 重试"));
        }
    }

    pub fn receive(&self, sheet: Option<&mut Sheet>) {
        let mut sheet = sheet;
        while let Ok((job, result)) = self.rx.try_recv() {
            if let Some(s) = sheet.as_deref_mut() {
                s.accept(job, result);
            }
        }
    }
}

pub struct Sheet {
    pub task: Task,
    pub tab: Tab,
    pub exited: bool,
    pub start: String,
    data: Option<Details>,
    pending: Option<Request>,
    charts: [LumaSparkline; 3],
    pub tab_bar: LumaTabBar,
    pub detail_list: LumaListView,
    pub filter: TextFieldState,
    filtered: Vec<usize>,
    first: usize,
    maximum: usize,
    visible: usize,
}

fn make_tab_bar() -> LumaTabBar {
    let mut bar = LumaTabBar::default();
    bar.tabs.clear();
    let labels = ["概览", "线程", "模块", "子进程", "服务"];
    for label in labels {
        let idx = bar.add_tab(label, TabIconKind::Code, false);
        if let Some(t) = bar.tabs.get_mut(idx) {
            t.pinned = true;
        }
    }
    bar.active_idx = 0;
    bar
}

fn columns_for_tab(tab: Tab) -> Vec<LumaListColumn> {
    match tab {
        Tab::Threads => vec![
            LumaListColumn::new("tid", "线程 ID", 22.0).with_min_width(72.0),
            LumaListColumn::new("prio", "基本优先级", 24.0).with_min_width(72.0),
            LumaListColumn::new("time", "内核时间 / 用户时间", 54.0).with_min_width(120.0),
        ],
        Tab::Services => vec![
            LumaListColumn::new("svc", "服务名", 32.0).with_min_width(90.0),
            LumaListColumn::new("state", "状态", 18.0).with_min_width(64.0),
            LumaListColumn::new("disp", "显示名称", 50.0).with_min_width(120.0),
        ],
        Tab::Modules => vec![
            LumaListColumn::new("mod", "模块名称", 28.0).with_min_width(90.0),
            LumaListColumn::new("sz", "映像大小", 16.0).with_min_width(64.0),
            LumaListColumn::new("path", "模块路径", 56.0).with_min_width(140.0),
        ],
        _ => vec![
            LumaListColumn::new("name", "子进程", 44.0).with_min_width(100.0),
            LumaListColumn::new("pid", "PID", 18.0).with_min_width(64.0),
            LumaListColumn::new("usage", "CPU / 内存", 38.0).with_min_width(100.0),
        ],
    }
}

impl Sheet {
    pub fn new(task: &Task) -> Self {
        let mut s = Self {
            task: task.clone(),
            tab: Tab::Summary,
            exited: false,
            start: sample::local_start(task.key.born),
            data: None,
            pending: None,
            tab_bar: make_tab_bar(),
            detail_list: LumaListView::new(columns_for_tab(Tab::Threads), Vec::new()),
            filter: TextFieldState::new(100),
            filtered: vec![],
            first: 0,
            maximum: 0,
            visible: 1,
            charts: [
                LumaSparkline::new("CPU", "%", 60, 0., 100.),
                LumaSparkline::new("工作集", "MiB", 60, 0., 1.)
                    .with_accent(Rgba::from_u8(157, 117, 245, 255)),
                LumaSparkline::new("读写", "KiB/s", 60, 0., 1.)
                    .with_accent(Rgba::from_u8(21, 181, 146, 255)),
            ],
        };
        s.update(Some(task));
        s
    }

    pub fn update(&mut self, task: Option<&Task>) {
        if self.exited {
            return;
        }
        let Some(task) = task.filter(|t| t.key == self.task.key) else {
            self.exited = true;
            self.pending = None;
            return;
        };
        self.task = task.clone();
        let values = [
            task.cpu,
            task.ram.map(|b| b as f64 / MIB),
            task.read.zip(task.write).map(|(r, w)| (r + w) / 1024.),
        ];
        for (i, (graph, value)) in self.charts.iter_mut().zip(values).enumerate() {
            let Some(v) = value else { continue };
            graph.max_val = graph.max_val.max(v as f32);
            graph.push_sample(v as f32);
            if i > 0 {
                graph.max_val = (graph.peak() * 1.12).max(1.)
            }
        }
    }

    pub fn switch(&mut self, tab: Tab) {
        if self.tab == tab {
            return;
        }
        self.tab = tab;
        self.tab_bar.select(tab.index());
        self.pending = None;
        self.data = None;
        self.filter.clear();
        self.filter.set_focused(false);
        self.filtered.clear();
        self.first = 0;
        self.maximum = 0;
        self.detail_list.columns = columns_for_tab(tab);
        self.detail_list.rows.clear();
        self.detail_list.scroll.jump_to(0.0);
    }

    pub fn unavailable(&mut self) {
        self.data = Some(Err("明细服务不可用，按 F5 重试"))
    }

    pub fn stop_pending(&mut self) {
        if self.pending.take().is_some() && self.data.is_none() {
            self.data = Some(Err("自动采样已暂停，按 F5 读取快照"))
        }
    }

    fn accept(&mut self, job: Request, result: Details) {
        if self.pending == Some(job) && !self.exited {
            self.pending = None;
            self.data = Some(result);
            self.refilter();
        }
    }

    pub fn refilter(&mut self) {
        self.first = 0;
        self.filtered.clear();
        self.detail_list.rows.clear();
        let query = self.filter.text.trim().to_lowercase();
        if let Some(Ok(rows)) = &self.data {
            for (i, row) in rows.iter().enumerate() {
                if query.is_empty()
                    || row.iter().any(|cell| cell.to_lowercase().contains(&query))
                {
                    self.filtered.push(i);
                    let icon = match self.tab {
                        Tab::Services => ListRowIcon::Service,
                        Tab::Modules => ListRowIcon::Code,
                        _ => ListRowIcon::App,
                    };
                    self.detail_list.rows.push(
                        LumaListRow::new(
                            format!("d-{i}"),
                            vec![
                                LumaListCell::text(&row[0]),
                                LumaListCell::text(&row[1]).with_tone(ListCellTone::Secondary),
                                LumaListCell::text(&row[2]).with_tone(ListCellTone::Secondary),
                            ],
                        )
                        .with_icon(icon),
                    );
                }
            }
        }
        self.detail_list.scroll.jump_to(0.0);
    }

    pub fn scroll(&mut self, delta: i32) {
        self.first = self
            .first
            .saturating_add_signed(delta as isize)
            .min(self.maximum);
        self.detail_list.scroll.scroll_by(delta as f32 * 30.0);
    }

    pub fn page_size(&self) -> i32 {
        self.visible.max(8) as i32
    }
}

pub fn panel_rect(w: f32, h: f32) -> R {
    let width = (w - 64.).clamp(320., 920.);
    let height = (h - 48.).clamp(400., 560.);
    R::new((w - width) * 0.5, (h - height) * 0.5, width, height)
}

impl View {
    pub fn sheet_draw(&mut self, c: &LumaCanvas, p: &LumaPalette, w: f32, h: f32) {
        let parent = self.parent();
        let Some(s) = &mut self.sheet else { return };
        let r = panel_rect(w, h);
        let left = r.x + 22.;
        let width = r.w - 44.;
        let right = left + width;
        let hover = |rect: R| self.cursor.is_some_and(|(x, y)| rect.contains(x, y));
        let t = &s.task;
        self.hits.clear();
        self.hits.push((R::new(0., 0., w, h), Action::Dismiss));
        self.hits.push((r, Action::Ignore));

        c.fill_rect(R::new(0., 0., w, h), Rgba::from_u8(0, 0, 0, 136));
        c.fill_rounded(r, 14., p.window_bg.with_alpha(0.98));
        c.stroke_rounded(r, 14., 1., p.card_border_hover);
        c.push_clip(r);

        c.draw_text(
            &t.name,
            R::new(left, r.y + 16., width - 340., 30.),
            Font::Title,
            p.text_primary,
        );
        let state = if s.exited {
            "已退出 · 最后快照"
        } else if s.tab.query() {
            "快照"
        } else if self.paused {
            "已暂停"
        } else {
            "实时"
        };
        c.draw_text(
            &format!("PID {}  ·  {}", t.key.pid, state),
            R::new(right - 290., r.y + 22., 245., 22.),
            Font::Body,
            if self.paused || s.exited {
                p.warning
            } else {
                p.success
            },
        );
        let close = R::new(right - 30., r.y + 15., 30., 30.);
        if hover(close) {
            c.fill_rounded(close, 7., p.danger_soft);
        }
        c.draw_close_icon(close.x + 15., close.y + 15., 5., p.text_primary);
        self.hits.push((close, Action::Dismiss));

        // 统一使用 LumaTabBar 绘制属性页签
        let tab_w = (width - 118.0).min(460.0);
        let tab_hits = c.draw_tab_bar(
            &mut s.tab_bar,
            R::new(left, r.y + 54., tab_w, 34.),
            p,
            self.cursor,
            1.0,
        );
        for th in tab_hits {
            if let TabBarHitKind::Select(idx) = th.kind {
                if let Some(&tab) = Tab::TABS.get(idx) {
                    self.hits.push((th.rect, Action::Inspect(tab)));
                }
            }
        }

        if s.tab.query() {
            let fx = left + tab_w + 10.0;
            let fw = (right - 110.0 - fx).max(90.0);
            let f = R::new(fx, r.y + 54., fw, 32.);
            c.draw_text_field_state(f, 7., &s.filter, "筛选 Ctrl+F", true, p, 1.);
            self.hits.push((f, Action::DetailSearch));
        }

        if !s.exited {
            let rect = R::new(right - 100., r.y + 54., 100., 32.);
            c.draw_button(
                rect,
                "刷新  F5",
                ButtonTone::Secondary,
                p,
                if hover(rect) { 1. } else { 0. },
                0.,
                1.,
            );
            self.hits.push((rect, Action::Refresh));
        }

        let top = r.y + 104.;
        if s.tab == Tab::Summary {
            let path = t
                .path
                .as_deref()
                .map_or_else(|| "该进程未提供可读路径".into(), |v| v.display().to_string());
            c.draw_text(&path, R::new(left, top, width, 20.), Font::Body, p.text_secondary);

            let height = (r.h - 332.).clamp(70., 152.);
            let cw = (width - 24.) / 3.;
            for (i, g) in s.charts.iter().enumerate() {
                let b = R::new(left + i as f32 * (cw + 12.), top + 28., cw, height);
                c.push_clip(b);
                c.draw_sparkline(b, g, self.cursor, p, 1.);
                c.pop_clip();
            }

            let y = top + height + 40.;
            let parent_text = parent
                .and_then(|k| self.table.data.tasks.iter().find(|task| task.key == k))
                .map_or_else(
                    || format!("PID {} · 无法关联", t.parent),
                    |task| format!("{} · {}", task.key.pid, task.name),
                );
            let kv_grid = LumaKeyValueGrid::new(
                3,
                vec![
                    LumaKeyValueItem::new("启动时间", s.start.clone()),
                    LumaKeyValueItem::new("父进程", parent_text)
                        .with_accent(if parent.is_some() && !s.exited { p.accent } else { p.text_primary }),
                    LumaKeyValueItem::new("用户名", if t.user.is_empty() { "系统".into() } else { t.user.clone() }),
                    LumaKeyValueItem::new("CPU 使用率", percent(t.cpu)),
                    LumaKeyValueItem::new("工作集 / 提交", format!("{} / {}", size(t.ram), size(t.commit_bytes))),
                    LumaKeyValueItem::new(
                        "线程 / 句柄",
                        format!("{} / {}", t.threads, t.handles.map_or_else(|| "—".into(), |n| n.to_string())),
                    ),
                    LumaKeyValueItem::new("读取 / 写入", format!("{} / {}", speed(t.read), speed(t.write))),
                    LumaKeyValueItem::new("基本优先级", priority_label(t.priority)),
                    LumaKeyValueItem::new("效率模式", if t.efficiency_mode { "已开启" } else { "关闭" }),
                ],
            );
            let grid_rect = R::new(left, y, width, (r.bottom() - y - 36.).max(110.));
            c.draw_key_value_grid(grid_rect, &kv_grid, p, 1.0);
            if parent.is_some() && !s.exited {
                // 父进程单元格区域点击跳转
                let col_w = (grid_rect.w - 28.0) / 3.0;
                self.hits.push((
                    R::new(grid_rect.x + 14.0 + col_w, grid_rect.y + 8.0, col_w, 44.0),
                    Action::Parent,
                ));
            }
            c.draw_text(
                "曲线自打开属性页时记录最近 60 次有效采样；高亮蓝色父进程可点击跳转。",
                R::new(left, r.bottom() - 28., width, 18.),
                Font::Caption,
                p.text_muted,
            );
        } else {
            let child_ids = self
                .table
                .index(t.key)
                .map(|i| self.table.order[i])
                .map(|i| self.table.tree.children[i].as_slice())
                .unwrap_or_default();

            if s.tab == Tab::Children {
                s.detail_list.columns = columns_for_tab(Tab::Children);
                s.detail_list.rows = child_ids
                    .iter()
                    .map(|&idx| {
                        let child = &self.table.data.tasks[idx];
                        LumaListRow::new(
                            format!("child-{}", child.key.pid),
                            vec![
                                LumaListCell::text(&child.name).with_tone(ListCellTone::Accent),
                                LumaListCell::text(child.key.pid.to_string())
                                    .with_tone(ListCellTone::Secondary),
                                LumaListCell::text(format!(
                                    "{} / {}",
                                    percent(child.cpu),
                                    size(child.ram)
                                )),
                            ],
                        )
                        .with_icon(ListRowIcon::App)
                    })
                    .collect();
            }

            let list_rect = R::new(left, top, width, (r.bottom() - top - 34.).max(160.));
            let lv_hits = crate::view::draw_list_view_elastic(c, &mut s.detail_list, list_rect, p, self.cursor, 1.0, self.sheet_overscroll.offset_dip);
            if s.tab == Tab::Children {
                for lh in lv_hits {
                    if let ListViewHitKind::SelectRow(row_idx) = lh.kind {
                        if let Some(&task_idx) = child_ids.get(row_idx) {
                            let key = self.table.data.tasks[task_idx].key;
                            self.hits.push((lh.rect, Action::Locate(key)));
                        }
                    }
                }
            }

            let count = s.detail_list.rows.len();
            if count == 0 {
                let empty = if s.exited {
                    "原进程已退出"
                } else if s.tab == Tab::Children {
                    "没有可关联的直接子进程"
                } else if let Some(Err(err)) = &s.data {
                    *err
                } else if s.pending.is_some() {
                    "正在读取快照…"
                } else if !s.filter.text.trim().is_empty() {
                    "未找到匹配的条目"
                } else if s.tab == Tab::Services {
                    "该进程未托管可见服务"
                } else {
                    "没有可用条目"
                };
                c.draw_text_centered(
                    empty,
                    R::new(left, top + 46., width, 100.),
                    Font::Body,
                    p.text_secondary,
                );
            }
            let info = match s.tab {
                Tab::Services => "关联服务快照 · F5 重新读取",
                Tab::Modules => "模块快照 · F5 重新读取",
                Tab::Threads => "线程快照 · 按累计 CPU 时间降序排列",
                _ => "点击子进程可在进程树中定位",
            };
            c.draw_text(
                &format!("共 {count} 项  ·  {info}"),
                R::new(left, r.bottom() - 28., width, 18.),
                Font::Caption,
                p.text_secondary,
            );
        }
        c.pop_clip();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task() -> Task {
        Task {
            key: Key {
                pid: 4242,
                born: 100,
            },
            cpu: Some(5.),
            ram: Some(2_000_000),
            ..Task::default()
        }
    }

    #[test]
    fn panel_stays_within_window() {
        for (w, h) in [(818., 460.), (1124., 761.), (1600., 1100.)] {
            let r = panel_rect(w, h);
            assert!(r.x >= 0. && r.y >= 0. && r.right() <= w && r.bottom() <= h);
        }
    }

    #[test]
    fn new_tab_exit_and_pause_invalidate_previous_read() {
        let task = task();
        let mut s = Sheet::new(&task);
        s.switch(Tab::Threads);
        let job = Request {
            key: task.key,
            tab: s.tab,
            serial: 1,
        };
        s.pending = Some(job);
        s.switch(Tab::Modules);
        let new = Request {
            key: task.key,
            tab: s.tab,
            serial: 2,
        };
        s.pending = Some(new);
        s.accept(job, Ok(vec![]));
        assert_eq!(s.pending, Some(new));
        assert!(s.data.is_none());
        s.stop_pending();
        s.accept(new, Ok(vec![]));
        assert!(s.data.as_ref().unwrap().is_err());
        s.pending = Some(new);
        let mut reused = task.clone();
        reused.key.born += 1;
        s.update(Some(&reused));
        s.accept(new, Ok(vec![]));
        assert!(s.exited);
        assert_eq!(s.task.key, task.key);
        assert_eq!(s.charts[0].samples.len(), 1);
        assert!(s.pending.is_none());
    }

    #[test]
    fn snapshot_filter_and_limits() {
        let mut s = Sheet::new(&task());
        s.switch(Tab::Modules);
        let job = Request {
            key: s.task.key,
            tab: s.tab,
            serial: 7,
        };
        s.pending = Some(job);
        s.accept(
            job,
            Ok(vec![
                ["Luma.dll".into(), "14 KiB".into(), "测试文件".into()],
                ["Other.dll".into(), "22 KiB".into(), "缓存".into()],
            ]),
        );
        assert_eq!(s.filtered, [0, 1]);
        s.filter.text = "luma".into();
        s.refilter();
        assert_eq!(s.filtered, [0]);
        s.filter.text = "缓存".into();
        s.refilter();
        assert_eq!(s.filtered, [1]);
        s.maximum = 300;
        s.scroll(i32::MAX);
        assert_eq!(s.first, 300);
        s.scroll(i32::MIN);
        assert_eq!(s.first, 0);
        s.switch(Tab::Threads);
        assert!(s.filter.text.is_empty() && s.filtered.is_empty());
    }
}

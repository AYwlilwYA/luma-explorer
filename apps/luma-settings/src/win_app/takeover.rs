//! 系统接管页面仅发送单项变更，后台回读后才展示结果。
use super::*;
use platform_win32::takeover::{self as api, AppHost, DesktopMode as Mode, DesktopStatus};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Instant;

pub(super) const TIMER: usize = 9;
const ITEMS: [&str; 4] = ["终端", "任务管理器", "桌面、任务栏与 Dock", "文件管理器"];
const NOTES: [&str; 4] = [
    "仅影响新会话。",
    "切换 Luma 菜单中的任务管理器。",
    "",
    "",
];
const PROGRAMS: [&str; 2] = ["luma-terminal.exe", "luma-taskmgr.exe"];
type Snapshot = Result<[bool; 4], String>;
#[derive(Clone, Copy, Debug)]
enum Job {
    Read,
    Set(usize, bool),
    Open(usize),
    Mode(Mode),
}
struct Reply {
    desktop: Option<Result<DesktopStatus, String>>,
    login: Option<Result<bool, String>>,
    descriptions: Option<[String; 4]>,
    snapshot: Option<Snapshot>,
    status: Option<Result<String, String>>,
}
#[derive(Default)]
pub(super) struct State {
    descriptions: [String; 4],
    current: Option<Snapshot>,
    desktop: Option<Result<DesktopStatus, String>>,
    login: Option<Result<bool, String>>,
    task: Option<(Job, Instant, Receiver<Reply>)>,
}

fn result(index: usize, on: bool, set: &Snapshot, read: &Snapshot) -> Result<String, String> {
    if let Err(e) = set {
        return Err(format!("{}切换失败 · {e}", ITEMS[index]));
    }
    let fresh = read
        .as_ref()
        .map_err(|e| format!("无法核实切换结果 · {e}"))?;
    if fresh[index] != on || set.as_ref().is_ok_and(|v| v[index] != on) {
        return Err(format!("{}未生效，已显示实际状态", ITEMS[index]));
    }
    Ok(format!(
        "{}已{}",
        ITEMS[index],
        if on { "开启" } else { "关闭" }
    ))
}

fn launch(index: usize) -> Result<String, String> {
    let name = PROGRAMS.get(index).ok_or("无效的启动项")?;
    let path = std::env::current_exe()
        .map_err(|_| "无法确定程序目录")?
        .with_file_name(name);
    let directory = path.parent().ok_or("无法确定程序目录")?;
    std::process::Command::new(&path)
        .current_dir(directory)
        .spawn()
        .map_err(|e| format!("无法启动 {name} · {e}"))?;
    Ok(format!("已发送启动{}的请求", ITEMS[index]))
}

fn name(mode: Mode) -> &'static str {
    match mode {
        Mode::Native => "原生桌面",
        Mode::Hybrid => "混合桌面",
        Mode::Full => "完全接管",
        Mode::Once => "完全接管一次",
    }
}

pub(super) fn confirmation(mode: Mode) -> &'static str {
    match mode {
        Mode::Native => "现在恢复 Windows 桌面并取消登录接管？仅影响当前用户。",
        Mode::Hybrid => "现在启动混合桌面并在登录时自启？仅影响当前用户。",
        Mode::Full => "每次登录都由 Luma 接管？下次登录生效。部分 UWP 应用或托盘可能不可用。Ctrl+Alt+Q 退出。",
        Mode::Once => "仅下次登录体验完全接管？部分 UWP 应用或托盘可能不可用。Ctrl+Alt+Q 退出后恢复原生。",
    }
}

fn independent(mode: Mode) -> bool {
    matches!(mode, Mode::Full | Mode::Once)
}

fn login_available(status: &DesktopStatus) -> bool {
    !independent(status.current) && !independent(status.next)
}

fn applied(mode: Mode, status: &DesktopStatus) -> bool {
    status.next == mode && (independent(mode) || status.current == mode)
}

fn verified(mode: Mode, set: Result<DesktopStatus, String>, fresh: &Result<DesktopStatus, String>,
            login: &Result<bool, String>) -> Result<String, String> {
    let written = set.map_err(|e| format!("桌面切换失败 · {e}"))?;
    let actual = fresh.as_ref().map_err(|e| format!("无法核实桌面状态 · {e}"))?;
    if !applied(mode, &written) || !applied(mode, actual) || login.as_ref() != Ok(&(mode == Mode::Hybrid)) {
        return Err("回读与请求不一致，请检查当前会话与登录设置".into());
    }
    Ok(match mode {
        Mode::Once => "已安排仅下次登录体验，退出后恢复原生".into(),
        Mode::Full => "已安排完全接管，下次登录生效".into(),
        _ => format!("已切换为{}", name(mode)),
    })
}

fn run(job: Job) -> Reply {
    let reply = match job {
        Job::Read => Reply {
            desktop: Some(api::desktop_status()),
            login: Some(api::login_enabled()),
            descriptions: Some(api::descriptions()),
            snapshot: Some(api::read()),
            status: None,
        },
        Job::Mode(mode) => {
            let set = api::set_desktop_mode(mode);
            let fresh = api::desktop_status();
            let login = api::login_enabled();
            let status = verified(mode, set, &fresh, &login);
            Reply {
                desktop: Some(fresh),
                login: Some(login),
                descriptions: None,
                snapshot: Some(api::read()),
                status: Some(status),
            }
        }
        Job::Set(4, on) => {
            let set = api::desktop_status().and_then(|s| {
                if !login_available(&s) { return Err("桌面计划已变化，请先选择混合桌面".into()); }
                api::set_login(on)
            });
            let desktop = api::desktop_status();
            let fresh = api::login_enabled();
            let status = set.and_then(|v| {
                let next = if on { Mode::Hybrid } else { Mode::Native };
                if v != on || fresh != Ok(on) || !desktop.as_ref().is_ok_and(|s| s.next == next) {
                    return Err("无法核实登录启动项".into());
                }
                Ok(if on { "已开启混合自启" } else { "已关闭混合自启，当前桌面不变" }.into())
            });
            Reply {
                desktop: Some(desktop),
                login: Some(fresh),
                descriptions: None,
                snapshot: Some(api::read()),
                status: Some(status),
            }
        }
        Job::Set(index, on) => {
            let applied = api::set(index, on);
            let actual = api::read();
            let status = result(index, on, &applied, &actual);
            Reply {
                desktop: Some(api::desktop_status()),
                login: Some(api::login_enabled()),
                descriptions: Some(api::descriptions()),
                snapshot: Some(actual),
                status: Some(status),
            }
        }
        Job::Open(index) => Reply {
            desktop: None,
            login: None,
            descriptions: None,
            snapshot: None,
            status: Some(launch(index)),
        },
    };
    if std::env::var("LUMA_SETTINGS_TRACE").as_deref() == Ok("1") {
        let ok = reply.snapshot.as_ref().is_none_or(Result::is_ok)
            && reply.desktop.as_ref().is_none_or(Result::is_ok)
            && reply.login.as_ref().is_none_or(Result::is_ok)
            && reply.status.as_ref().is_none_or(Result::is_ok);
        let modes = reply.desktop.as_ref().and_then(|r| r.as_ref().ok())
            .map(|s| (s.current, s.next, s.blocked.is_some()));
        eprintln!("settings takeover {job:?} ok={ok} desktop={modes:?}");
    }
    reply
}

impl State {
    pub(super) fn writing(&self) -> bool {
        matches!(self.task, Some((Job::Set(..) | Job::Mode(_), ..)))
    }
    pub(super) fn pending_toggle(&self, action: &Action) -> Option<(bool, Instant)> {
        let (Job::Set(i, on), start, _) = self.task.as_ref()? else {
            return None;
        };
        (action == &Action::SetTakeover(*i, *on)).then_some((!*on, *start))
    }
    pub(super) fn rows(&self) -> Vec<Row> {
        let descriptions = &self.descriptions;
        let mut rows = Vec::new();
        let mut push = |title: &str, detail: String, widget: Widget| {
            let mut row = Row::new(5, title, detail, widget).at(Page::Integration);
            row.id = 270_000_000 + rows.len() as u32 * 8;
            rows.push(row);
        };
        for (i, title) in ITEMS.iter().enumerate() {
            if i == 2 {
                let detail = match &self.desktop {
                    Some(Ok(d)) => format!("当前会话 · {}    下次登录 · {}", name(d.current), name(d.next)),
                    Some(Err(e)) => format!("桌面状态未知 · {e}"),
                    None => "正在读取当前会话与登录计划…".into(),
                };
                push("桌面接管模式", detail, Widget::Link(LumaIcon::ShowDesktop, Action::Visit(Page::DesktopMode)));
                continue;
            }
            let (detail, widget) = match &self.current {
                Some(Ok(flags)) => (
                    format!("{}{}", NOTES[i], descriptions[i]),
                    Widget::Toggle(flags[i], Action::SetTakeover(i, !flags[i])),
                ),
                Some(Err(e)) => (format!("状态未知，请刷新重试。{e}"), Widget::Warning),
                None => ("正在读取实际状态…".into(), Widget::Info),
            };
            push(title, detail, widget);
        }
        push(
            "打开 Luma 终端",
            "直接启动终端，不更改默认终端。".into(),
            Widget::Button("打开", Action::LaunchTakeover(0)),
        );
        push(
            "打开 Luma 任务管理器",
            "无需快捷键，不更改系统接管状态。".into(),
            Widget::Button("打开", Action::LaunchTakeover(1)),
        );
        rows
    }

    pub(super) fn desktop_rows(&self) -> Vec<Row> {
        let mut rows = Vec::with_capacity(6);
        let mut push = |title: String, detail: String, widget: Widget| {
            let mut row = Row::new(5, title, detail, widget).at(Page::DesktopMode);
            row.id = 271_000_000 + rows.len() as u32 * 8;
            rows.push(row);
        };
        let status = self.desktop.as_ref().and_then(|r| r.as_ref().ok());
        if let Some(d) = status {
            let scope = if d.current == Mode::Once {
                "按 Ctrl+Alt+Q 结束体验，恢复 Windows 桌面。"
            } else {
                "仅对当前用户生效。按 Ctrl+Alt+Q 退出 Luma。"
            };
            push(format!("当前会话 · {}", name(d.current)), scope.into(), Widget::Info);
            let (detail, widget) = if !login_available(d) {
                ("完全接管期间暂停混合自启。选择混合桌面可重新启用。".into(), Widget::Info)
            } else {
                match &self.login {
                    Some(Ok(on)) if *on == (d.next == Mode::Hybrid) =>
                        ("随 Explorer 启动混合桌面，关闭不影响本次。".into(),
                         Widget::Toggle(*on, Action::SetTakeover(4, !on))),
                    Some(Err(e)) => (format!("无法读取混合自启 · {e}"), Widget::Warning),
                    _ => ("登录计划尚未核实，请刷新。".into(), Widget::Warning),
                }
            };
            push(format!("下次登录 · {}", name(d.next)), detail, widget);
        } else {
            for title in ["当前会话", "下次登录"] {
                match &self.desktop {
                    Some(Err(e)) => push(title.into(), format!("状态未知，请刷新重试。{e}"), Widget::Warning),
                    _ => push(title.into(), "正在读取实际状态…".into(), Widget::Info),
                }
            }
        }
        if let Some(d) = status.filter(|d| independent(d.current)) {
            let (label, detail, warning) = match d.app_host {
                AppHost::Starting => ("正在启动", "兼容服务尚未就绪，请稍后刷新。", false),
                AppHost::Unresponsive => ("响应超时", "兼容服务暂未响应。已有窗口会保留，恢复后可重新打开应用。", false),
                AppHost::Ready => ("已就绪", "兼容服务已响应，具体应用仍需单独验证。", false),
                AppHost::Unsupported => ("版本不匹配", "当前 Windows 版本未适配，商店、计算器等可能无法启动。", false),
                AppHost::Stopped => ("未运行", "兼容服务未启动或已退出，部分应用可能无法打开。", false),
                AppHost::Managed => ("由系统管理", "当前使用 Windows 自带的桌面启动服务。", false),
                AppHost::Unknown => ("未确认", "桌面未返回兼容状态，请稍后刷新。", true),
            };
            push(format!("应用兼容服务 · {label}"), detail.into(),
                if warning { Widget::Warning } else { Widget::Info });
        }
        for (mode, title, detail, button) in [
            (Mode::Native, "原生桌面", "恢复 Windows 桌面和任务栏，关闭混合自启。", "恢复原生"),
            (Mode::Hybrid, "混合桌面", "保留 Explorer，立即启用 Luma 并随登录启动。", "启用混合"),
            (Mode::Full, "完全接管", "下次登录起由 Luma 替代 Explorer 桌面。部分 UWP 应用或托盘可能不可用。", "始终使用"),
            (Mode::Once, "完全接管 · 仅体验一次", "仅下次登录生效，退出后恢复原生。部分 UWP 应用或托盘可能不可用。", "体验一次"),
        ] {
            if let Some(d) = status {
                if independent(mode) && let Some(reason) = &d.blocked {
                    push(title.into(), format!("暂不可用 · {reason}"), Widget::Info);
                    continue;
                }
                if applied(mode, d) {
                    let state = if independent(mode) { "已安排" } else { "使用中" };
                    push(format!("{title} · {state}"), detail.into(), Widget::Info);
                    continue;
                }
                if !self.writing() {
                    push(title.into(), detail.into(), Widget::Button(button, Action::SetDesktop(mode)));
                    continue;
                }
            }
            push(title.into(), detail.into(), Widget::Info);
        }
        rows
    }
}

impl AppState {
    pub(super) fn refresh_takeover(&mut self) {
        self.start_takeover(Job::Read);
    }
    pub(super) fn launch_takeover(&mut self, index: usize) {
        if index < PROGRAMS.len() {
            self.start_takeover(Job::Open(index));
        }
    }
    pub(super) fn set_takeover(&mut self, index: usize, on: bool) {
        if index == 2 { return; }
        if index == 4 && self.takeover.login == Some(Ok(!on))
            && matches!(&self.takeover.desktop, Some(Ok(d)) if login_available(d)) {
            self.start_takeover(Job::Set(index, on));
            return;
        }
        if let Some(Ok(current)) = &self.takeover.current
            && current.get(index) == Some(&!on)
        {
            self.start_takeover(Job::Set(index, on));
        }
    }
    pub(super) fn set_desktop_mode(&mut self, mode: Mode) {
        if let Some(Ok(d)) = &self.takeover.desktop
            && !applied(mode, d) && (!independent(mode) || d.blocked.is_none())
        {
            self.start_takeover(Job::Mode(mode));
        }
    }
    fn start_takeover(&mut self, job: Job) {
        if let Some((running, ..)) = &self.takeover.task {
            if matches!(job, Job::Read) {
                return;
            }
            if !matches!(running, Job::Read) {
                self.report(Err("请等待当前操作完成".into()));
                return;
            }
        }
        let (tx, rx) = mpsc::channel();
        if unsafe { SetTimer(Some(self.hwnd), TIMER, 80, None) } == 0 {
            self.report(Err("无法接收接管结果，未执行操作".into()));
            return;
        }
        if std::thread::Builder::new()
            .name("settings-takeover".into())
            .spawn(move || {
                let _ = tx.send(run(job));
            })
            .is_err()
        {
            if self.takeover.task.is_none() {
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), TIMER);
                }
            }
            self.report(Err("无法启动系统接管任务".into()));
            return;
        }
        self.takeover.task = Some((job, Instant::now(), rx));
        if self.takeover.writing() {
            self.status_toast.clear();
            if self.page == Page::DesktopMode { self.filter_rows(); }
            self.ensure_anim_timer();
        }
    }
    pub(super) fn poll_takeover(&mut self) {
        let Some((_, _, rx)) = &self.takeover.task else {
            return;
        };
        let reply = match rx.try_recv() {
            Ok(r) => r,
            Err(TryRecvError::Empty) => return,
            Err(_) => Reply {
                desktop: Some(Err("桌面状态未知".into())),
                login: Some(Err("读取启动项失败".into())),
                descriptions: None,
                snapshot: Some(Err("后台任务已中断".into())),
                status: Some(Err("操作结果未知，请刷新".into())),
            },
        };
        self.takeover.task = None;
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER);
        }
        if let Some(desktop) = reply.desktop {
            if self.takeover.desktop.as_ref() != Some(&desktop)
                && matches!(self.confirm, Some(Action::SetDesktop(_) | Action::SetTakeover(4, _))) {
                self.confirm = None;
            }
            self.takeover.desktop = Some(desktop);
        }
        if let Some(login) = reply.login {
            if self.takeover.login.as_ref() != Some(&login) && matches!(self.confirm, Some(Action::SetTakeover(4, _))) {
                self.confirm = None;
            }
            self.takeover.login = Some(login);
        }
        if let Some(descriptions) = reply.descriptions {
            if self.takeover.descriptions != descriptions
                && matches!(self.confirm, Some(Action::SetTakeover(..)))
            {
                self.confirm = None;
            }
            self.takeover.descriptions = descriptions;
        }
        if let Some(snapshot) = reply.snapshot {
            if self.takeover.current.as_ref() != Some(&snapshot)
                && matches!(self.confirm, Some(Action::SetTakeover(..)))
            {
                self.confirm = None;
            }
            self.takeover.current = Some(snapshot);
        }
        if let Some(status) = reply.status {
            self.report(status);
        }
        if self.page.is_takeover() {
            self.filter_rows();
            self.scroll.set_max_scroll(self.max_scroll());
        }
        self.ensure_anim_timer();
        self.render();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn takeover_all_sixteen_combinations_are_independent() {
        for bits in 0..16 {
            let flags = std::array::from_fn(|i| bits & (1 << i) != 0);
            let state = State {
                descriptions: ITEMS.map(String::from),
                current: Some(Ok(flags)),
                ..Default::default()
            };
            let rows = state.rows();
            assert_eq!(rows.len(), 6);
            assert_eq!(rows[2].action(), Some(Action::Visit(Page::DesktopMode)));
            for i in [0, 1, 3] {
                assert_eq!(rows[i].action(), Some(Action::SetTakeover(i, !flags[i])));
                assert!(rows[i].guarded() && !rows[i].detail.is_empty());
                assert!(matches!(rows[i].widget, Widget::Toggle(v,_) if v==flags[i]));
            }
            for i in 0..2 {
                assert_eq!(rows[i + 4].action(), Some(Action::LaunchTakeover(i)));
            }
        }
    }
    fn desktop(current: Mode, next: Mode) -> DesktopStatus {
        DesktopStatus { current, next, app_host: AppHost::Unknown, blocked: None }
    }
    #[test]
    fn login_belongs_to_desktop_and_never_overrides_full_sessions() {
        for current in [Mode::Hybrid, Mode::Native, Mode::Full, Mode::Once] {
            for next in [Mode::Hybrid, Mode::Native, Mode::Full, Mode::Once] {
                let d = desktop(current, next);
                let on = next == Mode::Hybrid;
                let state = State { desktop:Some(Ok(d.clone())), login: Some(Ok(on)), ..Default::default() };
                let rows = state.desktop_rows();
                assert_eq!(rows.len(), if independent(current) { 7 } else { 6 });
                assert!(rows[0].title.contains(name(current)));
                assert!(rows[1].title.contains(name(next)));
                assert_eq!(rows[1].action(), login_available(&d).then_some(Action::SetTakeover(4,!on)));
                assert!(rows.iter().all(|r| r.action().is_none() || r.guarded()));
                assert!(state.rows().iter().all(|r| !matches!(r.action(), Some(Action::SetTakeover(4, _)))));
            }
        }
    }
    #[test]
    fn host_diagnostics_are_read_only_and_follow_current_session() {
        for (host, label) in [(AppHost::Unresponsive, "响应超时"), (AppHost::Unsupported, "版本不匹配"), (AppHost::Stopped, "未运行"),
            (AppHost::Unknown, "未确认"), (AppHost::Ready, "已就绪"),
            (AppHost::Managed, "由系统管理"), (AppHost::Starting, "正在启动")] {
            let mut d = desktop(Mode::Full, Mode::Native);
            d.app_host = host;
            let state = State { desktop: Some(Ok(d)), ..Default::default() };
            let rows = state.desktop_rows();
            assert!(rows[2].title.contains(label) && rows[2].action().is_none());
            assert_eq!(matches!(&rows[2].widget, Widget::Warning), host == AppHost::Unknown);
            assert_eq!(rows[3].action(), Some(Action::SetDesktop(Mode::Native)));
        }
    }
    #[test]
    fn blocked_and_unknown_modes_are_not_actionable() {
        let mut d = desktop(Mode::Hybrid, Mode::Hybrid);
        d.blocked = Some("冲突".into());
        let state = State { desktop:Some(Ok(d)), ..Default::default() };
        let rows = state.desktop_rows();
        assert!(rows[4..].iter().all(|r| r.action().is_none() && r.detail.contains("冲突")));
        assert_eq!(rows[2].action(), Some(Action::SetDesktop(Mode::Native)));
        assert!(State::default().desktop_rows().iter().all(|r| r.action().is_none()));
    }
    #[test]
    fn desktop_changes_require_independent_readback() {
        let planned = Ok(desktop(Mode::Hybrid, Mode::Once));
        let native = Ok(desktop(Mode::Native, Mode::Native));
        assert!(verified(Mode::Once, planned.clone(), &planned, &Ok(false)).is_ok());
        assert!(verified(Mode::Once, planned.clone(), &native, &Ok(false)).is_err());
        assert!(verified(Mode::Once, planned.clone(), &planned, &Ok(true)).is_err());
        assert!(verified(Mode::Once, Err("失败".into()), &planned, &Ok(false)).is_err());
        assert!(verified(Mode::Native, native.clone(), &Ok(desktop(Mode::Hybrid, Mode::Native)), &Ok(false)).is_err());
    }
    #[test]
    fn takeover_does_not_claim_a_failed_write_or_unknown_state() {
        let old = Ok([false; 4]);
        let new = Ok([true, false, false, false]);
        let err = Err("拒绝".to_owned());
        assert!(result(0, true, &new, &new).is_ok());
        assert!(result(0, true, &new, &old).is_err());
        assert!(result(0, true, &old, &new).is_err());
        assert!(result(0, true, &err, &new).is_err());
        assert!(result(0, true, &new, &err).is_err());
        for current in [None, Some(err)] {
            let rows = State {
                current,
                ..Default::default()
            }
            .rows();
            assert!([0,1,3].iter().all(|&i| rows[i].action().is_none()));
        }
    }
}

use super::*;
use crate::desktop_policy;
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use windows::Win32::System::{Registry::*, SystemInformation::GetSystemWindowsDirectoryW};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DesktopMode {
    Native,
    Hybrid,
    Full,
    Once,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DesktopStatus {
    pub current: DesktopMode,
    pub app_host: AppHost,
    pub next: DesktopMode,
    pub blocked: Option<String>,
}

use DesktopMode::{Full, Hybrid, Native, Once};

// 同一登录会话中的设置、旧开关和卸载入口共用变更锁。
pub(super) fn lease() -> Result<OwnedHandle> {
    unsafe {
        let handle = CreateMutexW(None, false, w!(r"Local\LumaDesktopChange.v1"))
            .map_err(|_| "无法锁定桌面设置")?;
        let busy = GetLastError() == ERROR_ALREADY_EXISTS;
        let guard = OwnedHandle::from_raw_handle(handle.0);
        if busy { return Err("桌面正在切换，请稍后重试".into()); }
        Ok(guard)
    }
}

fn current_mode(kind: Option<usize>) -> DesktopMode {
    match kind {
        Some(DESKTOP) => Hybrid,
        Some(FULL) => Full,
        Some(ONCE) => Once,
        _ => Native,
    }
}

fn current(base: &Path) -> DesktopMode {
    current_mode(session(base).map(|(_, kind)| kind))
}

pub(super) fn independent(base: &Path) -> Result<bool> {
    Ok(matches!(current(base), Full | Once) || desktop_policy::read(base)?.is_some())
}

// 本安装未登记时再查同名启动项，防止把其他版本与独立桌面同时排入登录。
fn foreign_run() -> Result<bool> {
    let mut size = 0;
    let rc = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, w!(r"Software\Microsoft\Windows\CurrentVersion\Run"),
            w!("LumaDesktop"), RRF_RT_ANY | RRF_NOEXPAND, None, None, Some(&mut size))
    };
    match rc {
        ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Ok(false),
        ERROR_SUCCESS | ERROR_MORE_DATA => Ok(true),
        _ => Err("无法核实登录启动项".into()),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Plan {
    policy: Option<DesktopMode>,
    run: bool,
}

impl Plan {
    fn read(base: &Path) -> Result<Self> {
        Ok(Self { policy: desktop_policy::read(base)?, run: associations::login::registered(base)? })
    }

    fn for_mode(mode: DesktopMode) -> Self {
        Self { policy: matches!(mode, Full | Once).then_some(mode), run: mode == Hybrid }
    }

    fn next(self) -> DesktopMode {
        self.policy.unwrap_or(if self.run { Hybrid } else { Native })
    }
}

fn blocked(base: &Path, plan: Plan) -> Option<String> {
    if !plan.run {
        match foreign_run() {
            Ok(true) => return Some("登录启动项已由其他安装管理".into()),
            Err(e) => return Some(e),
            _ => {}
        }
    }
    desktop_policy::availability(base).err()
}

fn status(base: &Path) -> Result<DesktopStatus> {
    let plan = Plan::read(base)?;
    let session = session_window(base);
    let current = current_mode(session.map(|(_, _, mode)| mode));
    let app_host = match session {
        Some((hwnd, tid, mode @ (FULL | ONCE))) => read_app_host(base, hwnd, tid, mode),
        _ => AppHost::Unknown,
    };
    Ok(DesktopStatus { current, app_host, next: plan.next(), blocked: blocked(base, plan) })
}

pub fn desktop_status() -> Result<DesktopStatus> {
    status(&root()?)
}

fn guardian_finished() -> bool {
    unsafe {
        match OpenEventW(SYNCHRONIZATION_SYNCHRONIZE, false, w!(r"Local\LumaShellSessionRecovery.v1")) {
            Ok(handle) => { let _ = CloseHandle(handle); false }
            Err(e) => e.code() == ERROR_FILE_NOT_FOUND.to_hresult(),
        }
    }
}

// 同时核实系统 Explorer 桌面、任务栏与外层守护的释放。
fn native_ready() -> bool {
    let mut dir = [0u16; 512];
    let n = unsafe { GetSystemWindowsDirectoryW(Some(&mut dir)) } as usize;
    if n == 0 || n >= dir.len() { return false; }
    let explorer = PathBuf::from(String::from_utf16_lossy(&dir[..n])).join("explorer.exe");
    let hwnd = unsafe { GetShellWindow() };
    let mut pid = 0;
    !hwnd.0.is_null()
        && unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) } != 0
        && crate::process_exe_path_for_pid(pid).is_some_and(|s| s.eq_ignore_ascii_case(&explorer.to_string_lossy()))
        && crate::explorer_ready()
        && unsafe { GetShellWindow() } == hwnd
        && guardian_finished()
}

pub(super) fn stop_current(base: &Path, tid: u32, kind: usize) -> Result<()> {
    let pure = matches!(kind, FULL | ONCE);
    if pure && crate::shell_launcher::active() {
        return Err("当前桌面由 Windows Shell Launcher 管理，请先通过原管理策略恢复 Windows 桌面并重新登录".into());
    }
    if session(base) != Some((tid, kind)) {
        return Err("当前桌面已变化，请刷新后重试".into());
    }
    stop(base, tid)?;
    if pure {
        for _ in 0..170 {
            if native_ready() { return Ok(()); }
            sleep(Duration::from_millis(100));
        }
        return Err("独立桌面已退出，未能确认 Explorer 和任务栏已恢复，请使用桌面救援".into());
    }
    Ok(())
}

// 先撤掉互斥入口，再写入目标，失败时仅恢复仍属于本次变更的值。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Edit {
    Run(bool, bool),
    Policy(Option<DesktopMode>, Option<DesktopMode>),
}

impl Edit {
    fn reverse(self) -> Edit {
        match self {
            Self::Run(a, b) => Self::Run(b, a),
            Self::Policy(a, b) => Self::Policy(b, a),
        }
    }

    fn unchanged(self, base: &Path) -> Result<bool> {
        match self {
            Self::Run(from, _) => Ok(associations::login::registered(base)? == from),
            Self::Policy(from, _) => Ok(desktop_policy::read(base)? == from),
        }
    }

    fn write(self, base: &Path) -> Result<()> {
        match self {
            Self::Run(_, to) => {
                if to && desktop_policy::read(base)?.is_some() {
                    return Err("独立登录策略仍在，未添加混合启动项".into());
                }
                associations::login::set(base, to)
            }
            Self::Policy(Some(expected), None) => desktop_policy::clear_if(base, expected),
            Self::Policy(_, to) => {
                if to.is_some() && foreign_run()? {
                    return Err("同名登录启动项仍在，未写入独立策略".into());
                }
                desktop_policy::set(base, to)
            }
        }
    }

    fn apply(self, base: &Path) -> Result<()> {
        if !self.unchanged(base)? { return Err("登录设置已变化，请刷新".into()); }
        if let Err(error) = self.write(base) {
            // 注册表写入成功后，第一次回读仍可能失败。
            match self.unchanged(base) {
                Ok(true) => {}
                Ok(false) => {
                    let undo = self.reverse();
                    if !undo.unchanged(base)? { return Err(format!("{error}。已保留外部变更")); }
                    if let Err(e) = undo.write(base) {
                        return Err(format!("{error}。恢复登录设置失败，{e}"));
                    }
                }
                Err(_) => return Err(format!("{error}。无法核实原设置，请先检查登录配置")),
            }
            return Err(error);
        }
        Ok(())
    }
}

fn transition<T>(
    from: Plan, to: Plan, mut write: impl FnMut(Edit) -> Result<()>, finish: impl FnOnce() -> Result<T>,
) -> Result<T> {
    let mut edits = Vec::new();
    if from.run && !to.run { edits.push(Edit::Run(true, false)); }
    if from.policy != to.policy { edits.push(Edit::Policy(from.policy, to.policy)); }
    if !from.run && to.run { edits.push(Edit::Run(false, true)); }
    let mut applied = 0;
    let result = (|| {
        for &edit in &edits {
            write(edit)?;
            applied += 1;
        }
        finish()
    })();
    result.map_err(|error| {
        for edit in edits[..applied].iter().rev() {
            if let Err(e) = write(edit.reverse()) {
                return format!("{error}。恢复原登录配置失败，{e}，请刷新核对");
            }
        }
        error
    })
}

pub(super) fn switch(base: &Path, mode: DesktopMode) -> Result<DesktopStatus> {
    let from = Plan::read(base)?;
    let target = Plan::for_mode(mode);
    if session(base).is_none() && crate::acquire_single_instance_mutex().is_none() {
        return Err("另一个桌面正在运行或启动，请稍后重试".into());
    }
    if target.policy.is_some() && let Some(reason) = blocked(base, from) {
        return Err(reason);
    }
    if mode != Native && !from.run && foreign_run()? {
        return Err("登录启动项已由其他安装管理，保留原设置".into());
    }
    if mode != Native {
        for file in ["shell-host.exe", "shell-watchdog.exe", "tray-bridge.exe"] {
            if !base.join(file).is_file() { return Err(format!("缺少 {file}，请重新安装")); }
        }
    }
    if crate::shell_launcher::active() {
        return Err("当前桌面由 Windows Shell Launcher 管理，请先检查原管理策略".into());
    }
    if mode == Hybrid && current(base) == Native && !native_ready() {
        return Err("Windows 桌面尚未就绪，请稍后重试".into());
    }
    transition(from, target, |edit| edit.apply(base), || {
        if Plan::read(base)? != target {
            return Err("登录配置未通过回读，请刷新后重试".into());
        }
        if target.policy.is_none() {
            desktop_session(base, mode == Hybrid)?;
        }
        let actual = status(base)?;
        if actual.next != mode || (target.policy.is_none() && actual.current != mode) {
            return Err("当前桌面或登录设置已变化，请刷新核对".into());
        }
        Ok(actual)
    })
}

pub fn set_desktop_mode(mode: DesktopMode) -> Result<DesktopStatus> {
    let _lock = LOCK.lock().map_err(|_| "接管操作未结束")?;
    let _lease = lease()?;
    let result = switch(&root()?, mode);
    crate::log_input_event("takeover", &format!("desktop mode={mode:?} verified={}", result.is_ok()));
    result
}

pub(super) fn uninstall(base: &Path) -> Result<()> {
    let running = session(base);
    if matches!(running, Some((_, FULL | ONCE))) && crate::shell_launcher::active() {
        return Err("请先撤销 Windows Shell Launcher 管理策略并重新登录".into());
    }
    desktop_policy::set(base, None)?;
    associations::login::set(base, false)?;
    if let Some((tid, mode @ (FULL | ONCE))) = running { stop_current(base, tid, mode)?; }
    Ok(())
}

pub fn prepare_desktop_uninstall(base: &Path) -> Result<()> {
    let _lock = LOCK.lock().map_err(|_| "接管操作未结束")?;
    let _lease = lease()?;
    let result = uninstall(base);
    crate::log_input_event("takeover", &format!("desktop_uninstall verified={}", result.is_ok()));
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn trial_and_hybrid_never_inherit_once_from_environment() {
        assert_eq!(current_mode(None), Native);
        assert_eq!(current_mode(Some(session_kind(true, false, true))), Native);
        assert_eq!(current_mode(Some(session_kind(false, false, true))), Hybrid);
        assert_eq!(current_mode(Some(session_kind(false, true, false))), Full);
        assert_eq!(current_mode(Some(session_kind(false, true, true))), Once);
        assert_eq!(current_mode(Some(ONCE)), Once);
        assert_eq!(Plan::for_mode(Native).next(), Native);
    }

    fn fake_write(db: &Cell<Plan>, edit: Edit) -> Result<()> {
        let mut state = db.get();
        match edit {
            Edit::Run(from, to) if state.run == from => state.run = to,
            Edit::Policy(from, to) if state.policy == from => state.policy = to,
            _ => return Err("changed externally".into()),
        }
        assert!(!(state.run && state.policy.is_some()));
        db.set(state);
        Ok(())
    }

    #[test]
    fn all_desktop_transitions_keep_the_two_login_entries_exclusive() {
        for a in [Native, Hybrid, Full, Once] {
            for b in [Native, Hybrid, Full, Once] {
                let (from, to) = (Plan::for_mode(a), Plan::for_mode(b));
                let db = Cell::new(from);
                let actual = transition(from, to, |edit| fake_write(&db, edit), || Ok(db.get())).unwrap();
                assert_eq!(actual.next(), b);
                assert_eq!(actual, to);
                let fail = transition(to, from, |edit| fake_write(&db, edit), || Err::<(), _>("timeout".into()));
                assert_eq!(fail.unwrap_err(), "timeout");
                assert_eq!(db.get(), to);
            }
        }
    }

    #[test]
    fn second_entry_denied_restores_the_original_startup_choice() {
        for (a, b) in [(Full, Hybrid), (Hybrid, Once)] {
            let before = Plan::for_mode(a);
            let db = Cell::new(before);
            let mut call = 0;
            let result = transition(before, Plan::for_mode(b), |edit| {
                call += 1;
                if call == 2 { return Err("denied".into()); }
                fake_write(&db, edit)
            }, || Ok(()));
            assert_eq!(result.unwrap_err(), "denied");
            assert_eq!(db.get(), before);
        }
    }

    #[test]
    fn competing_policy_is_not_erased_during_rollback() {
        let before = Plan::for_mode(Hybrid);
        let db = Cell::new(before);
        let result = transition(before, Plan::for_mode(Once), |edit| fake_write(&db, edit), || {
            db.set(Plan::for_mode(Full));
            Err::<(), _>("conflict".into())
        });
        assert!(result.unwrap_err().contains("changed externally"));
        assert_eq!(db.get(), Plan::for_mode(Full));
    }
}

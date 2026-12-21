use super::{INVALID, LAUNCHER_RESCUE, NO_SHELL, fallback, native_path};
use crate::session::{Outcome, Request};
use platform_win32::{desktop_policy, takeover::DesktopMode};
use std::path::Path;
use std::process::Command;

pub(super) fn with_base<T>(op: impl FnOnce(&Path) -> T) -> Option<T> {
    let exe = std::env::current_exe().ok()?;
    if !exe.file_name()?.to_str()?.eq_ignore_ascii_case("shell-watchdog.exe") {
        return None;
    }
    Some(op(exe.parent()?))
}

fn matches_policy(mode: Request, consumed: bool, read: Result<Option<DesktopMode>, String>) -> bool {
    match (mode, consumed, read) {
        (Request::Full, _, Ok(Some(DesktopMode::Full))) => true,
        (Request::Once, false, Ok(Some(DesktopMode::Once))) => true,
        (Request::Once, true, Ok(None)) => true,
        _ => false,
    }
}

fn prepare_with(
    mode: Request,
    mut read: impl FnMut() -> Result<Option<DesktopMode>, String>,
    consume: impl FnOnce() -> Result<(), String>,
) -> bool {
    if !matches_policy(mode, false, read()) {
        tracing::warn!(?mode, "shell_session login_not_owned");
        return false;
    }
    if mode == Request::Once {
        if consume().is_err() || !matches_policy(mode, true, read()) {
            tracing::error!("shell_session once_not_confirmed");
            return false;
        }
        tracing::info!("shell_session once_consumed");
    }
    true
}

pub(super) fn prepare(mode: Request) -> bool {
    with_base(|base| prepare_with(
        mode, || desktop_policy::read(base), || desktop_policy::consume_once(base),
    )) == Some(true)
}

pub(super) fn still_current(base: &Path, mode: Request) -> bool {
    matches_policy(mode, true, desktop_policy::read(base))
}

fn clear_full(base: &Path) -> bool {
    if desktop_policy::clear_if(base, DesktopMode::Full).is_err() {
        tracing::error!("shell_session policy_revoke_rejected");
        return false;
    }
    match desktop_policy::read(base) {
        Ok(None) => {
            tracing::info!("shell_session full_absent");
            true
        }
        _ => {
            tracing::error!("shell_session policy_revoke_unconfirmed");
            false
        }
    }
}

// 原生桌面未确认时仅请求系统任务管理器救援。
fn rescue() -> i32 {
    let Some(exe) = native_path() else { return NO_SHELL };
    let requested = Command::new(exe.with_file_name("System32").join("Taskmgr.exe"))
        .env_remove("LUMA_DESKTOP_ONCE")
        .spawn().is_ok();
    tracing::warn!(requested, "shell_session desktop_rescue");
    if requested { LAUNCHER_RESCUE } else { NO_SHELL }
}

fn result(restored: i32, policy_ok: bool) -> i32 {
    if restored == 0 && !policy_ok { INVALID } else { restored }
}

pub(super) fn restore(policy_ok: bool) -> i32 {
    let mut restored = fallback();
    if restored == NO_SHELL && !platform_win32::shell_launcher::active() {
        restored = rescue();
    }
    result(restored, policy_ok)
}

pub(super) fn finish(mode: Request, outcome: Outcome) -> i32 {
    if !mode.desktop() {
        return fallback();
    }
    let ok = !mode.revoke(outcome) || with_base(clear_full) == Some(true);
    platform_win32::log_input_event("desktop_login",
        &format!("mode={mode:?} outcome={outcome:?} policy_ok={ok}"));
    if !ok {
        tracing::error!(?mode, ?outcome, "shell_session desktop_policy_unconfirmed");
    }
    restore(ok)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn once_requires_owned_command_and_verified_removal() {
        let mut calls = 0;
        assert!(prepare_with(Request::Once, || {
            calls += 1;
            Ok(if calls == 1 { Some(DesktopMode::Once) } else { None })
        }, || Ok(())));
        assert_eq!(calls, 2);
        assert!(!prepare_with(Request::Once, || Ok(Some(DesktopMode::Once)), || Ok(())));
        assert!(!prepare_with(Request::Once, || Ok(Some(DesktopMode::Once)), || Err("拒绝".into())));
        assert!(!matches_policy(Request::Once, true, Ok(Some(DesktopMode::Full))));
        assert!(!matches_policy(Request::Once, true, Err("未验证".into())));
    }

    #[test]
    fn stale_command_does_not_consume_or_claim_success() {
        for value in [Ok(None), Ok(Some(DesktopMode::Full)), Err("外部策略".to_owned())] {
            assert!(!prepare_with(Request::Once, || value.clone(), || panic!()));
        }
        assert!(prepare_with(Request::Full, || Ok(Some(DesktopMode::Full)), || panic!()));
        assert!(!prepare_with(Request::Full, || Ok(Some(DesktopMode::Once)), || panic!()));
        assert_eq!(result(0, false), INVALID);
        assert_eq!(result(0, true), 0);
        assert_eq!(result(LAUNCHER_RESCUE, false), LAUNCHER_RESCUE);
        assert_eq!(result(NO_SHELL, true), NO_SHELL);
    }
}

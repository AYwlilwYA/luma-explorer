use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;

pub(crate) const LIMIT: u8 = 3;
pub(crate) const START_MS: u32 = 30_000;
pub(crate) const STABLE_MS: u32 = 30_000;
pub(crate) const HOTKEY_EXIT: u32 = 0x4C554D41;
pub(crate) const DESKTOP_STATE: &str = "desktop-session-v1.state";
pub(crate) const PURE_STATE: &str = "pure-session-v1.state";

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub(crate) enum Request {
    Start,
    Launcher,
    Full,
    Once,
    Recover,
    Retry,
}

pub(crate) fn request(flag: &str) -> Option<Request> {
    match flag {
        "--shell-launcher-session" => Some(Request::Launcher),
        "--shell-session" => Some(Request::Start),
        "--desktop-full" => Some(Request::Full),
        "--desktop-once" => Some(Request::Once),
        "--recover-shell" => Some(Request::Recover),
        "--retry-shell" => Some(Request::Retry),
        _ => None,
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub(crate) enum Outcome {
    Manual,
    Failed,
    Clean,
    LostGuard,
}

impl Request {
    pub(crate) fn desktop(self) -> bool {
        matches!(self, Self::Full | Self::Once)
    }

    pub(crate) fn state_file(self) -> &'static str {
        if self.desktop() { DESKTOP_STATE } else { PURE_STATE }
    }

    pub(crate) fn outcome(self, ready: bool, code: Option<i32>) -> Outcome {
        if self.desktop() && code == Some(HOTKEY_EXIT as i32) {
            Outcome::Clean
        } else {
            exit(ready, code == Some(0))
        }
    }

    pub(crate) fn restart_crash(self, ready: bool, code: Option<i32>, restarted: bool) -> bool {
        matches!(self, Self::Full | Self::Start | Self::Launcher) && !restarted && ready
            && code.is_some_and(|value| value != 0 && value != HOTKEY_EXIT as i32)
    }

    pub(crate) fn revoke(self, outcome: Outcome) -> bool {
        self == Self::Full && outcome != Outcome::Clean
    }
}

// 启动前先计一次失败，启动器崩溃也保留记录。
pub(crate) fn next_attempt(previous: u8) -> Option<u8> {
    previous.checked_add(1).filter(|n| *n <= LIMIT)
}

pub(crate) fn exit(ready: bool, success: bool) -> Outcome {
    if ready && success { Outcome::Clean } else { Outcome::Failed }
}

pub(crate) fn finish(attempt: u8, stable: bool, outcome: Outcome) -> u8 {
    match outcome {
        Outcome::Manual | Outcome::LostGuard => LIMIT,
        Outcome::Clean => 0,
        Outcome::Failed if stable => 0,
        Outcome::Failed => attempt,
    }
}

pub(crate) fn read(path: &Path) -> io::Result<u8> {
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(e),
    };
    let mut bytes = Vec::with_capacity(5);
    file.take(5).read_to_end(&mut bytes)?;
    match bytes.as_slice() {
        [b'L', b'S', 1, count] if *count <= LIMIT => Ok(*count),
        _ => Err(io::Error::new(io::ErrorKind::InvalidData, "启动记录无效")),
    }
}

pub(crate) fn write(path: &Path, count: u8) -> io::Result<()> {
    if count > LIMIT {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "启动计数超出范围"));
    }
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default().as_nanos();
    let staging = path.with_extension(format!("{}-{stamp}.pending", std::process::id()));
    let mut file = OpenOptions::new().write(true).create_new(true).open(&staging)?;
    file.write_all(&[b'L', b'S', 1, count])?;
    file.sync_all()?;
    drop(file);
    fs::rename(staging, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinary_watchdog_flags_do_not_select_shell_entry() {
        assert_eq!(request("--mode"), None);
        assert_eq!(request("--shell-launcher-session"), Some(Request::Launcher));
        assert_eq!(request("--host-handle"), None);
        assert_eq!(request("--pure-shell"), None);
        assert_eq!(request("--shell-session"), Some(Request::Start));
        assert_eq!(request("--recover-shell"), Some(Request::Recover));
        assert_eq!(request("--retry-shell"), Some(Request::Retry));
    }

    #[test]
    fn desktop_login_isolated_from_legacy_lock_and_exact_flags() {
        assert_eq!(request("--desktop-full"), Some(Request::Full));
        assert_eq!(request("--desktop-once"), Some(Request::Once));
        assert_eq!(request("--desktop-once=1"), None);
        assert_eq!(request("--desktop-session"), None);
        assert_eq!(Request::Once.state_file(), Request::Full.state_file());
        assert_ne!(Request::Launcher.state_file(), Request::Full.state_file());
        assert_eq!(Request::Start.state_file(), Request::Launcher.state_file());
    }

    #[test]
    fn only_failed_persistent_session_can_revoke_current_policy() {
        for mode in [Request::Full, Request::Once] {
            assert_eq!(mode.outcome(false, Some(HOTKEY_EXIT as i32)), Outcome::Clean);
            assert_eq!(mode.outcome(true, Some(0)), Outcome::Clean);
            assert_eq!(mode.outcome(false, Some(0)), Outcome::Failed);
            for code in [None, Some(1), Some(2)] {
                assert_eq!(mode.outcome(true, code), Outcome::Failed);
            }
            assert!(!mode.revoke(Outcome::Clean));
        }
        for end in [Outcome::Failed, Outcome::LostGuard, Outcome::Manual] {
            assert!(Request::Full.revoke(end));
            assert!(!Request::Once.revoke(end));
            for mode in [Request::Launcher, Request::Start] {
                assert!(!mode.revoke(end));
                assert_eq!(mode.outcome(true, Some(HOTKEY_EXIT as i32)), Outcome::Failed);
            }
        }
    }

    #[test]
    fn zero_exit_before_ready_counts_and_manual_recovery_latches() {
        assert!(START_MS > 0 && STABLE_MS > 0);
        assert_eq!(exit(false, true), Outcome::Failed);
        assert_eq!(exit(true, false), Outcome::Failed);
        assert_eq!(exit(true, true), Outcome::Clean);
        assert_eq!(finish(2, false, Outcome::Clean), 0);
        assert_eq!(finish(2, true, Outcome::Failed), 0);
        assert_eq!(finish(2, false, Outcome::Failed), 2);
        assert_eq!(finish(1, true, Outcome::Manual), LIMIT);
        assert_eq!(finish(1, false, Outcome::LostGuard), LIMIT);
        assert_eq!(next_attempt(LIMIT), None);
        assert_eq!(next_attempt(u8::MAX), None);
    }

    #[test]
    fn unacknowledged_starts_survive_reopen_and_bad_data_blocks_relaunch() {
        let path = std::env::temp_dir().join(format!("luma-boot-{}-{:?}",
            std::process::id(), std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        assert_eq!(read(&path).unwrap(), 0);
        for count in 1..=LIMIT {
            let attempt = next_attempt(read(&path).unwrap()).unwrap();
            assert_eq!(attempt, count);
            write(&path, attempt).unwrap();
        }
        assert_eq!(next_attempt(read(&path).unwrap()), None);
        fs::write(&path, [b'L', b'S', 1]).unwrap();
        assert!(read(&path).is_err());
        write(&path, 0).unwrap();
        assert_eq!(next_attempt(read(&path).unwrap()), Some(1));
        fs::remove_file(path).unwrap();
    }
}

#[test]
fn session_restart_only_after_ready_crash_once() {
    for mode in [Request::Full, Request::Start, Request::Launcher] {
        assert!(mode.restart_crash(true, Some(-1), false));
        assert!(!mode.restart_crash(false, Some(-1), false));
        assert!(!mode.restart_crash(true, Some(-1), true));
        for code in [Some(0), Some(HOTKEY_EXIT as i32), None] {
            assert!(!mode.restart_crash(true, code, false));
        }
    }
    assert!(!Request::Once.restart_crash(true, Some(-1), false));
}

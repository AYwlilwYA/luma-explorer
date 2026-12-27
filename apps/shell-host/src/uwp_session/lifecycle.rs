use std::time::Duration;

const STARTUP_LIMIT: Duration = Duration::from_secs(25);

#[derive(Default)]
pub(super) struct Recovery {
    attempts: u8,
}

impl Recovery {
    // 仅恢复已经提供过服务的宿主。连续异常后停止，避免循环启动。
    pub(super) fn next(
        &mut self,
        registered: bool,
        age: Duration,
        vacant: bool,
    ) -> Option<Duration> {
        if !registered || !vacant {
            return None;
        }
        if age >= Duration::from_secs(300) {
            self.attempts = 0;
        }
        let delay = [500, 2000].get(self.attempts as usize).copied()?;
        self.attempts += 1;
        Some(Duration::from_millis(delay))
    }
}

pub(super) fn remaining(age: Duration) -> Duration {
    STARTUP_LIMIT.saturating_sub(age)
}

pub(super) fn expired(
    registered: bool,
    current: u32,
    child: u32,
    ready: bool,
    age: Duration,
) -> bool {
    if current != 0 && current != child {
        return true;
    }
    if current == child && ready {
        return false;
    }
    registered || remaining(age).is_zero()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recovery_requires_proven_host_and_vacant_desktop() {
        let mut recovery = Recovery::default();
        let age = Duration::from_secs(10);
        assert_eq!(recovery.next(false, age, true), None);
        assert_eq!(recovery.next(true, age, false), None);
        assert_eq!(
            recovery.next(true, age, true),
            Some(Duration::from_millis(500))
        );
        assert_eq!(recovery.next(true, age, true), Some(Duration::from_secs(2)));
        assert_eq!(recovery.next(true, age, true), None);
        assert_eq!(recovery.next(true, Duration::from_secs(299), true), None);
        assert_eq!(
            recovery.next(true, Duration::from_secs(300), true),
            Some(Duration::from_millis(500))
        );
    }
    #[test]
    fn launches_share_the_remaining_startup_budget() {
        assert_eq!(remaining(Duration::from_secs(8)), Duration::from_secs(17));
        assert_eq!(
            remaining(Duration::from_millis(24995)),
            Duration::from_millis(5)
        );
        assert_eq!(remaining(Duration::from_secs(25)), Duration::ZERO);
        assert_eq!(remaining(Duration::from_secs(50)), Duration::ZERO);
    }
    #[test]
    fn session_timeout_distinguishes_registration_from_readiness() {
        let deadline = Duration::from_secs(25);
        assert!(!expired(false, 0, 42, false, Duration::ZERO));
        assert!(!expired(false, 42, 42, false, Duration::from_secs(3)));
        assert!(expired(false, 42, 42, false, deadline));
        assert!(expired(false, 0, 42, false, deadline));
        assert!(!expired(true, 42, 42, true, Duration::from_secs(86400)));
        assert!(expired(true, 0, 42, false, Duration::from_secs(5)));
        assert!(expired(false, 41, 42, true, Duration::ZERO));
    }
}

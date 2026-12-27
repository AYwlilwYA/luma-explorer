use std::time::Duration;

const STARTUP_LIMIT: Duration = Duration::from_secs(25);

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

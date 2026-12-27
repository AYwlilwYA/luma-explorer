use std::time::Duration;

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
    registered || age >= Duration::from_secs(25)
}

#[cfg(test)]
mod tests {
    use super::*;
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

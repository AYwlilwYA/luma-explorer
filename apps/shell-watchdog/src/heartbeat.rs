use std::time::{Duration, Instant};

pub const PROBE_MS: u32 = 300;
const NORMAL: Duration = Duration::from_secs(5);
const RETRY: Duration = Duration::from_secs(1);
const GRACE: Duration = Duration::from_secs(10);

#[derive(Default)]
pub struct Heartbeat {
    last: Option<Instant>,
    first: Option<Instant>,
    failures: u32,
}

impl Heartbeat {
    pub fn new(now: Instant) -> Self {
        Self {
            last: Some(now),
            ..Self::default()
        }
    }

    pub fn wait_ms(&self, now: Instant) -> u32 {
        let period = if self.first.is_some() { RETRY } else { NORMAL };
        let remaining =
            period.saturating_sub(now.saturating_duration_since(self.last.unwrap_or(now)));
        remaining.as_nanos().div_ceil(1_000_000) as u32
    }

    pub fn failures(&self) -> u32 {
        self.failures
    }

    pub fn stalled_ms(&self, now: Instant) -> u128 {
        self.first
            .map_or(0, |t| now.saturating_duration_since(t).as_millis())
    }

    pub fn record(&mut self, now: Instant, timed_out: bool) -> bool {
        if self.wait_ms(now) > 0 {
            return false;
        }
        if self.first.is_some()
            && self
                .last
                .is_some_and(|t| now.saturating_duration_since(t) > RETRY * 3)
        {
            self.first = None;
            self.failures = 0;
        }
        self.last = Some(now);
        if !timed_out {
            self.first = None;
            self.failures = 0;
            return false;
        }
        self.failures = self.failures.saturating_add(1);
        let first = *self.first.get_or_insert(now);
        self.failures >= 3 && now.saturating_duration_since(first) >= GRACE
    }
}

pub fn timeout_evidence(hung: bool, failed: bool, error: u32, elapsed: Duration) -> bool {
    hung && failed
        && matches!(error, 0 | 1460)
        && elapsed >= Duration::from_millis(u64::from(PROBE_MS.saturating_sub(15)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quick_returns_and_other_errors_are_not_hangs() {
        let full = Duration::from_millis(PROBE_MS.into());
        assert!(!timeout_evidence(true, true, 1460, Duration::ZERO));
        assert!(!timeout_evidence(true, true, 5, full));
        assert!(!timeout_evidence(true, false, 0, full));
        assert!(!timeout_evidence(false, true, 1460, full));
        assert!(timeout_evidence(true, true, 1460, full));
        assert!(timeout_evidence(true, true, 0, full));
    }
    #[test]
    fn unrelated_messages_cannot_speed_up_confirmation() {
        let t = Instant::now();
        let mut monitor = Heartbeat::new(t);
        for ms in 0..5000 {
            assert!(!monitor.record(t + Duration::from_millis(ms), true));
        }
        assert_eq!(monitor.failures(), 0);
        for ms in 5000..15000 {
            assert!(!monitor.record(t + Duration::from_millis(ms), true));
        }
        assert_eq!(monitor.failures(), 10);
        assert!(monitor.record(t + Duration::from_secs(15), true));
    }
    #[test]
    fn recovery_and_long_scheduling_gaps_reset_confirmation() {
        let t = Instant::now();
        let mut monitor = Heartbeat::new(t);
        for s in 5..15 {
            assert!(!monitor.record(t + Duration::from_secs(s), true));
        }
        assert!(!monitor.record(t + Duration::from_secs(15), false));
        assert_eq!(monitor.failures(), 0);
        assert_eq!(monitor.wait_ms(t + Duration::from_secs(15)), 5000);
        for s in [20, 21, 22, 45] {
            assert!(!monitor.record(t + Duration::from_secs(s), true));
        }
        assert_eq!(monitor.failures(), 1);
    }
}

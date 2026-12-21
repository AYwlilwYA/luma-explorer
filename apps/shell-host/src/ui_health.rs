use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
    mpsc::{self, RecvTimeoutError, Sender},
};
use std::time::Duration;

#[derive(Clone, Copy, Default)]
struct Sample {
    seq: u32,
    since: u64,
    warned: bool,
}

impl Sample {
    fn stalled(&mut self, value: u64, now_ms: u64) -> Option<(u32, u32, u64)> {
        let seq = (value >> 32) as u32;
        if seq != self.seq {
            *self = Self {
                seq,
                since: now_ms,
                warned: false,
            };
        }
        let elapsed = now_ms.saturating_sub(self.since);
        if seq == 0 || self.warned || elapsed < 1000 {
            return None;
        }
        self.warned = true;
        Some((value as u32 & 0xffff, (value as u32) >> 16, elapsed))
    }
}

pub(super) struct UiHealth {
    active: Arc<AtomicU64>,
    seq: u32,
    _lifetime: Sender<()>,
}

impl UiHealth {
    pub(super) fn start(log: fn(&str, &str)) -> Option<Self> {
        let (tx, rx) = mpsc::channel();
        let active = Arc::new(AtomicU64::new(0));
        let state = Arc::clone(&active);
        std::thread::Builder::new()
            .name("luma-ui-health".into())
            .spawn(move || {
                let start = std::time::Instant::now();
                let mut sample = Sample::default();
                while let Err(RecvTimeoutError::Timeout) =
                    rx.recv_timeout(Duration::from_millis(500))
                {
                    let current = state.load(Ordering::Acquire);
                    if let Some((msg, timer, elapsed)) =
                        sample.stalled(current, start.elapsed().as_millis() as u64)
                    {
                        log(
                            "perf",
                            &format!(
                                "dispatch_pending msg=0x{msg:X} timer={timer} observed_ms={elapsed}"
                            ),
                        );
                    }
                }
            })
            .ok()?;
        Some(Self {
            active,
            seq: 0,
            _lifetime: tx,
        })
    }

    pub(super) fn enter(&mut self, msg: u32, timer: u16) {
        self.seq = self.seq.wrapping_add(1).max(1);
        let value = ((self.seq as u64) << 32) | ((timer as u64) << 16) | u64::from(msg & 0xffff);
        self.active.store(value, Ordering::Release);
    }

    pub(super) fn leave(&self) {
        self.active.store(0, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_dispatch_reported_once_and_reset_after_idle() {
        let mut sample = Sample::default();
        assert!(sample.stalled(0, 10000).is_none());
        let value = (1u64 << 32) | (19 << 16) | 0x113;
        assert!(sample.stalled(value, 10001).is_none());
        assert!(sample.stalled(value, 11000).is_none());
        assert_eq!(sample.stalled(value, 11001), Some((0x113, 19, 1000)));
        assert!(sample.stalled(value, 20001).is_none());
        assert!(sample.stalled(0, 21001).is_none());
        assert!(sample.stalled(0, 40000).is_none());
    }

    #[test]
    fn repeated_timer_ids_do_not_look_like_a_stall() {
        let mut sample = Sample::default();
        let mut trace = UiHealth::start(|_, _| {}).unwrap();
        for i in 0..8 {
            trace.enter(0x113, 19);
            assert!(
                sample
                    .stalled(trace.active.load(Ordering::Acquire), i * 500)
                    .is_none()
            );
            trace.leave();
            assert_eq!(trace.active.load(Ordering::Acquire), 0);
        }
    }
}

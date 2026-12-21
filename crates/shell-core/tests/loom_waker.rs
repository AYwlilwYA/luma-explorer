//! Exhaustive `loom` concurrency verification for `UiWaker` + `EventInbox`
//! Clear-Before-Drain protocol and coalesced empty->non-empty wake interleaving.
//!
//! Run with: `RUSTFLAGS="--cfg loom" cargo test -p shell-core --test loom_waker`

#![cfg(loom)]

use loom::sync::atomic::{AtomicUsize, Ordering};
use loom::sync::Arc;
use loom::thread;
use shell_core::{EventInbox, UiWaker, WakeChannel, WakerBackend};
use shell_protocol::{CoalesceKey, SystemEvent};

struct LoomBackend {
    immediate_wakes: AtomicUsize,
    coalesced_wakes: AtomicUsize,
}

impl LoomBackend {
    fn new() -> Self {
        Self {
            immediate_wakes: AtomicUsize::new(0),
            coalesced_wakes: AtomicUsize::new(0),
        }
    }
}

impl WakerBackend for LoomBackend {
    fn post_wake(&self, channel: WakeChannel) -> bool {
        match channel {
            WakeChannel::Immediate => {
                self.immediate_wakes.fetch_add(1, Ordering::SeqCst);
            }
            WakeChannel::Coalesced => {
                self.coalesced_wakes.fetch_add(1, Ordering::SeqCst);
            }
            WakeChannel::Vsync => {}
        }
        true
    }
}

#[test]
fn loom_critical_clear_before_drain_never_loses_wakeup() {
    loom::model(|| {
        let waker = Arc::new(UiWaker::new(LoomBackend::new()));
        let inbox = Arc::new(EventInbox::new(Arc::clone(&waker)));

        // Seed 1 initial event so UI thread wakes once.
        inbox.push_critical(SystemEvent::ClockMinuteTick { hour: 1, minute: 0 });
        assert_eq!(waker.backend().immediate_wakes.load(Ordering::SeqCst), 1);

        let inbox_prod = Arc::clone(&inbox);
        let producer = thread::spawn(move || {
            inbox_prod.push_critical(SystemEvent::ClockMinuteTick { hour: 1, minute: 1 });
        });

        // UI thread drains on wake #1.
        let mut consumed = inbox.drain_critical().events.len();
        producer.join().unwrap();

        // If the second push happened AFTER clear and missed drain #1, a second wake MUST have been posted.
        if consumed < 2 {
            assert!(
                waker.backend().immediate_wakes.load(Ordering::SeqCst) >= 2,
                "Lost wakeup! consumed={consumed}, wakes={}",
                waker.backend().immediate_wakes.load(Ordering::SeqCst)
            );
            consumed += inbox.drain_critical().events.len();
        }
        assert_eq!(consumed, 2);
    });
}

#[test]
fn loom_coalesced_delayed_drain_never_loses_wakeup() {
    loom::model(|| {
        let waker = Arc::new(UiWaker::new(LoomBackend::new()));
        let inbox = Arc::new(EventInbox::new(Arc::clone(&waker)));

        // First coalesced event triggers wake #1 (simulates arming 16ms timer).
        inbox.push_coalesced(
            CoalesceKey::Audio,
            SystemEvent::AudioChanged {
                volume: 0.3,
                muted: false,
            },
        );
        assert_eq!(waker.backend().coalesced_wakes.load(Ordering::SeqCst), 1);

        let inbox_prod = Arc::clone(&inbox);
        let producer = thread::spawn(move || {
            inbox_prod.push_coalesced(
                CoalesceKey::NetSpeed,
                SystemEvent::NetSpeedUpdated {
                    down_bps: 1000,
                    up_bps: 500,
                },
            );
        });

        // Timer fires and UI thread runs clear-before-drain.
        let mut drained = inbox.drain_coalesced();
        producer.join().unwrap();

        let saw_net = drained
            .iter()
            .any(|e| matches!(e, SystemEvent::NetSpeedUpdated { .. }));
        if !saw_net {
            assert!(
                waker.backend().coalesced_wakes.load(Ordering::SeqCst) >= 2,
                "Lost coalesced wakeup after delayed drain!"
            );
            drained.extend(inbox.drain_coalesced());
        }
        assert!(drained
            .iter()
            .any(|e| matches!(e, SystemEvent::NetSpeedUpdated { .. })));
    });
}

#[test]
fn failed_delivery_rearms_nonempty_queue() {
    struct FailTwice(AtomicUsize);
    impl WakerBackend for FailTwice {
        fn post_wake(&self, _: WakeChannel) -> bool {
            self.0.fetch_add(1, Ordering::SeqCst) >= 2
        }
    }
    loom::model(|| {
        let waker = Arc::new(UiWaker::new(FailTwice(AtomicUsize::new(0))));
        let queue = EventInbox::new(Arc::clone(&waker));
        for volume in [0.1, 0.8] {
            queue.push_coalesced(CoalesceKey::Audio, SystemEvent::AudioChanged { volume, muted: false });
        }
        assert_eq!(waker.backend().0.load(Ordering::SeqCst), 3);
        assert_eq!(queue.drain_coalesced().len(), 1);
        waker.disarm();
        assert!(!waker.wake_coalesced());
    });
}

//! Dual-queue EventInbox with bounded critical queue (categorized ResyncFlags on overflow),
//! keyed coalescing pool, and Clear-Before-Drain wake guarantees.

#[cfg(loom)]
use loom::sync::{Arc, Mutex};
#[cfg(not(loom))]
use parking_lot::Mutex;
#[cfg(not(loom))]
use std::sync::Arc;

use crate::waker::{UiWaker, WakeChannel, WakerBackend};
use shell_protocol::{CoalesceKey, ResyncFlags, SystemEvent};
use std::collections::{HashMap, VecDeque};

pub const CRITICAL_QUEUE_CAP: usize = 2048;

struct InboxInner {
    critical: VecDeque<SystemEvent>,
    coalesced: HashMap<CoalesceKey, SystemEvent>,
    overflow_resync: ResyncFlags,
}

#[derive(Debug, Default)]
pub struct DrainBatch {
    pub events: Vec<SystemEvent>,
    pub overflow_resync: ResyncFlags,
}

pub struct EventInbox<B: WakerBackend> {
    inner: Mutex<InboxInner>,
    waker: Arc<UiWaker<B>>,
    critical_cap: usize,
}

impl<B: WakerBackend> EventInbox<B> {
    pub fn new(waker: Arc<UiWaker<B>>) -> Self {
        Self::with_capacity(waker, CRITICAL_QUEUE_CAP)
    }

    pub fn with_capacity(waker: Arc<UiWaker<B>>, critical_cap: usize) -> Self {
        Self {
            inner: Mutex::new(InboxInner {
                critical: VecDeque::with_capacity(critical_cap.min(64)),
                coalesced: HashMap::new(),
                overflow_resync: ResyncFlags::NONE,
            }),
            waker,
            critical_cap: critical_cap.max(1),
        }
    }

    #[inline]
    fn lock_inner(&self) -> impl std::ops::DerefMut<Target = InboxInner> + '_ {
        #[cfg(loom)]
        {
            self.inner.lock().unwrap()
        }
        #[cfg(not(loom))]
        {
            self.inner.lock()
        }
    }

    #[inline]
    pub fn waker(&self) -> &Arc<UiWaker<B>> {
        &self.waker
    }

    /// Pushes a critical real-time event and immediately wakes the UI thread.
    /// If the bounded queue is full, sets the categorized `ResyncFlags` bit instead of panicking.
    pub fn push_critical(&self, event: SystemEvent) {
        {
            let mut guard = self.lock_inner();
            if guard.critical.len() >= self.critical_cap {
                guard.overflow_resync |= event.overflow_resync_flag();
            } else {
                guard.critical.push_back(event);
            }
        }
        self.waker.wake_immediate();
    }

    /// Inserts/overwrites a high-frequency coalesced event by key.
    /// Triggers `wake_coalesced` whenever the pool transitions from empty to non-empty.
    pub fn push_coalesced(&self, key: CoalesceKey, event: SystemEvent) {
        let was_empty = {
            let mut guard = self.lock_inner();
            let empty = guard.coalesced.is_empty();
            guard.coalesced.insert(key, event);
            empty
        };
        if was_empty {
            self.waker.wake_coalesced();
        }
    }

    /// Clear-Before-Drain for critical events.
    pub fn drain_critical(&self) -> DrainBatch {
        // Iron law: clear atomic bit BEFORE locking and draining.
        self.waker.clear(WakeChannel::Immediate);
        let mut guard = self.lock_inner();
        let events: Vec<SystemEvent> = guard.critical.drain(..).collect();
        let overflow_resync = guard.overflow_resync;
        guard.overflow_resync = ResyncFlags::NONE;
        DrainBatch {
            events,
            overflow_resync,
        }
    }

    /// Clear-Before-Drain for coalesced events (called when the 16ms / 500ms tail timer fires).
    pub fn drain_coalesced(&self) -> Vec<SystemEvent> {
        // Iron law: clear atomic bit BEFORE locking and draining.
        self.waker.clear(WakeChannel::Coalesced);
        let mut guard = self.lock_inner();
        guard.coalesced.drain().map(|(_, ev)| ev).collect()
    }
}

#[cfg(all(test, not(loom)))]
mod tests {
    use super::*;
    use shell_protocol::{MonitorId, WindowId};
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[derive(Default)]
    struct CountingBackend {
        immediate: AtomicUsize,
        coalesced: AtomicUsize,
        vsync: AtomicUsize,
    }

    impl WakerBackend for CountingBackend {
        fn post_wake(&self, channel: WakeChannel) {
            match channel {
                WakeChannel::Immediate => {
                    self.immediate.fetch_add(1, Ordering::SeqCst);
                }
                WakeChannel::Coalesced => {
                    self.coalesced.fetch_add(1, Ordering::SeqCst);
                }
                WakeChannel::Vsync => {
                    self.vsync.fetch_add(1, Ordering::SeqCst);
                }
            }
        }
    }

    #[test]
    fn critical_gate_suppresses_duplicate_wakes_and_classifies_overflow() {
        let waker = Arc::new(UiWaker::new(CountingBackend::default()));
        let inbox = EventInbox::with_capacity(Arc::clone(&waker), 2);

        inbox.push_critical(SystemEvent::ClockMinuteTick {
            hour: 12,
            minute: 0,
        });
        inbox.push_critical(SystemEvent::FocusChanged(Some(WindowId::new(1, 1))));
        // Third push overflows cap=2 -> sets GRAPHICS resync flag
        inbox.push_critical(SystemEvent::GraphicsDeviceLost);
        // Fourth push overflows -> sets DPI resync flag
        inbox.push_critical(SystemEvent::DpiChanged {
            monitor: MonitorId(1),
            dpi: 144,
        });

        // Atomic gate ensures only 1 PostMessageW was sent before drain.
        assert_eq!(waker.backend().immediate.load(Ordering::SeqCst), 1);

        let batch = inbox.drain_critical();
        assert_eq!(batch.events.len(), 2);
        assert_eq!(
            batch.overflow_resync,
            ResyncFlags::GRAPHICS | ResyncFlags::DPI
        );
    }

    #[test]
    fn coalesced_overwrites_by_key_and_wakes_once() {
        let waker = Arc::new(UiWaker::new(CountingBackend::default()));
        let inbox = EventInbox::new(Arc::clone(&waker));

        inbox.push_coalesced(
            CoalesceKey::Audio,
            SystemEvent::AudioChanged {
                volume: 0.2,
                muted: false,
            },
        );
        inbox.push_coalesced(
            CoalesceKey::Audio,
            SystemEvent::AudioChanged {
                volume: 0.8,
                muted: true,
            },
        );

        assert_eq!(waker.backend().coalesced.load(Ordering::SeqCst), 1);
        let drained = inbox.drain_coalesced();
        assert_eq!(drained.len(), 1);
        match drained[0] {
            SystemEvent::AudioChanged { volume, muted } => {
                assert!((volume - 0.8).abs() < 1e-6);
                assert!(muted);
            }
            _ => panic!("unexpected event"),
        }
    }
}

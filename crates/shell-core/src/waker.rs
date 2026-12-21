//! Three-channel atomic gate (`BIT_IMMEDIATE | BIT_COALESCED | BIT_VSYNC`) with
//! AcqRel memory ordering, Clear-Before-Drain protocol, and clean disarm on shutdown.

#[cfg(loom)]
use loom::sync::atomic::{AtomicBool, AtomicU8, Ordering};
#[cfg(not(loom))]
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

pub const BIT_IMMEDIATE: u8 = 1 << 0;
pub const BIT_COALESCED: u8 = 1 << 1;
pub const BIT_VSYNC: u8 = 1 << 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WakeChannel {
    Immediate,
    Coalesced,
    Vsync,
}

impl WakeChannel {
    #[inline]
    pub const fn bit(self) -> u8 {
        match self {
            WakeChannel::Immediate => BIT_IMMEDIATE,
            WakeChannel::Coalesced => BIT_COALESCED,
            WakeChannel::Vsync => BIT_VSYNC,
        }
    }
}

/// Platform-specific notification sink (Win32 `PostMessageW` to `UiMessageWindow`
/// in production, mock/channel sink in unit & loom tests).
pub trait WakerBackend: Send + Sync {
    fn post_wake(&self, channel: WakeChannel) -> bool;
}

/// Atomic-gated cross-thread UI waker preventing Win32 10,000-message queue saturation
/// and guaranteeing zero lost wakeups when paired with Clear-Before-Drain.
pub struct UiWaker<B: WakerBackend> {
    pending_bits: AtomicU8,
    armed: AtomicBool,
    backend: B,
}

impl<B: WakerBackend> UiWaker<B> {
    pub fn new(backend: B) -> Self {
        Self {
            pending_bits: AtomicU8::new(0),
            armed: AtomicBool::new(true),
            backend,
        }
    }

    #[inline]
    pub fn backend(&self) -> &B {
        &self.backend
    }

    /// Disarms the waker during ordered shutdown before destroying `UiMessageWindow`.
    pub fn disarm(&self) {
        self.armed.store(false, Ordering::Release);
    }

    #[inline]
    pub fn is_armed(&self) -> bool {
        self.armed.load(Ordering::Acquire)
    }

    /// Requests a wake on `channel`. Only invokes `backend.post_wake` on the 0 -> 1 edge.
    pub fn wake(&self, channel: WakeChannel) -> bool {
        if !self.armed.load(Ordering::Acquire) {
            return false;
        }
        let bit = channel.bit();
        for _ in 0..2 {
            if self.pending_bits.fetch_or(bit, Ordering::AcqRel) & bit != 0 {
                return false;
            }
            if !self.armed.load(Ordering::Acquire) {
                self.clear(channel);
                return false;
            }
            if self.backend.post_wake(channel) {
                return true;
            }
            self.clear(channel);
        }
        false
    }

    #[inline]
    pub fn wake_immediate(&self) -> bool {
        self.wake(WakeChannel::Immediate)
    }

    #[inline]
    pub fn wake_coalesced(&self) -> bool {
        self.wake(WakeChannel::Coalesced)
    }

    #[inline]
    pub fn wake_vsync(&self) -> bool {
        self.wake(WakeChannel::Vsync)
    }

    /// **Clear-Before-Drain**: MUST be called by the UI thread WndProc *before*
    /// locking and draining the inbox or advancing a frame.
    #[inline]
    pub fn clear(&self, channel: WakeChannel) {
        let bit = channel.bit();
        self.pending_bits.fetch_and(!bit, Ordering::AcqRel);
    }
}

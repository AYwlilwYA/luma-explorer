//! Generation-tagged HWND registry to guarantee stale async events never
//! pollute a newly created window that reused an old HWND value.

use parking_lot::Mutex;
use shell_protocol::WindowId;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowIdentity {
    pub id: WindowId,
    pub pid: u32,
    pub tid: u32,
}

#[derive(Default)]
pub struct WindowIdRegistry {
    next_gen: AtomicU64,
    active: Mutex<HashMap<isize, WindowIdentity>>,
}

impl WindowIdRegistry {
    pub fn new() -> Self {
        Self {
            next_gen: AtomicU64::new(1),
            active: Mutex::new(HashMap::new()),
        }
    }

    /// Registers or returns the active generation-tagged `WindowId` for `hwnd`.
    /// If `pid`/`tid` changed for the same `hwnd`, allocates a fresh generation.
    pub fn register_or_get(&self, hwnd: isize, pid: u32, tid: u32) -> WindowId {
        let mut map = self.active.lock();
        if let Some(existing) = map.get(&hwnd)
            && existing.pid == pid
            && existing.tid == tid
        {
            return existing.id;
        }
        let generation = self.next_gen.fetch_add(1, Ordering::Relaxed);
        let id = WindowId::new(hwnd, generation);
        map.insert(hwnd, WindowIdentity { id, pid, tid });
        id
    }

    pub fn get(&self, hwnd: isize) -> Option<WindowId> {
        self.active.lock().get(&hwnd).map(|x| x.id)
    }

    pub fn remove(&self, hwnd: isize) -> Option<WindowId> {
        self.active.lock().remove(&hwnd).map(|x| x.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hwnd_reuse_allocates_new_generation() {
        let reg = WindowIdRegistry::new();
        let a = reg.register_or_get(0x1234, 100, 1);
        assert_eq!(reg.register_or_get(0x1234, 100, 1), a);

        assert_eq!(reg.remove(0x1234), Some(a));
        let b = reg.register_or_get(0x1234, 200, 2);
        assert_eq!(b.hwnd, a.hwnd);
        assert_ne!(b.generation, a.generation);
    }
}

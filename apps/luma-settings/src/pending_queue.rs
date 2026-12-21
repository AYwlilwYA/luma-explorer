use std::collections::{HashMap, VecDeque};

/// Per-`(tab, displays)` FIFO queue of pending setting write actions with
/// last-write-wins coalescing per control key.
#[derive(Debug)]
pub struct PendingActionQueue<A> {
    lanes: HashMap<(usize, bool), VecDeque<(String, A)>>,
}

impl<A> Default for PendingActionQueue<A> {
    fn default() -> Self {
        Self {
            lanes: HashMap::new(),
        }
    }
}

impl<A> PendingActionQueue<A> {
    /// Enqueue a pending action for `(tab, displays)`.
    /// If an entry with the same `key` is already pending in that lane, the
    /// newer action replaces it (last-write-wins) at the back of the queue.
    pub fn enqueue(&mut self, tab: usize, displays: bool, key: String, action: A) {
        let queue = self.lanes.entry((tab, displays)).or_default();
        if let Some(pos) = queue.iter().position(|(k, _)| k == &key) {
            queue.remove(pos);
        }
        queue.push_back((key, action));
    }

    /// Pop the next pending action for `(tab, displays)` in FIFO order.
    pub fn pop_next(&mut self, tab: usize, displays: bool) -> Option<A> {
        let lane = (tab, displays);
        let action = self.lanes.get_mut(&lane)?.pop_front().map(|(_, a)| a);
        if self.lanes.get(&lane).is_some_and(VecDeque::is_empty) {
            self.lanes.remove(&lane);
        }
        action
    }

    pub fn values(&self) -> impl Iterator<Item = &A> {
        self.lanes.values().flatten().map(|(_, action)| action)
    }

    pub fn discard_lane(&mut self, tab: usize, displays: bool) -> usize {
        self.lanes.remove(&(tab, displays)).map_or(0, |queue| queue.len())
    }

    pub fn is_empty(&self) -> bool {
        self.lanes.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::PendingActionQueue;

    #[test]
    fn coalesces_same_key_and_queues_distinct_changes_per_lane() {
        let mut q = PendingActionQueue::default();
        assert!(q.is_empty());

        // Same lane, same key: later write overwrites earlier write.
        q.enqueue(1, true, "display/0/brightness".into(), 40);
        q.enqueue(1, true, "display/0/brightness".into(), 60);
        q.enqueue(1, true, "display/0/brightness".into(), 80);

        // Same lane, distinct keys + update to an earlier key.
        q.enqueue(6, false, "input/mouse_speed".into(), 10);
        q.enqueue(6, false, "input/wheel_lines".into(), 5);
        q.enqueue(6, false, "input/mouse_speed".into(), 14);

        // Different displays flag on the same tab is isolated.
        q.enqueue(1, false, "audio/out/mute/a".into(), 1);

        assert!(!q.is_empty());
        assert_eq!(q.pop_next(1, true), Some(80));
        assert_eq!(q.pop_next(1, true), None);

        assert_eq!(q.pop_next(6, false), Some(5));
        assert_eq!(q.pop_next(6, false), Some(14));
        assert_eq!(q.pop_next(6, false), None);

        assert_eq!(q.pop_next(1, false), Some(1));
        assert_eq!(q.pop_next(1, false), None);
        assert!(q.is_empty());
    }
}

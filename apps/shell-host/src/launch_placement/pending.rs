//! 合并同一打包应用尚未返回的激活请求，保留最后一次点击的位置。
use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};

struct Entry<T> {
    started: Instant,
    latest: T,
}
pub(super) struct Requests<T>(Mutex<HashMap<String, Entry<T>>>);
impl<T> Default for Requests<T> {
    fn default() -> Self {
        Self(Mutex::new(HashMap::new()))
    }
}
pub(super) struct Ticket<'a, T> {
    requests: &'a Requests<T>,
    key: String,
    started: Instant,
}
impl<T> Requests<T> {
    pub(super) fn begin(&self, path: &str, latest: T) -> Option<Ticket<'_, T>> {
        self.at(path, latest, Instant::now())
    }
    fn at(&self, path: &str, latest: T, now: Instant) -> Option<Ticket<'_, T>> {
        let key = path.to_ascii_lowercase();
        let mut entries = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(e) = entries.get_mut(&key)
            && now.saturating_duration_since(e.started) < Duration::from_secs(50)
        {
            e.latest = latest;
            return None;
        }
        entries.insert(
            key.clone(),
            Entry {
                started: now,
                latest,
            },
        );
        Some(Ticket {
            requests: self,
            key,
            started: now,
        })
    }
}
impl<T> Ticket<'_, T> {
    pub(super) fn finish(self) -> Option<T> {
        self.take()
    }
    fn take(&self) -> Option<T> {
        let mut map = self.requests.0.lock().unwrap_or_else(|e| e.into_inner());
        if map.get(&self.key)?.started != self.started {
            return None;
        }
        map.remove(&self.key).map(|e| e.latest)
    }
}
impl<T> Drop for Ticket<'_, T> {
    fn drop(&mut self) {
        let _ = self.take();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn same_app_tracks_last_click_and_other_apps_do_not_wait() {
        let q = Requests::default();
        let a = q.begin("A!main", 1).unwrap();
        assert!(q.begin("a!Main", 2).is_none());
        assert_eq!(q.begin("A!second", 4).unwrap().finish(), Some(4));
        assert_eq!(a.finish(), Some(2));
        assert!(q.begin("A!main", 5).is_some());
    }
    #[test]
    fn dropped_worker_releases_ticket_but_old_result_cannot_clear_retry() {
        let now = Instant::now();
        let q = Requests::default();
        drop(q.begin("a", 1));
        let a = q.at("a", 2, now).unwrap();
        let b = q.at("a", 3, now + Duration::from_secs(51)).unwrap();
        assert_eq!(a.finish(), None);
        assert!(q.at("a", 4, now + Duration::from_secs(52)).is_none());
        assert_eq!(b.finish(), Some(4));
    }
}

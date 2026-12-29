//! 合并同一打包应用尚未返回的激活请求，保留最后一次点击的位置。
use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};

struct Entry<T> {
    started: Instant,
    epoch: Option<Instant>,
    latest: T,
}
pub(super) struct Requests<T>(Mutex<HashMap<String, Entry<T>>>);
impl<T> Default for Requests<T> {
    fn default() -> Self {
        Self(Mutex::new(HashMap::new()))
    }
}
pub(super) struct Ticket<'a, T> {
    finished: bool,
    requests: &'a Requests<T>,
    key: String,
    started: Instant,
    epoch: Option<Instant>,
}
impl<T> Requests<T> {
    pub(super) fn begin(
        &self,
        path: &str,
        latest: T,
        epoch: Option<Instant>,
    ) -> Option<Ticket<'_, T>> {
        self.at(path, latest, Instant::now(), epoch)
    }
    fn at(
        &self,
        path: &str,
        latest: T,
        now: Instant,
        epoch: Option<Instant>,
    ) -> Option<Ticket<'_, T>> {
        let key = path.to_ascii_lowercase();
        let mut entries = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(e) = entries.get_mut(&key)
            && e.epoch == epoch
            && now.saturating_duration_since(e.started) < Duration::from_secs(50)
        {
            e.latest = latest;
            return None;
        }
        entries.insert(
            key.clone(),
            Entry {
                started: now,
                epoch,
                latest,
            },
        );
        Some(Ticket {
            finished: false,
            requests: self,
            key,
            started: now,
            epoch,
        })
    }
}
impl<T> Ticket<'_, T> {
    // 等待窗口时只在取样前短暂读取请求，不能持锁调用 Windows。
    pub(super) fn follow_latest<R>(
        mut self,
        mut input: T,
        same: impl Fn(&T, &T) -> bool,
        mut check: impl FnMut(&T, bool, &dyn Fn() -> bool) -> R,
    ) -> Option<(T, R)>
    where
        T: Clone,
    {
        let mut repeated = false;
        loop {
            let current = || {
                let map = self.requests.0.lock().unwrap_or_else(|e| e.into_inner());
                map.get(&self.key).is_some_and(|e| {
                    e.started == self.started && e.epoch == self.epoch && same(&e.latest, &input)
                })
            };
            let result = check(&input, repeated, &current);
            match self.settle(|latest| same(latest, &input))? {
                Ok(()) => return Some((input, result)),
                Err(newer) => {
                    input = newer;
                    repeated = true;
                }
            }
        }
    }

    // 完成当前尝试与读取合并的新点击必须在同一把锁内，避免吞掉刚到的重试。
    pub(super) fn settle(&mut self, same: impl FnOnce(&T) -> bool) -> Option<Result<(), T>>
    where
        T: Clone,
    {
        if self.finished { return None; }
        let mut map = self.requests.0.lock().unwrap_or_else(|e| e.into_inner());
        let entry = map.get(&self.key)?;
        if entry.started != self.started || entry.epoch != self.epoch {
            return None;
        }
        if !same(&entry.latest) {
            return Some(Err(entry.latest.clone()));
        }
        map.remove(&self.key);
        self.finished = true;
        Some(Ok(()))
    }

    // 启动期确认宿主不适配时，原子转交尚未派发的请求。新一轮点击已接管则退出。
    pub(super) fn without_host(&mut self) -> Option<T> where T: Clone {
        let epoch = self.epoch?;
        let mut map = self.requests.0.lock().unwrap_or_else(|e| e.into_inner());
        let entry = map.get_mut(&self.key)?;
        if entry.started != self.started || entry.epoch != Some(epoch) { return None; }
        entry.epoch = None;
        self.epoch = None;
        Some(entry.latest.clone())
    }

    pub(super) fn finish(mut self) -> Option<T> {
        self.take()
    }
    fn take(&mut self) -> Option<T> {
        if self.finished { return None; }
        self.finished = true;
        let mut map = self.requests.0.lock().unwrap_or_else(|e| e.into_inner());
        let entry = map.get(&self.key)?;
        if entry.started != self.started || entry.epoch != self.epoch {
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

// 超时仅结束等待。Windows 调用返回前保留名额，防止连续重试堆积线程。
// 旧宿主的调用可能一直不返回。保留总限额，但不阻止新宿主处理用户再次点击。
#[derive(Clone, PartialEq, Eq)]
struct Slot {
    app: String,
    epoch: Option<Instant>,
}
static ACTIVE: Mutex<Vec<Slot>> = Mutex::new(Vec::new());
struct Lease(Slot);
impl Drop for Lease {
    fn drop(&mut self) {
        ACTIVE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|k| k != &self.0);
    }
}

// 区分调用前撤销与 Windows 返回的取消错误，后者不可自动重放。
#[derive(Default)]
pub(super) struct DispatchGate(std::sync::Arc<std::sync::atomic::AtomicBool>);

impl DispatchGate {
    pub(super) fn watch<F: Fn() -> bool + Send + 'static>(&self, current: F)
        -> impl Fn() -> bool + Send + 'static + use<F>
    {
        let rejected = self.0.clone();
        move || {
            if !current() { rejected.store(true, std::sync::atomic::Ordering::Release); }
            !rejected.load(std::sync::atomic::Ordering::Acquire)
        }
    }

    pub(super) fn rejected(&self) -> bool {
        self.0.load(std::sync::atomic::Ordering::Acquire)
    }
}

pub(super) fn bounded<T: Send + 'static>(
    path: &str,
    epoch: Option<Instant>,
    limit: Duration,
    run: impl FnOnce(Instant) -> T + Send + 'static,
) -> Result<T, u32> {
    let deadline = Instant::now() + limit;
    let lease = {
        let mut list = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
        let key = Slot {
            app: path.to_ascii_lowercase(),
            epoch,
        };
        if list.contains(&key) {
            return Err(0x800703E5);
        }
        if list.len() >= 8 {
            return Err(0x800700AA);
        }
        list.push(key.clone());
        Lease(key)
    };
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("luma-activation-com".into())
        .spawn(move || {
            let value = run(deadline);
            drop(lease);
            let _ = tx.send(value);
        })
        .map_err(super::io_hr)?;
    match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        Ok(v) if Instant::now() <= deadline => Ok(v),
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => Err(0x80004005),
        _ => Err(0x800705B4),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cancellation_before_dispatch_preserves_new_click_but_not_old_com_work() {
        use std::sync::atomic::{AtomicU64, Ordering};
        let requests = Requests::default();
        let mut ticket = requests.begin("settings", 1, None).unwrap();
        let seq = std::sync::Arc::new(AtomicU64::new(1));
        let current = seq.clone();
        let gate = DispatchGate::default();
        let check = gate.watch(move || current.load(Ordering::Acquire) == 1);
        assert!(check());
        seq.store(2, Ordering::Release);
        assert!(requests.begin("Settings", 2, None).is_none());
        assert!(!std::thread::spawn(move || check()).join().unwrap());
        assert!(gate.rejected());
        assert_eq!(ticket.settle(|v| *v == 1), Some(Err(2)));
        let next = DispatchGate::default();
        assert!(next.watch(|| true)());
        assert!(!next.rejected());
        assert_eq!(ticket.finish(), Some(2));
    }

    #[test]
    fn confirming_window_observes_only_last_retry_and_never_holds_lock() {
        let requests = Requests::default();
        let ticket = requests.begin("app", 1, None).unwrap();
        let mut visits = vec![];
        let settled = ticket.follow_latest(1, |a,b| a == b, |&seq, repeated, current| {
            visits.push(seq);
            assert!(current());
            if !repeated {
                assert!(requests.begin("APP", 2, None).is_none());
                assert!(requests.begin("app", 3, None).is_none());
                assert!(!current());
            }
            current()
        });
        assert_eq!(visits, vec![1, 3]);
        assert_eq!(settled, Some((3, true)));
        assert!(requests.begin("app", 4, None).is_some());
    }

    #[test]
    fn replacing_host_during_confirmation_cannot_consume_new_ticket() {
        let requests = Requests::default();
        let ticket = requests.begin("app", 1, None).unwrap();
        let mut other = None;
        let result = ticket.follow_latest(1, |a,b| a == b, |_, _, current| {
            other = requests.begin("app", 2, Some(Instant::now()));
            assert!(!current());
        });
        assert!(result.is_none());
        assert_eq!(other.unwrap().finish(), Some(2));
    }

    #[test]
    fn slow_activation_holds_slot_without_delivering_late_result() {
        let (release, wait) = std::sync::mpsc::channel();
        assert_eq!(
            bounded("slow", None, Duration::from_millis(30), move |_| {
                wait.recv().unwrap();
                7
            }),
            Err(0x800705B4)
        );
        assert_eq!(
            bounded("SLOW", None, Duration::from_secs(1), |_| 3),
            Err(0x800703E5)
        );
        assert_eq!(
            bounded("another", None, Duration::from_secs(2), |_| 4),
            Ok(4)
        );
        release.send(()).unwrap();
        let until = Instant::now() + Duration::from_secs(2);
        while ACTIVE.lock().unwrap().iter().any(|k| k.app == "slow") {
            assert!(Instant::now() < until);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(bounded("slow", None, Duration::from_secs(2), |_| 9), Ok(9));
    }
    #[test]
    fn stalled_old_com_call_does_not_block_or_release_new_host() {
        let old = Instant::now();
        let new = old + Duration::from_millis(1);
        let (a, first) = std::sync::mpsc::channel();
        let (b, second) = std::sync::mpsc::channel();
        for (epoch, gate) in [(old, first), (new, second)] {
            assert_eq!(
                bounded("Store", Some(epoch), Duration::from_millis(40), move |_| {
                    gate.recv_timeout(Duration::from_secs(5)).unwrap();
                }),
                Err(0x800705B4)
            );
        }
        a.send(()).unwrap();
        let until = Instant::now() + Duration::from_secs(2);
        while ACTIVE
            .lock()
            .unwrap()
            .iter()
            .any(|k| k.app == "store" && k.epoch == Some(old))
        {
            assert!(Instant::now() < until);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(
            bounded("STORE", Some(new), Duration::from_secs(1), |_| ()),
            Err(0x800703E5)
        );
        b.send(()).unwrap();
    }

    #[test]
    fn unsupported_host_handoff_keeps_one_owner_and_latest_click() {
        let requests = Requests::default();
        let epoch = Some(Instant::now());
        let mut first = requests.begin("app", 1, epoch).unwrap();
        assert!(requests.begin("APP", 2, epoch).is_none());
        assert_eq!(first.without_host(), Some(2));
        assert_eq!(first.without_host(), None);
        assert!(requests.begin("app", 3, None).is_none());
        assert_eq!(first.finish(), Some(3));

        let mut stale = requests.begin("app", 4, epoch).unwrap();
        let next = requests.begin("app", 5, None).unwrap();
        assert_eq!(stale.without_host(), None);
        drop(stale);
        assert_eq!(next.finish(), Some(5));
    }

    #[test]
    fn new_host_does_not_coalesce_with_failed_host() {
        let now = Instant::now();
        let q = Requests::default();
        let old = q.at("a", 1, now, Some(now)).unwrap();
        let next = Some(now + Duration::from_millis(1));
        let new = q.at("A", 2, now, next).unwrap();
        assert_eq!(old.finish(), None);
        assert!(q.begin("a", 3, next).is_none());
        assert_eq!(new.finish(), Some(3));
    }
    #[test]
    fn retry_arriving_during_restore_is_not_swallowed() {
        let q = Requests::default();
        let now = Instant::now();
        let mut first = q.at("Settings", 1, now, None).unwrap();
        assert!(q.begin("settings", 2, None).is_none());
        assert_eq!(first.settle(|v| *v == 1), Some(Err(2)));
        assert!(q.begin("settings", 3, None).is_none());
        assert_eq!(first.settle(|v| *v == 2), Some(Err(3)));
        assert_eq!(first.settle(|v| *v == 3), Some(Ok(())));
        let fresh = q.at("settings", 4, now, None).unwrap();
        assert_eq!(first.settle(|_| true), None);
        drop(first);
        assert_eq!(fresh.finish(), Some(4));
    }

    #[test]
    fn same_app_tracks_last_click_and_other_apps_do_not_wait() {
        let q = Requests::default();
        let a = q.begin("A!main", 1, None).unwrap();
        assert!(q.begin("a!Main", 2, None).is_none());
        assert_eq!(q.begin("A!second", 4, None).unwrap().finish(), Some(4));
        assert_eq!(a.finish(), Some(2));
        assert!(q.begin("A!main", 5, None).is_some());
    }
    #[test]
    fn dropped_worker_releases_ticket_but_old_result_cannot_clear_retry() {
        let now = Instant::now();
        let q = Requests::default();
        drop(q.begin("a", 1, None));
        let a = q.at("a", 2, now, None).unwrap();
        let b = q.at("a", 3, now + Duration::from_secs(51), None).unwrap();
        assert_eq!(a.finish(), None);
        assert!(q.at("a", 4, now + Duration::from_secs(52), None).is_none());
        assert_eq!(b.finish(), Some(4));
    }
}

use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

pub const WM_IMAGES_READY: u32 = WM_APP + 35;
pub type Pixels = (u32, u32, Vec<u8>);
pub type Image = (String, Option<Pixels>);

pub enum Source {
    Thumbnail(i32),
    File,
    Folder,
    Drive(i32),
    GenericFile,
    GenericFolder,
}

pub struct Job {
    pub path: PathBuf,
    pub source: Source,
    pub large: bool,
}

#[derive(Default)]
struct Work {
    generation: u64,
    pending: VecDeque<(String, Job)>,
    ready: VecDeque<Image>,
}

impl Work {
    fn replace_visible(&mut self, frame: &mut VecDeque<(String, Job)>, keys: &HashSet<String>) {
        self.ready.retain(|(key, _)| keys.contains(key));
        frame.retain(|(key, _)| !self.ready.iter().any(|(k, _)| k == key));
        std::mem::swap(&mut self.pending, frame);
    }

    fn complete(&mut self, generation: u64, image: Image) -> bool {
        if generation != self.generation {
            return false;
        }
        self.pending.retain(|(k, _)| *k != image.0);
        self.ready.push_back(image);
        true
    }

    fn next(&mut self, limit: usize) -> Option<(u64, String, Job)> {
        if self.ready.len() >= limit {
            return None;
        }
        self.pending.pop_front().map(|(key, job)| (self.generation, key, job))
    }
}

#[derive(Default)]
pub struct Queue {
    work: Arc<Mutex<Work>>,
    wake: Option<mpsc::SyncSender<()>>,
    frame: VecDeque<(String, Job)>,
    keys: HashSet<String>,
}

impl Queue {
    pub fn request(&mut self, key: String, job: Job) {
        if self.frame.len() < 128 && self.keys.insert(key.clone()) {
            self.frame.push_back((key, job));
        }
    }

    pub fn reset(&mut self) {
        self.frame.clear();
        self.keys.clear();
        let mut work = self.work.lock().unwrap_or_else(|e| e.into_inner());
        work.generation = work.generation.wrapping_add(1);
        work.pending.clear();
        work.ready.clear();
    }

    pub fn pop(&self) -> Option<Image> {
        self.work.lock().unwrap_or_else(|e| e.into_inner()).ready.pop_front()
    }

    // 每次绘制后只保留当前视口未命中的任务。
    pub fn publish(&mut self, hwnd: HWND, name: &'static str, limit: usize, load: fn(Job) -> Option<Pixels>) -> bool {
        let (pending, ready) = {
            let mut work = self.work.lock().unwrap_or_else(|e| e.into_inner());
            work.replace_visible(&mut self.frame, &self.keys);
            (!work.pending.is_empty(), !work.ready.is_empty())
        };
        self.keys.clear();
        self.frame.clear();
        if pending {
            if self.wake.is_none() {
                self.start(hwnd.0 as isize, name, limit, load);
            }
            if let Some(tx) = &self.wake {
                let _ = tx.try_send(());
            }
        }
        ready
    }

    fn start(&mut self, hwnd: isize, name: &'static str, limit: usize, load: fn(Job) -> Option<Pixels>) {
        let work = Arc::clone(&self.work);
        let (tx, rx) = mpsc::sync_channel(1);
        let thread = std::thread::Builder::new().name(name.into()).spawn(move || {
            use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
            let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok() };
            let trace = std::env::var_os("LUMA_LOCATION_PROBE").is_some();
            while rx.recv().is_ok() {
                loop {
                    let next = work.lock().unwrap_or_else(|e| e.into_inner()).next(limit);
                    let Some((generation, key, job)) = next else { break };
                    let start = std::time::Instant::now();
                    let image = load(job);
                    if trace && start.elapsed().as_millis() >= 16 {
                        tracing::info!(worker = name, ms = start.elapsed().as_millis() as u64, "image_probe");
                    }
                    let notify = {
                        let mut work = work.lock().unwrap_or_else(|e| e.into_inner());
                        let empty = work.ready.is_empty();
                        work.complete(generation, (key, image)) && empty
                    };
                    if notify {
                        unsafe {
                            let _ = PostMessageW(Some(HWND(hwnd as *mut _)), WM_IMAGES_READY, WPARAM(0), LPARAM(0));
                        }
                    }
                }
            }
            if com {
                unsafe { CoUninitialize(); }
            }
        });
        if thread.is_ok() {
            self.wake = Some(tx);
        } else {
            tracing::warn!(worker = name, "image_worker_unavailable");
        }
    }
}

impl Drop for Queue {
    fn drop(&mut self) {
        self.reset();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job() -> Job {
        Job { path: PathBuf::new(), large: true, source: Source::Drive(64) }
    }

    #[test]
    fn reused_letter_rejects_old_drive_icon_even_if_extraction_is_in_flight() {
        let mut queue = Queue::default();
        let key = "drive_icon:L:X:".to_owned();
        queue.work.lock().unwrap().pending.push_back((key.clone(), job()));
        let (old, _, _) = queue.work.lock().unwrap().next(4).unwrap();
        queue.reset();
        let mut work = queue.work.lock().unwrap();
        assert!(!work.complete(old, (key.clone(), None)));
        assert!(work.ready.is_empty());
        assert!(work.complete(old + 1, (key, None)));
    }

    #[test]
    fn moving_viewport_replaces_backlog_without_decoding_ready_items_twice() {
        let mut work = Work::default();
        work.pending.push_back(("old".into(), job()));
        work.complete(0, ("stale".into(), None));
        work.complete(0, ("same".into(), None));
        let mut frame = VecDeque::from([("same".into(), job()), ("new".into(), job())]);
        let keys = HashSet::from(["same".to_string(), "new".to_string()]);
        work.replace_visible(&mut frame, &keys);
        assert_eq!(work.ready.pop_front().unwrap().0, "same");
        assert!(work.ready.is_empty());
        assert_eq!(work.next(1).unwrap().1, "new");
        assert!(work.next(1).is_none());
    }

    #[test]
    fn visible_jobs_deduplicate_and_stop_when_uploads_fall_behind() {
        let mut queue = Queue::default();
        for _ in 0..2 {
            queue.request("A".into(), job());
        }
        queue.request("B".into(), job());
        assert_eq!(queue.frame.len(), 2);
        let mut work = Work { pending: queue.frame.drain(..).collect(), ..Default::default() };
        assert!(work.complete(0, ("A".into(), None)));
        assert!(work.next(1).is_none());
        assert_eq!(work.next(2).unwrap().1, "B");
    }
}

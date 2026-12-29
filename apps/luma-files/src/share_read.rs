use super::*;
use file_engine::{DirectoryPage, Request};
use std::time::Instant;

type Key = (u64, PaneId);
type Destination = (LocationRef, Option<PathBuf>);

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "VMware shared folder fixture"]
    fn guest_share_interruption_is_scoped_to_the_failed_page() {
        let path = std::env::var("LUMA_GUEST_SHARE").unwrap();
        assert!(path.starts_with(r"\\vmware-host\Shared Folders\Luma\"));
        let browser = Browser::start().unwrap();
        let key = (81, PaneId::Right);
        let mut load = Load::start(&browser, 37, &path, None, ListOptions::default()).unwrap();
        let mut next = 1;
        let (mut locations, mut watches) = (HashMap::new(), HashMap::new());
        let events = std::cell::RefCell::new(vec![]);
        let deadline = Instant::now() + Duration::from_secs(10);
        while !load.appended {
            assert!(Instant::now() < deadline);
            assert!(load.poll(key, &browser, &mut next, &mut locations, &mut watches,
                |e| events.borrow_mut().push(e)));
            std::thread::yield_now();
        }
        load.fail(key, "断线".into(), |e| events.borrow_mut().push(e));
        let mut events = events.into_inner().into_iter();
        let mut pane = crate::state::PaneState::new(path);
        let mut source = crate::state::PaneState::new(&pane.current_path);
        source.scroll_y = 120.;
        crate::handoff::Snapshot::capture(&source).queue(&mut pane);
        match events.next().unwrap() {
            WorkerEvent::PaneLoaded { entries, done: false, error: None, .. } => pane.entries = entries,
            _ => panic!("missing first page"),
        }
        match events.next().unwrap() {
            WorkerEvent::PanePageAppended { tab_id: 81, req_gen: 37, pane: PaneId::Right,
                done: true, error: Some(reason), entries, .. } => {
                assert!(entries.is_empty());
                pane.finish_listing_page(true, Some(reason));
            }
            _ => panic!("missing scoped interruption"),
        }
        assert!(events.next().is_none());
        crate::handoff::Snapshot::restore(&mut pane);
        assert!(pane.partial_listing());
        assert_eq!(pane.scroll_y, 0.);
        assert_eq!(pane.entries.len(), 40);
    }

    #[test]
    #[ignore = "VMware shared folder fixture"]
    fn guest_share_pages_are_complete_after_cancel_and_retry() {
        let path = std::env::var("LUMA_GUEST_SHARE").unwrap();
        assert!(path.starts_with(r"\\vmware-host\Shared Folders\Luma\"));
        let browser = Browser::start().unwrap();
        let target = format!(r"{path}\item-045.txt");
        let start = |generation| {
            Load::start(
                &browser,
                generation,
                &path,
                Some(target.clone()),
                ListOptions::default(),
            )
            .unwrap()
        };
        drop(start(1));
        let mut load = start(2);
        let key = (81, PaneId::Left);
        let (mut locs, mut watches) = (HashMap::new(), HashMap::new());
        let mut next = 1;
        let events = std::cell::RefCell::new(vec![]);
        let deadline = Instant::now() + Duration::from_secs(10);
        while load.poll(key, &browser, &mut next, &mut locs, &mut watches, |e| {
            events.borrow_mut().push(e)
        }) {
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
        let mut names = std::collections::HashSet::new();
        let mut pages = 0;
        for e in events.into_inner() {
            let rows = match e {
                WorkerEvent::PaneLoaded {
                    req_gen: 2,
                    done: false,
                    entries,
                    select_file,
                    error: None,
                    ..
                } => {
                    assert_eq!(select_file, Some(target.clone()));
                    assert_eq!(entries.len(), 40);
                    entries
                }
                WorkerEvent::PanePageAppended {
                    req_gen: 2,
                    entries,
                    done: true,
                    error: None,
                    ..
                } => entries,
                other => panic!("unexpected share event: {other:?}"),
            };
            pages += 1;
            for row in rows {
                assert!(names.insert(row.name));
            }
        }
        assert_eq!(pages, 2);
        assert_eq!(names.len(), 65);
        assert!(names.contains("item-045.txt"));
        assert!(locs.contains_key(&key) && watches.contains_key(&key));

        for interrupted in [true, false] {
            let mut refresh = start(3);
            refresh.keep_visible_until_complete();
            let received = std::cell::RefCell::new(vec![]);
            let deadline = Instant::now() + Duration::from_secs(10);
            while refresh.poll(key, &browser, &mut next, &mut locs, &mut watches, |e| received.borrow_mut().push(e)) {
                assert!(Instant::now() < deadline);
                assert!(received.borrow().is_empty());
                if interrupted && refresh.refresh.as_ref().unwrap().len() == 40 {
                    refresh.fail(key, "断线".into(), |e| received.borrow_mut().push(e));
                    break;
                }
                std::thread::yield_now();
            }
            let mut events = received.into_inner();
            assert_eq!(events.len(), 1);
            match events.pop().unwrap() {
                WorkerEvent::PaneLoaded { entries, done: true, error, select_file, .. } => {
                    assert_eq!(error.is_some(), interrupted);
                    assert_eq!(entries.len(), if interrupted { 0 } else { 65 });
                    if !interrupted { assert_eq!(select_file, Some(target.clone())); }
                }
                _ => panic!("refresh must produce one scoped result"),
            }
        }
    }
}
enum Stage {
    Opening(Request<Destination>),
    Listing(LocationRef, Request<DirectoryPage>),
}

pub(super) struct Load {
    generation: u64,
    path: String,
    selected: Option<String>,
    options: ListOptions,
    stage: Stage,
    started: Instant,
    appended: bool,
    refresh: Option<Vec<FileRow>>,
    watch: Option<WatchSubscription>,
}

impl Load {
    pub(super) fn start(
        browser: &Browser,
        generation: u64,
        path: &str,
        selected: Option<String>,
        options: ListOptions,
    ) -> Result<Self, Error> {
        let open = browser.resolve_share(path.into(), selected.map(PathBuf::from))?;
        Ok(Self {
            generation,
            path: path.into(),
            selected: None,
            options,
            stage: Stage::Opening(open),
            started: Instant::now(),
            appended: false,
            refresh: None,
            watch: None,
        })
    }

    pub(super) fn keep_visible_until_complete(&mut self) {
        self.refresh = Some(Vec::new());
    }

    fn fail(&self, (tab_id, pane): Key, message: String, send: impl Fn(WorkerEvent)) {
        let req_gen = self.generation;
        let path = self.path.clone();
        if self.appended {
            send(WorkerEvent::PanePageAppended {
                tab_id,
                pane,
                req_gen,
                path,
                entries: vec![],
                done: true,
                error: Some(message),
            });
        } else {
            send(WorkerEvent::PaneLoaded {
                tab_id,
                pane,
                req_gen,
                path,
                entries: vec![],
                done: true,
                select_file: None,
                error: Some(message),
            });
        }
    }

    // 每轮只收一页，避免大共享目录连续回包时饿死本地命令。
    pub(super) fn poll(
        &mut self,
        key: Key,
        browser: &Browser,
        next: &mut u64,
        locations: &mut HashMap<Key, LocationRef>,
        watches: &mut HashMap<Key, WatchSubscription>,
        send: impl Fn(WorkerEvent),
    ) -> bool {
        let (tab_id, pane) = key;
        let req_gen = self.generation;
        let started = self.started;
        let elapsed = started.elapsed();
        let opening = matches!(self.stage, Stage::Opening(_));
        let timeout = elapsed
            >= Duration::from_secs(if opening {
                8
            } else if self.appended {
                10
            } else {
                20
            });
        let result = (|| -> Result<bool, Error> {
            let (loc, cursor, limit) = match &self.stage {
                Stage::Opening(request) => {
                    let Some((loc, selected)) = request.try_result()? else {
                        return Ok(false);
                    };
                    self.path = loc.path().to_string_lossy().into_owned();
                    self.selected = selected.map(|p| p.to_string_lossy().into_owned());
                    self.watch = browser.watch_location(loc.clone(), None).ok();
                    (loc, None, 40)
                }
                Stage::Listing(loc, request) => {
                    let Some(page) = request.try_result()? else {
                        return Ok(false);
                    };
                    let mut entries = directory_rows(loc, page.entries);
                    let done = page.next_cursor.is_none();
                    // 同目录重读时保留旧列表，避免首屏截短列表导致选中项和滚动位置跳动。
                    if let Some(buffer) = self.refresh.as_mut() {
                        buffer.append(&mut entries);
                        if done {
                            entries = std::mem::take(buffer);
                        }
                    }
                    if self.refresh.is_none() || done {
                        let path = self.path.clone();
                        if self.appended {
                            send(WorkerEvent::PanePageAppended {
                                tab_id,
                                pane,
                                req_gen,
                                path,
                                entries,
                                done,
                                error: None,
                            });
                        } else {
                            locations.insert(key, loc.clone());
                            send(WorkerEvent::PaneLoaded {
                                tab_id,
                                pane,
                                req_gen,
                                path,
                                entries,
                                done,
                                select_file: self.selected.take(),
                                error: None,
                            });
                            self.appended = true;
                        }
                        if done {
                            return Ok(true);
                        }
                    }
                    (loc.clone(), page.next_cursor, 1000)
                }
            };
            let id = *next;
            *next += 1;
            let request = browser.list_entries(id, loc.clone(), self.options, cursor, limit)?;
            self.stage = Stage::Listing(loc, request);
            self.started = Instant::now();
            Ok(false)
        })();
        match result {
            Ok(false) if !timeout || self.started != started => return true,
            Ok(false) => self.fail(key, "共享响应超时，请检查网络后按 F5 重试".into(), send),
            Err(ref e) => self.fail(key, friendly_error(e), send),
            Ok(true) => {}
        }
        if self.appended
            && let Some(watch) = self.watch.take()
        {
            watches.insert(key, watch);
        }
        tracing::debug!(target: "luma_files::network", req_gen, opening,
            elapsed_ms = elapsed.as_millis() as u64, complete = matches!(result, Ok(true)), "共享目录读取结束");
        false
    }

    pub(super) fn generation(&self) -> u64 {
        self.generation
    }
}

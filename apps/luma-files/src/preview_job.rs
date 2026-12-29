use super::*;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, TryRecvError};
use std::time::Instant;

type Work = Box<dyn FnOnce(&AtomicBool) -> Option<PreviewContentUi> + Send>;

// 窗口只有一个可见预览。驱动卡住时留一个替换名额，不为每次切换排队。
#[derive(Default)]
pub(super) struct Queue {
    local: Arc<AtomicUsize>,
    remote: Arc<AtomicUsize>,
    current: Option<Job>,
    last_share: Option<Instant>,
}

struct Job {
    epoch: Arc<AtomicU64>,
    generation: u64,
    remote: bool,
    started: Instant,
    settle: bool,
    cancel: Arc<AtomicBool>,
    work: Option<Work>,
    reply: Option<mpsc::Receiver<PreviewContentUi>>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

struct Permit(Arc<AtomicUsize>);
impl Drop for Permit {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Release);
    }
}

fn on_share(path: &Path) -> bool {
    if let Some((archive, _)) = crate::state::parse_archive_virtual_path(&path.to_string_lossy()) {
        Browser::is_share_path(Path::new(&archive))
    } else {
        Browser::is_share_path(path)
    }
}

impl Queue {
    pub(super) fn pending(&self) -> bool {
        self.current.is_some()
    }

    pub(super) fn start(
        &mut self,
        browser: Browser,
        epoch: Arc<AtomicU64>,
        req_gen: u64,
        archive_folder: bool,
        path: PathBuf,
        pdf_page: u16,
        max_edge: u32,
    ) {
        self.replace(
            epoch.clone(),
            req_gen,
            on_share(&path),
            Box::new(move |cancel| {
                render(
                    browser,
                    epoch,
                    req_gen,
                    archive_folder,
                    path,
                    pdf_page,
                    max_edge,
                    cancel,
                )
            }),
        );
    }

    fn replace(&mut self, epoch: Arc<AtomicU64>, generation: u64, remote: bool, work: Work) {
        // 单次点选立即读。连续移动时等选区短暂停稳，避免反复打开网络文件。
        let now = Instant::now();
        let settle = remote
            && self
                .last_share
                .is_some_and(|last| now.duration_since(last) < Duration::from_millis(150));
        self.last_share = remote.then_some(now);
        self.current = Some(Job {
            epoch,
            generation,
            remote,
            started: now,
            settle,
            cancel: Arc::default(),
            work: Some(work),
            reply: None,
        });
    }

    pub(super) fn poll(&mut self) -> Option<WorkerEvent> {
        let job = self.current.as_mut()?;
        let req_gen = job.generation;
        let remote = job.remote;
        if job.epoch.load(Ordering::Acquire) != req_gen {
            self.current = None;
            return None;
        }
        let elapsed = job.started.elapsed();
        let preview = if elapsed >= Duration::from_secs(12) {
            tracing::debug!(target:"luma_files::pages", req_gen, remote, queued=job.work.is_some(), "preview_timeout");
            PreviewContentUi::Unavailable(if remote {
                "网络预览超时，请检查连接后重新选择文件".into()
            } else {
                "预览超时，请重新选择或使用默认应用打开".into()
            })
        } else {
            if job.work.is_some() {
                if job.settle && elapsed < Duration::from_millis(80) {
                    return None;
                }
                let active = if remote { &self.remote } else { &self.local };
                // 只有引擎线程能增加计数，工作线程只负责归还。
                if active.load(Ordering::Acquire) >= 2 {
                    return None;
                }
                let work = job.work.take()?;
                active.fetch_add(1, Ordering::Relaxed);
                let permit = Permit(active.clone());
                let cancel = job.cancel.clone();
                let (tx, rx) = mpsc::channel();
                job.reply = Some(rx);
                let _ = std::thread::Builder::new()
                    .name("luma-preview-read".into())
                    .spawn(move || {
                        let _permit = permit;
                        if !cancel.load(Ordering::Acquire)
                            && let Some(content) = work(&cancel)
                        {
                            let _ = tx.send(content);
                        }
                    });
            }
            match job.reply.as_ref()?.try_recv() {
                Ok(p) => p,
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => {
                    PreviewContentUi::Unavailable("无法生成预览，请重试".into())
                }
            }
        };
        tracing::debug!(target:"luma_files::pages", req_gen, remote, elapsed_ms=elapsed.as_millis() as u64, "preview_finished");
        self.current = None;
        Some(WorkerEvent::PreviewReady { req_gen, preview })
    }
}

fn wait_preview<T>(
    request: file_engine::Request<T>,
    stale: &impl Fn() -> bool,
    timeout: Duration,
) -> Result<Option<T>, Error> {
    let start = std::time::Instant::now();
    loop {
        if stale() {
            tracing::debug!(target:"luma_files::pages","取消旧预览");
            return Err(Error::Cancelled);
        }
        let remaining = timeout.saturating_sub(start.elapsed());
        if remaining.is_zero() {
            return Ok(None);
        }
        let value = request.wait(remaining.min(Duration::from_millis(24)))?;
        if value.is_some() {
            return Ok(value);
        }
    }
}

fn render(
    browser: Browser,
    epoch: Arc<AtomicU64>,
    req_gen: u64,
    archive_folder: bool,
    path: PathBuf,
    pdf_page: u16,
    max_edge: u32,
    cancelled: &AtomicBool,
) -> Option<PreviewContentUi> {
    let stale = || cancelled.load(Ordering::Acquire) || epoch.load(Ordering::Acquire) != req_gen;
    if stale() {
        return None;
    }
    let mut _cache = None;
    let path = if let Some((archive, member)) =
        crate::state::parse_archive_virtual_path(&path.to_string_lossy())
    {
        if archive_folder {
            let preview = match super::super::list_archive_virtual_dir(&archive, &member) {
                Ok(rows) => {
                    let folder_count = rows.iter().filter(|row| row.is_dir).count();
                    PreviewContentUi::Folder {
                        folder_count,
                        file_count: rows.len() - folder_count,
                        partial: false,
                        preview_entries: rows
                            .into_iter()
                            .take(22)
                            .map(|row| (row.name, row.is_dir))
                            .collect(),
                    }
                }
                Err(message) => PreviewContentUi::Unavailable(message),
            };
            return Some(preview);
        }
        match super::super::extract_archive_member_to_new_cache(&archive, &member, "preview") {
            Ok((real, dir)) => {
                _cache = Some(super::super::PreviewCache(dir));
                real
            }
            Err(message) => {
                return Some(PreviewContentUi::Unavailable(message));
            }
        }
    } else {
        path
    };
    if stale() {
        return None;
    }
    if path.is_dir() {
        let mut folder_count = 0usize;
        let mut file_count = 0usize;
        let mut preview_entries: Vec<(String, bool)> = Vec::new();
        let mut partial = false;
        match std::fs::read_dir(&path) {
            Err(e) => {
                return Some(PreviewContentUi::Unavailable(format!(
                    "无法读取文件夹 · {e}"
                )));
            }
            Ok(rd) => {
                for (index, item) in rd.take(5001).enumerate() {
                    if stale() {
                        break;
                    }
                    if index == 5000 {
                        partial = true;
                        break;
                    }
                    let Ok(entry) = item else {
                        partial = true;
                        continue;
                    };
                    let Ok(kind) = entry.file_type() else {
                        partial = true;
                        continue;
                    };
                    let is_d = kind.is_dir();
                    if is_d {
                        folder_count += 1;
                    } else {
                        file_count += 1;
                    }
                    if preview_entries.len() < 40 {
                        preview_entries
                            .push((entry.file_name().to_string_lossy().into_owned(), is_d));
                    }
                }
            }
        }
        if stale() {
            return None;
        }
        preview_entries.sort_by(|a, b| {
            b.1.cmp(&a.1)
                .then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase()))
        });
        preview_entries.truncate(22);
        return Some(PreviewContentUi::Folder {
            folder_count,
            file_count,
            partial,
            preview_entries,
        });
    }
    let extension = path
        .extension()
        .and_then(|v| v.to_str())
        .unwrap_or_default()
        .to_owned();
    let target = match browser
        .resolve_file_target(path)
        .and_then(|r| wait_preview(r, &stale, Duration::from_secs(2)))
    {
        Ok(Some(t)) => t,
        _ if stale() => return None,
        _ => {
            return Some(PreviewContentUi::Unavailable(
                "无法读取该文件预览。".to_string(),
            ));
        }
    };
    match browser
        .preview(target, PreviewOptions { max_edge, pdf_page })
        .and_then(|r| wait_preview(r, &stale, Duration::from_secs(5)))
    {
        _ if stale() => return None,
        Ok(Some(Preview::Text { text, truncated })) => {
            return Some(PreviewContentUi::Text { text, truncated });
        }
        Ok(Some(Preview::Table {
            sheet,
            sheet_index,
            sheet_count,
            rows,
            truncated,
        })) => {
            return Some(PreviewContentUi::Table {
                sheet,
                sheet_index,
                sheet_count,
                rows: std::sync::Arc::new(rows),
                truncated,
            });
        }
        Ok(Some(Preview::Archive {
            entries,
            total_entries,
        })) => {
            let names = entries.into_iter().take(24).map(|e| e.name).collect();
            return Some(PreviewContentUi::Archive {
                entries: names,
                total_entries,
            });
        }
        Ok(Some(Preview::Media { mime_type, size })) => {
            return Some(PreviewContentUi::Media {
                mime_type: mime_type.to_string(),
                size_bytes: size,
            });
        }
        Ok(Some(Preview::Png {
            width,
            height,
            bytes,
            embedded_thumbnail,
            pdf_page_count,
        })) => {
            return Some(PreviewContentUi::Image {
                width,
                height,
                png_bytes: bytes,
                embedded_thumbnail,
                pdf_page,
                pdf_page_count,
            });
        }
        Err(e) => {
            let raw_msg = friendly_error(&e);
            let photoshop =
                extension.eq_ignore_ascii_case("psd") || extension.eq_ignore_ascii_case("psb");
            let msg = if photoshop && matches!(e, Error::InvalidRecord) {
                "无法读取 Photoshop 文档，文件可能已损坏或未保存完整。".to_string()
            } else if photoshop && matches!(e, Error::PreviewTooLarge) {
                "合并画面超出预览上限，且没有可用的缩略图。请使用“打开方式”查看。".to_string()
            } else if matches!(e, Error::PreviewUnavailable) {
                file_engine::preview::preview_unavailable_hint(&extension).to_owned()
            } else if matches!(e, Error::Unsupported)
                || raw_msg.contains("占位符")
                || raw_msg.contains("虚拟位置")
            {
                "不支持预览该文件".to_string()
            } else {
                raw_msg
            };
            return Some(PreviewContentUi::Unavailable(msg));
        }
        Ok(None) => {
            return Some(PreviewContentUi::Unavailable(
                "生成预览超时，请重试或使用默认应用打开。".into(),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn finish(queue: &mut Queue, generation: u64) -> PreviewContentUi {
        let deadline = Instant::now() + Duration::from_secs(4);
        loop {
            if let Some(event) = queue.poll() {
                match event {
                    WorkerEvent::PreviewReady { req_gen, preview } if req_gen == generation => {
                        return preview;
                    }
                    _ => panic!("stale preview"),
                }
            }
            assert!(queue.pending() && Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(4));
        }
    }

    #[test]
    fn share_burst_reads_first_and_last_only() {
        let mut queue = Queue::default();
        let epoch = Arc::new(AtomicU64::new(1));
        let calls = Arc::new(Mutex::new(Vec::new()));
        for n in 1..=15 {
            epoch.store(n, Ordering::Release);
            if n > 1 {
                queue.last_share = Some(Instant::now());
            }
            let hits = calls.clone();
            queue.replace(
                epoch.clone(),
                n,
                true,
                Box::new(move |_| {
                    hits.lock().unwrap().push(n);
                    Some(PreviewContentUi::Text {
                        text: n.to_string(),
                        truncated: false,
                    })
                }),
            );
            if n == 1 {
                assert!(!queue.current.as_ref().unwrap().settle);
                let _ = finish(&mut queue, n);
            } else {
                assert!(queue.poll().is_none());
                assert!(queue.current.as_ref().unwrap().work.is_some());
            }
        }
        queue.current.as_mut().unwrap().started -= Duration::from_millis(85);
        assert!(matches!(finish(&mut queue,15),PreviewContentUi::Text{text,..} if text=="15"));
        assert_eq!(*calls.lock().unwrap(), [1, 15]);
    }

    #[test]
    fn blocked_share_keeps_only_latest_and_local_still_renders() {
        let mut queue = Queue::default();
        let epoch = Arc::new(AtomicU64::new(0));
        let mut locks = vec![];
        for n in 1..=2 {
            epoch.store(n, Ordering::Release);
            let (tx, rx) = mpsc::channel::<()>();
            let (started, ready) = mpsc::channel();
            locks.push(tx);
            queue.replace(
                epoch.clone(),
                n,
                true,
                Box::new(move |_| {
                    started.send(()).unwrap();
                    let _ = rx.recv_timeout(Duration::from_secs(10));
                    Some(PreviewContentUi::Unavailable("旧结果".into()))
                }),
            );
            assert!(queue.poll().is_none());
            if n == 2 {
                queue.current.as_mut().unwrap().started -= Duration::from_millis(100);
                assert!(queue.poll().is_none());
            }
            ready.recv_timeout(Duration::from_secs(2)).unwrap();
        }
        let hits = Arc::new(AtomicUsize::new(0));
        for n in 3..103 {
            epoch.store(n, Ordering::Release);
            let calls = hits.clone();
            queue.replace(
                epoch.clone(),
                n,
                true,
                Box::new(move |_| {
                    calls.fetch_add(1, Ordering::Relaxed);
                    None
                }),
            );
            assert!(queue.poll().is_none());
        }
        assert_eq!(queue.remote.load(Ordering::Acquire), 2);
        queue.current.as_mut().unwrap().started -= Duration::from_secs(13);
        assert!(
            matches!(finish(&mut queue,102),PreviewContentUi::Unavailable(s) if s.contains("网络预览超时"))
        );
        epoch.store(103, Ordering::Release);
        queue.replace(
            epoch.clone(),
            103,
            false,
            Box::new(|_| {
                Some(PreviewContentUi::Text {
                    text: "本地".into(),
                    truncated: false,
                })
            }),
        );
        assert!(matches!(finish(&mut queue,103), PreviewContentUi::Text{text,..} if text=="本地"));
        drop(locks);
        epoch.store(104, Ordering::Release);
        queue.replace(
            epoch.clone(),
            104,
            true,
            Box::new(|_| {
                Some(PreviewContentUi::Text {
                    text: "恢复".into(),
                    truncated: false,
                })
            }),
        );
        assert!(matches!(finish(&mut queue,104),PreviewContentUi::Text{text,..} if text=="恢复"));
        assert_eq!(hits.load(Ordering::Acquire), 0);
        assert!(!queue.pending());
        assert!(on_share(Path::new(
            r"archive://\\server\photos\album.zip!/a.jpg"
        )));
    }

    #[test]
    #[ignore = "固定客机共享目录与本地预览"]
    fn guest_preview_reads_shared_and_local_files() {
        let remote = PathBuf::from(std::env::var_os("LUMA_GUEST_SHARE").unwrap());
        assert!(remote.starts_with(r"\\vmware-host\Shared Folders\Luma"));
        let local = PathBuf::from(std::env::var_os("LUMA_OPS_LAB").unwrap()).join("here.txt");
        std::fs::write(&local, "local-113").unwrap();
        let browser = Browser::start().unwrap();
        let mut queue = Queue::default();
        let epoch = Arc::new(AtomicU64::new(1));
        for (index, path) in [
            remote.clone(),
            remote.join("sample.txt"),
            local,
            remote.join("sample.txt"),
        ]
        .into_iter()
        .enumerate()
        {
            let generation = index as u64 + 1;
            epoch.store(generation, Ordering::Release);
            let started = Instant::now();
            queue.start(
                browser.clone(),
                epoch.clone(),
                generation,
                false,
                path,
                0,
                800,
            );
            assert_eq!(queue.current.as_ref().unwrap().remote, index != 2);
            match finish(&mut queue, generation) {
                PreviewContentUi::Folder {
                    file_count: 1,
                    partial: false,
                    ..
                } if index == 0 => (),
                PreviewContentUi::Text { text, .. } => assert_eq!(
                    text,
                    if index == 2 {
                        "local-113"
                    } else {
                        "remote-113"
                    }
                ),
                PreviewContentUi::Unavailable(s) => panic!("{s}"),
                _ => panic!("unexpected content"),
            }
            println!("preview {index} {} ms", started.elapsed().as_millis());
        }
    }
}

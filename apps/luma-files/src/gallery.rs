use super::{FileRow, picture, query_row, safe_local, visible};
use std::{
    collections::{BTreeMap, HashSet},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{Instant, SystemTime},
};
use windows::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;

static EPOCH: AtomicU64 = AtomicU64::new(0);
pub(crate) fn invalidate() {
    EPOCH.fetch_add(1, Ordering::Relaxed);
}
struct Watch(file_engine::WatchSubscription);
impl Watch {
    fn new(path: &Path) -> Option<Self> {
        let sub = file_engine::watch_tree(path.to_owned()).ok()?;
        matches!(sub.wait(std::time::Duration::from_millis(250)),Ok(Some(event)) if event.change==file_engine::DirectoryChange::Ready).then_some(Self(sub))
    }
}

// 来源保留离线目录，身份校验只在工作区线程进行。
#[derive(PartialEq, Eq)]
enum SourceState {
    Offline,
    Online(Option<crate::fulltext::RootId>),
}

fn source_state(path: &Path) -> SourceState {
    use windows::{core::HSTRING, Win32::Storage::FileSystem::GetDriveTypeW};
    if !safe_local(path) || path.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
        return SourceState::Offline;
    }
    let root = path.ancestors().last().unwrap_or(path);
    let drive = unsafe { GetDriveTypeW(&HSTRING::from(root.as_os_str())) };
    if !matches!(drive, 2 | 3 | 5 | 6) || !visible_directory(path) {
        return SourceState::Offline;
    }
    SourceState::Online(crate::fulltext::directory_identity(path))
}

fn config_stamp() -> Option<(SystemTime, u64)> {
    let meta = crate::config::folder_views_path().metadata().ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

fn custom_roots() -> Vec<String> {
    crate::config::load_folder_views().quick.gallery_roots
}

struct Sources {
    paths: Vec<(PathBuf, SourceState)>,
    custom: Vec<String>,
    stamp: Option<(SystemTime, u64)>,
    next: usize,
    dirty: bool,
}

impl Sources {
    fn read(mut paths: Vec<PathBuf>) -> Self {
        let stamp = config_stamp();
        let custom = custom_roots();
        paths.extend(custom.iter().map(PathBuf::from));
        paths.retain(|p| safe_local(p));
        paths.sort();
        paths.dedup();
        let paths = paths.into_iter().map(|p| {
            let state = source_state(&p);
            (p, state)
        }).collect();
        Self { paths, custom, stamp, next: 0, dirty: false }
    }

    fn changed(&mut self) -> bool {
        if self.dirty { return true; }
        let stamp = config_stamp();
        if self.stamp != stamp {
            self.stamp = stamp;
            self.dirty = self.custom != custom_roots();
        }
        if !self.paths.is_empty() {
            let (path, old) = &self.paths[self.next];
            self.next = (self.next + 1) % self.paths.len();
            self.dirty |= source_state(path) != *old;
        }
        if self.dirty {
            tracing::debug!(target:"luma_files::gallery",sources=self.paths.len(),"sources_changed");
        }
        self.dirty
    }
}

// 工作区线程只发变更提示，不在无图库窗口时扫描磁盘。
pub(crate) fn needs_refresh() -> bool {
    CACHE.with(|slot| {
        let mut cache = slot.borrow_mut();
        let Some(c) = cache.as_mut() else {
            return false;
        };
        if c.touched.elapsed().as_secs() >= 630 {
            *cache = None;
            return false;
        }
        if c.notified.is_some_and(|t| t.elapsed().as_secs() < 3) {
            return false;
        }
        if c.epoch != EPOCH.load(Ordering::Relaxed) || c.sources.changed()
            || c.started.elapsed().as_secs() >= 600 || c.watches.iter().any(|w| w.0.has_changes()) {
            c.notified = Some(Instant::now());
            true
        } else {
            false
        }
    })
}

fn visible_directory(path: &Path) -> bool {
    path.ancestors().filter(|p| p.parent().is_some()).all(|p| {
        p.symlink_metadata()
            .is_ok_and(|m| m.is_dir() && visible(&m))
    })
}

struct Photo {
    path: PathBuf,
    modified: Option<SystemTime>,
    created: Option<SystemTime>,
    len: u64,
    date: u64,
}
impl Photo {
    fn read(
        path: PathBuf,
        meta: &std::fs::Metadata,
        previous: Option<(Option<SystemTime>, Option<SystemTime>, u64, u64)>,
    ) -> Self {
        let modified = meta.modified().ok();
        let created = meta.created().ok();
        let len = meta.len();
        let date = previous
            .filter(|v| (v.0, v.1, v.2) == (modified, created, len))
            .map(|v| v.3)
            .or_else(|| taken(&path))
            .unwrap_or_else(|| {
                modified
                    .and_then(crate::search_expr::local)
                    .map_or(0, |(y, m, d)| (y * 10000 + m * 100 + d) * 1000000)
            });
        Photo {
            path,
            modified,
            created,
            len,
            date,
        }
    }
    fn row(&self) -> Option<FileRow> {
        Some(query_row(
            self.path.parent()?,
            self.path.file_name()?.to_str()?.into(),
            false,
            false,
            Some(self.len),
            self.modified,
            self.created,
        ))
    }
    fn month(&self) -> u32 {
        (self.date / 100000000) as u32
    }
}
struct Catalog {
    sources: Sources,
    roots: Vec<PathBuf>,
    photos: Vec<Photo>,
    months: BTreeMap<u32, std::ops::Range<usize>>,
    watches: Vec<Watch>,
    dirs: HashSet<PathBuf>,
    touched: Instant,
    notified: Option<Instant>,
    last_scan: usize,
    epoch: u64,
    started: Instant,
}
thread_local! {static CACHE:std::cell::RefCell<Option<Catalog>>=const{std::cell::RefCell::new(None)};}
impl Catalog {
    fn refresh(&mut self, roots: &[PathBuf], stale: &impl Fn() -> bool) -> bool {
        use file_engine::DirectoryChange::*;
        if self.roots != roots
            || self.epoch != EPOCH.load(Ordering::Relaxed)
            || self.watches.len() != roots.len()
            || self.started.elapsed().as_secs() >= 600
        {
            return false;
        }
        self.touched = Instant::now();
        self.notified = None;
        let mut changed = std::collections::HashMap::new();
        let mut departed = HashSet::new();
        let mut count = 0;
        for (root, watch) in roots.iter().zip(&self.watches) {
            loop {
                let event = match watch.0.try_next() {
                    Ok(Some(e)) => e.change,
                    Ok(None) => break,
                    Err(_) => return false,
                };
                count += 1;
                if count > 512 || stale() {
                    return false;
                }
                match event {
                    Ready => (),
                    ResetRequired => return false,
                    Renamed { from, to } => {
                        departed.insert(root.join(&from));
                        changed.insert(root.join(from), false);
                        changed.insert(root.join(to), true);
                    }
                    Removed(name) => {
                        departed.insert(root.join(&name));
                        changed.insert(root.join(name), false);
                    }
                    Upserted(name) => {
                        changed.insert(root.join(name), true);
                    }
                }
            }
        }
        if changed.is_empty() {
            return true;
        }
        let mut removed = HashSet::new();
        let mut subtrees = HashSet::new();
        let mut add = Vec::new();
        let mut todo = Vec::new();
        for (path, exists) in changed {
            let was_dir = self.dirs.contains(&path);
            let meta = exists
                .then(|| path.symlink_metadata().ok())
                .flatten()
                .filter(visible);
            if let Some(meta) = meta
                && path.parent().is_some_and(visible_directory)
            {
                if meta.is_dir() {
                    // 子项写入也会触发已知父目录的时间变化。
                    if was_dir && departed.contains(&path) {
                        subtrees.insert(path.clone());
                    }
                    if !was_dir || departed.contains(&path) {
                        todo.push(path);
                    }
                    continue;
                }
                if picture(&path) {
                    add.push(Photo::read(path.clone(), &meta, None));
                }
            }
            if was_dir {
                subtrees.insert(path);
            } else if picture(&path) {
                removed.insert(path);
            }
        }
        if subtrees.is_empty() && removed.is_empty() && todo.is_empty() {
            return true;
        }
        let mut dirs = HashSet::new();
        let mut scanned = 0usize;
        while let Some(folder) = todo.pop() {
            if stale() {
                return false;
            }
            if !dirs.insert(folder.clone()) || !visible_directory(&folder) {
                continue;
            }
            let Ok(list) = folder.read_dir() else {
                continue;
            };
            for entry in list.flatten() {
                if stale() {
                    return false;
                }
                scanned += 1;
                let Ok(meta) = entry.metadata() else { continue };
                if !visible(&meta) {
                    continue;
                }
                let path = entry.path();
                if meta.is_dir() {
                    todo.push(path)
                } else if picture(&path) {
                    add.push(Photo::read(path, &meta, None));
                }
            }
        }
        let below = |p: &Path| !subtrees.is_empty() && p.ancestors().any(|a| subtrees.contains(a));
        if !subtrees.is_empty() {
            self.dirs.retain(|p| !below(p));
        }
        self.dirs.extend(dirs);
        let mut unique = HashSet::new();
        add.retain(|p| unique.insert(p.path.clone()));
        removed.extend(unique);
        self.photos
            .retain(|p| !removed.contains(&p.path) && !below(&p.path));
        let updated = add.len();
        self.photos.extend(add);
        self.finish();
        self.last_scan = scanned;
        tracing::debug!(target:"luma_files::gallery",count,scanned,updated,total=self.photos.len(),ms=self.touched.elapsed().as_millis() as u64,"incremental");
        true
    }
    fn finish(&mut self) {
        self.months.clear();
        self.photos.sort_by(|a, b| {
            b.date
                .cmp(&a.date)
                .then_with(|| b.modified.cmp(&a.modified))
                .then_with(|| a.path.cmp(&b.path))
        });
        for (i, p) in self.photos.iter().enumerate() {
            if p.month() != 0 {
                self.months.entry(p.month()).or_insert(i..i).end = i + 1;
            }
        }
    }
    fn page(
        &self,
        page: usize,
        month: Option<u32>,
        months: impl FnOnce(crate::state::GallerySummary),
    ) -> Vec<FileRow> {
        let n = crate::state::GALLERY_LIMIT;
        let photos = match month {
            Some(m) => self
                .months
                .get(&m)
                .map_or(&[][..], |range| &self.photos[range.clone()]),
            None => &self.photos[..],
        };
        // 最后一页被移空后落到仍存在的末页。
        let first = page.min(photos.len().saturating_sub(1) / n) * n;
        let last = first.saturating_add(n).min(photos.len()).saturating_sub(1);
        let dates = photos
            .get(first)
            .zip(photos.get(last))
            .map(|(a, b)| (a.date / 1000000, b.date / 1000000))
            .filter(|(a, b)| *a > 0 && *b > 0);
        months(crate::state::GallerySummary {
            months: self.months.keys().rev().copied().collect(),
            total: photos.len(),
            dates,
        });
        photos
            .iter()
            .skip(first)
            .take(n + 1)
            .filter_map(Photo::row)
            .collect()
    }
}
pub(super) fn load(
    roots: Vec<PathBuf>,
    page: usize,
    month: Option<u32>,
    stale: impl Fn() -> bool,
    partial: impl Fn(&[FileRow]),
    months: impl FnOnce(crate::state::GallerySummary),
) -> Vec<FileRow> {
    let sources = Sources::read(roots);
    let roots: Vec<_> = sources.paths.iter().filter(|(_, state)| *state != SourceState::Offline)
        .map(|(p, _)| p.clone()).collect();
    let mut months = Some(months);
    if let Some(rows) = CACHE.with(|slot| {
        let mut hold = slot.borrow_mut();
        let old = hold.as_mut()?;
        if old.sources.paths != sources.paths || old.sources.dirty || !old.refresh(&roots, &stale) {
            return None;
        }
        tracing::debug!(target:"luma_files::gallery",page,total=old.photos.len(),"cache_hit");
        Some(old.page(page, month, months.take()?))
    }) {
        return rows;
    }
    let mut previous = CACHE
        .with(|slot| slot.take())
        .filter(|c| c.epoch == EPOCH.load(Ordering::Relaxed) && !c.sources.dirty && c.sources.paths == sources.paths)
        .map(|c| {
            c.photos
                .into_iter()
                .map(|p| (p.path, (p.modified, p.created, p.len, p.date)))
                .collect::<std::collections::HashMap<_, _>>()
        })
        .unwrap_or_default();
    let mut todo = std::collections::VecDeque::from(roots.clone());
    let mut visited = HashSet::new();
    let mut cat = Catalog {
        sources,
        dirs: HashSet::new(),
        touched: Instant::now(),
        notified: None,
        last_scan: 0,
        watches: roots.iter().filter_map(|p| Watch::new(p)).collect(),
        roots,
        photos: vec![],
        months: BTreeMap::new(),
        epoch: EPOCH.load(Ordering::Relaxed),
        started: Instant::now(),
    };
    let mut early = Vec::new();
    while let Some(folder) = todo.pop_front() {
        if stale() {
            return Vec::new();
        }
        if !visited.insert(folder.to_string_lossy().to_lowercase())
            || !folder
                .symlink_metadata()
                .is_ok_and(|m| m.is_dir() && visible(&m))
        {
            continue;
        }
        cat.dirs.insert(folder.clone());
        let Ok(dir) = folder.read_dir() else { continue };
        for entry in dir.flatten() {
            cat.last_scan += 1;
            if stale() {
                return Vec::new();
            }
            let path = entry.path();
            let Ok(meta) = entry.metadata() else { continue };
            if !visible(&meta) {
                continue;
            }
            if meta.is_dir() {
                todo.push_back(path);
                continue;
            }
            if !picture(&path) {
                continue;
            }
            let prev = previous.remove(&path);
            let item = Photo::read(path, &meta, prev);
            if page == 0
                && early.len() < 48
                && month.is_none_or(|m| m == item.month())
                && let Some(row) = item.row()
            {
                early.push(row);
                if early.len() == 48 {
                    partial(&early)
                }
            }
            cat.photos.push(item);
        }
    }
    if stale() {
        return Vec::new();
    }
    cat.finish();
    tracing::debug!(target:"luma_files::gallery",total=cat.photos.len(),ms=cat.started.elapsed().as_millis() as u64,"catalog");
    let result = cat.page(page, month, months.take().unwrap());
    if !stale() {
        CACHE.with(|slot| slot.replace(Some(cat)));
    }
    result
}

// JPEG 只解析 APP1，TIFF 只看前 64 KiB。偏移均相对 TIFF 头。
fn taken(path: &Path) -> Option<u64> {
    use std::io::{Read, Seek, SeekFrom};
    use std::os::windows::fs::OpenOptionsExt;
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    if !matches!(
        ext.as_str(),
        "jpg" | "jpeg" | "tif" | "tiff" | "dng" | "nef" | "arw" | "cr2"
    ) {
        return None;
    }
    let mut file = std::fs::File::options()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(path)
        .ok()?;
    if !visible(&file.metadata().ok()?) {
        return None;
    }
    if !matches!(ext.as_str(), "jpg" | "jpeg") {
        let mut buf = Vec::new();
        file.take(65536).read_to_end(&mut buf).ok()?;
        return exif(&buf);
    }
    let mut sig = [0; 2];
    file.read_exact(&mut sig).ok()?;
    if sig != [255, 216] {
        return None;
    }
    for _ in 0..16 {
        let mut header = [0; 4];
        file.read_exact(&mut header).ok()?;
        if header[0] != 255 || matches!(header[1], 0xda | 0xd9) {
            return None;
        }
        let len = u16::from_be_bytes([header[2], header[3]]).checked_sub(2)?;
        if header[1] == 0xe1 {
            let mut chunk = vec![0; len as usize];
            file.read_exact(&mut chunk).ok()?;
            if let Some(tiff) = chunk.strip_prefix(b"Exif\0\0") {
                return exif(tiff);
            }
        } else {
            file.seek(SeekFrom::Current(len as i64)).ok()?;
        }
    }
    None
}
fn exif(buf: &[u8]) -> Option<u64> {
    let little = match buf.get(..4)? {
        b"II*\0" => true,
        b"MM\0*" => false,
        _ => return None,
    };
    let short = |i: usize| -> Option<u16> {
        let n = buf.get(i..i.checked_add(2)?)?.try_into().ok()?;
        Some(if little {
            u16::from_le_bytes(n)
        } else {
            u16::from_be_bytes(n)
        })
    };
    let long = |i: usize| -> Option<usize> {
        let n = buf.get(i..i.checked_add(4)?)?.try_into().ok()?;
        Some(
            (if little {
                u32::from_le_bytes(n)
            } else {
                u32::from_be_bytes(n)
            }) as usize,
        )
    };
    let field = |base: usize, tag: u16, kind: u16, count: usize| -> Option<usize> {
        for i in 0..short(base)?.min(1024) as usize {
            let off = base.checked_add(2 + 12 * i)?;
            if short(off)? == tag && short(off + 2)? == kind && long(off + 4)? == count {
                return long(off + 8);
            }
        }
        None
    };
    let sub = field(long(4)?, 0x8769, 4, 1)?;
    let start = field(sub, 0x9003, 2, 20).or_else(|| field(sub, 0x9004, 2, 20))?;
    let s = buf.get(start..start.checked_add(19)?)?;
    let mut date = 0u64;
    for (i, &b) in s.iter().enumerate() {
        match i {
            4 | 7 | 13 | 16 => {
                if b != b':' {
                    return None;
                }
            }
            10 => {
                if b != b' ' {
                    return None;
                }
            }
            _ if b.is_ascii_digit() => date = date * 10 + u64::from(b - b'0'),
            _ => return None,
        }
    }
    let day = date / 1000000;
    crate::search_expr::day(day / 10000, day / 100 % 100, day % 100)?;
    (date % 100 < 60 && date / 100 % 100 < 60 && date / 10000 % 100 < 24).then_some(date)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tiff() -> Vec<u8> {
        let mut t=b"II*\0\x08\0\0\0\x01\0\x69\x87\x04\0\x01\0\0\0\x1a\0\0\0\0\0\0\0\x01\0\x03\x90\x02\0\x14\0\0\0\x2c\0\0\0\0\0\0\0".to_vec();
        t.extend_from_slice(b"2019:02:28 15:38:20\0");
        t
    }
    #[test]
    fn exif_validation() {
        let mut t = tiff();
        assert_eq!(exif(&t), Some(20190228153820));
        for i in 0..63 {
            assert_eq!(exif(&t[..i]), None);
        }
        t[53] = b'9';
        assert_eq!(exif(&t), None);
        t[18..22].fill(255);
        assert_eq!(exif(&t), None);
    }
    #[test]
    #[ignore = "固定 Windows 客机临时相册"]
    fn pages_reuse_and_invalidate() {
        let root = PathBuf::from(std::env::var_os("LUMA_OPS_LAB").unwrap()).join("gallery");
        std::fs::create_dir_all(&root).unwrap();
        for i in 0..520 {
            std::fs::write(root.join(format!("photo{i}.png")), b"x").unwrap();
        }
        std::fs::write(root.join("old.tif"), tiff()).unwrap();
        let get = |page, month| load(vec![root.clone()], page, month, || false, |_| {}, |_| {});
        assert_eq!(get(0, None).len(), 513);
        let stamp = || CACHE.with(|c| c.borrow().as_ref().unwrap().started);
        let before = stamp();
        assert_eq!(get(1, None).len(), 9);
        assert_eq!(get(usize::MAX, None).len(), 9);
        assert_eq!(get(12, Some(201902)).len(), 1);
        assert_eq!(get(0, Some(201902)).len(), 1);
        load(
            vec![root.clone()],
            0,
            Some(201902),
            || false,
            |_| {},
            |summary| {
                assert_eq!(summary.total, 1);
                assert_eq!(summary.dates, Some((20190228, 20190228)));
            },
        );
        assert_eq!(stamp(), before);
        std::fs::write(root.join("added.png"), b"x").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(150));
        assert_eq!(get(1, None).len(), 10);
        assert_eq!(stamp(), before);
        assert_eq!(CACHE.with(|c| c.borrow().as_ref().unwrap().last_scan), 0);
    }
    #[test]
    #[ignore = "固定 Windows 客机图库来源"]
    fn reconnect_and_replace_gallery_root() {
        use std::fs;
        let lab = PathBuf::from(std::env::var_os("LUMA_OPS_LAB").unwrap()).join("source-cycle");
        let root = lab.join("相机");
        let get = || load(vec![], 0, None, || false, |_| {}, |_| {});
        fs::create_dir_all(&lab).unwrap();
        assert!(get().is_empty());
        assert!(crate::config::update_views(|s| s.quick.gallery_roots.push(root.to_string_lossy().into())));
        assert!(needs_refresh());
        assert!(get().is_empty());
        assert!(!needs_refresh());
        fs::create_dir(&root).unwrap();
        fs::write(root.join("first.png"), b"old").unwrap();
        assert!(needs_refresh());
        let rows = get();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].full_path, root.join("first.png"));
        fs::rename(&root, lab.join("prior")).unwrap();
        fs::create_dir(&root).unwrap();
        fs::write(root.join("second.jpg"), b"new").unwrap();
        assert!(needs_refresh());
        let rows = get();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].full_path, root.join("second.jpg"));
        fs::rename(&root, lab.join("away")).unwrap();
        assert!(needs_refresh());
        assert!(get().is_empty());
        fs::rename(lab.join("prior"), &root).unwrap();
        assert!(needs_refresh());
        assert_eq!(get()[0].full_path, root.join("first.png"));
        assert!(crate::config::update_views(|s| s.quick.gallery_roots.clear()));
        assert!(needs_refresh());
        assert!(get().is_empty());
        assert!(!needs_refresh());
    }

    #[test]
    #[ignore = "固定 Windows 客机万张相册"]
    fn large_live_gallery() {
        use std::{fs, time::Duration};
        let lab = PathBuf::from(std::env::var_os("LUMA_OPS_LAB").unwrap()).join("album-large");
        let root = lab.join("图片");
        fs::create_dir_all(&root).unwrap();
        for i in 0..100 {
            let dir = root.join(format!("组{i}"));
            fs::create_dir_all(&dir).unwrap();
            for j in 0..100 {
                fs::write(dir.join(format!("p{j}.png")), b"fixture").unwrap();
            }
        }
        let get = |page, month| load(vec![root.clone()], page, month, || false, |_| {}, |_| {});
        let stats = || {
            CACHE.with(|c| {
                let h = c.borrow();
                let c = h.as_ref().unwrap();
                (c.started, c.photos.len(), c.last_scan)
            })
        };
        let sync = || {
            let start = Instant::now();
            while !needs_refresh() {
                assert!(start.elapsed() < Duration::from_secs(5), "未收到变更");
                std::thread::sleep(Duration::from_millis(25));
            }
            std::thread::sleep(Duration::from_millis(150));
        };
        let t = Instant::now();
        assert_eq!(get(0, None).len(), 513);
        let first = stats();
        assert_eq!(first.1, 10000);
        println!("cold_ms={} entries={}", t.elapsed().as_millis(), first.2);
        let t = Instant::now();
        let mut seen = HashSet::new();
        for page in 0..20 {
            for row in get(page, None).into_iter().take(512) {
                assert!(seen.insert(row.full_path));
            }
        }
        println!("pages_ms={} unique={}", t.elapsed().as_millis(), seen.len());
        assert_eq!(seen.len(), 10000);
        assert_eq!(first, stats());
        let pic = root.join("组7").join("相机.tif");
        fs::write(&pic, tiff()).unwrap();
        sync();
        let t = Instant::now();
        assert_eq!(get(0, Some(201902)).len(), 1);
        println!("add_ms={} scanned={}", t.elapsed().as_millis(), stats().2);
        assert_eq!(stats(), (first.0, 10001, 0));
        let mut update = tiff();
        update[44..51].copy_from_slice(b"2020:03");
        fs::write(&pic, &update).unwrap();
        sync();
        assert!(get(0, Some(201902)).is_empty());
        assert_eq!(get(0, Some(202003)).len(), 1);
        assert_eq!(stats(), (first.0, 10001, 0));
        let old = root.join("组7");
        let renamed = root.join("改名");
        fs::rename(&old, &renamed).unwrap();
        sync();
        let rows = get(0, Some(202003));
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].full_path, renamed.join("相机.tif"));
        assert_eq!(stats(), (first.0, 10001, 101));
        fs::rename(&renamed, lab.join("移出")).unwrap();
        fs::rename(root.join("组8"), &renamed).unwrap();
        sync();
        assert!(get(0, Some(202003)).is_empty());
        assert_eq!(stats(), (first.0, 9900, 100));
        println!("replacement_total={} scanned={}", stats().1, stats().2);
        for i in 0..400 {
            fs::write(root.join(format!("burst{i}.png")), b"x").unwrap();
        }
        sync();
        get(0, None);
        assert_eq!(stats().1, 10300);
        assert_ne!(stats().0, first.0);
        println!("overflow_rebuilt={}", stats().1);
        invalidate();
        assert!(load(vec![root.clone()], 0, None, || true, |_| {}, |_| {}).is_empty());
        assert_eq!(get(20, None).len(), 60);
    }
}

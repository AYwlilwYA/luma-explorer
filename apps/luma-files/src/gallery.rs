use super::{FileRow, picture, query_row, safe_local, visible};
use std::{
    collections::{BTreeMap, HashSet},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{Instant, SystemTime},
};
use windows::{
    Win32::{
        Foundation::{HANDLE, WAIT_TIMEOUT},
        Storage::FileSystem::*,
        System::Threading::WaitForSingleObject,
    },
    core::HSTRING,
};

static EPOCH: AtomicU64 = AtomicU64::new(0);
pub(crate) fn invalidate() {
    EPOCH.fetch_add(1, Ordering::Relaxed);
}
struct Watch(HANDLE);
impl Watch {
    fn new(path: &Path) -> Option<Self> {
        unsafe {
            FindFirstChangeNotificationW(
                &HSTRING::from(path.as_os_str()),
                true,
                FILE_NOTIFY_CHANGE_FILE_NAME
                    | FILE_NOTIFY_CHANGE_DIR_NAME
                    | FILE_NOTIFY_CHANGE_ATTRIBUTES
                    | FILE_NOTIFY_CHANGE_LAST_WRITE
                    | FILE_NOTIFY_CHANGE_SIZE
                    | FILE_NOTIFY_CHANGE_SECURITY,
            )
            .ok()
            .map(Self)
        }
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        unsafe {
            let _ = FindCloseChangeNotification(self.0);
        }
    }
}

struct Photo {
    path: PathBuf,
    modified: Option<SystemTime>,
    created: Option<SystemTime>,
    len: u64,
    date: u64,
}
impl Photo {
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
    roots: Vec<PathBuf>,
    photos: Vec<Photo>,
    months: BTreeMap<u32, std::ops::Range<usize>>,
    watches: Vec<Watch>,
    epoch: u64,
    started: Instant,
}
thread_local! {static CACHE:std::cell::RefCell<Option<Catalog>>=const{std::cell::RefCell::new(None)};}
impl Catalog {
    fn fresh(&self, roots: &[PathBuf]) -> bool {
        self.roots == roots
            && self.epoch == EPOCH.load(Ordering::Relaxed)
            && self.watches.len() == roots.len()
            && self.started.elapsed().as_secs() < 600
            && self
                .watches
                .iter()
                .all(|w| unsafe { WaitForSingleObject(w.0, 0) == WAIT_TIMEOUT })
    }
    fn finish(&mut self) {
        self.photos.sort_unstable_by(|a, b| {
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
    fn page(&self, page: usize, month: Option<u32>, months: impl FnOnce(Vec<u32>)) -> Vec<FileRow> {
        months(self.months.keys().rev().copied().collect());
        let n = crate::state::GALLERY_LIMIT;
        let photos = match month {
            Some(m) => self
                .months
                .get(&m)
                .map_or(&[][..], |range| &self.photos[range.clone()]),
            None => &self.photos[..],
        };
        photos
            .iter()
            .skip(page.saturating_mul(n))
            .take(n + 1)
            .filter_map(Photo::row)
            .collect()
    }
}
pub(super) fn load(
    mut roots: Vec<PathBuf>,
    page: usize,
    month: Option<u32>,
    stale: impl Fn() -> bool,
    partial: impl Fn(&[FileRow]),
    months: impl FnOnce(Vec<u32>),
) -> Vec<FileRow> {
    roots.sort();
    roots.dedup();
    roots.retain(|p| {
        safe_local(p)
            && p.symlink_metadata()
                .is_ok_and(|m| m.is_dir() && visible(&m))
    });
    let mut months = Some(months);
    if let Some(rows) = CACHE.with(|slot| {
        let hold = slot.borrow();
        let old = hold.as_ref().filter(|c| c.fresh(&roots))?;
        tracing::debug!(target:"luma_files::gallery",page,total=old.photos.len(),"cache_hit");
        Some(old.page(page, month, months.take()?))
    }) {
        return rows;
    }
    let mut previous = CACHE
        .with(|slot| slot.take())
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
        let Ok(dir) = folder.read_dir() else { continue };
        for entry in dir.flatten() {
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
            let modified = meta.modified().ok();
            let created = meta.created().ok();
            let len = meta.len();
            let date = previous
                .remove(&path)
                .filter(|v| (v.0, v.1, v.2) == (modified, created, len))
                .map(|v| v.3)
                .or_else(|| taken(&path))
                .unwrap_or_else(|| {
                    modified
                        .and_then(crate::search_expr::local)
                        .map_or(0, |(y, m, d)| (y * 10000 + m * 100 + d) * 1000000)
                });
            let item = Photo {
                path,
                modified,
                created,
                len,
                date,
            };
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
        assert_eq!(get(0, Some(201902)).len(), 1);
        assert_eq!(stamp(), before);
        std::fs::write(root.join("added.png"), b"x").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(150));
        assert_eq!(get(1, None).len(), 10);
        assert_ne!(stamp(), before);
    }
}

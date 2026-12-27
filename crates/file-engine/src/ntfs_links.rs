//! 按目录项收集同一 NTFS 文件的不同名字。
use super::*;
use crate::browse::{child_name, decode_directory};
use crate::record::DIRECTORY;
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use windows::Win32::Foundation::ERROR_NO_MORE_FILES;
use windows::Win32::Storage::FileSystem::{
    FILE_ID_DESCRIPTOR, FILE_ID_DESCRIPTOR_0, FileIdBothDirectoryInfo, FileIdType, FindClose,
    FindFirstFileNameW, FindNextFileNameW, GetFileInformationByHandleEx, GetFinalPathNameByHandleW,
    OpenFileById, VOLUME_NAME_GUID,
};
use windows::core::PWSTR;

const FLAGS: FILE_FLAGS_AND_ATTRIBUTES = FILE_FLAGS_AND_ATTRIBUTES(
    FILE_FLAG_BACKUP_SEMANTICS.0 | FILE_FLAG_OPEN_REPARSE_POINT.0 | FILE_FLAG_OPEN_NO_RECALL.0,
);

fn id(info: &BY_HANDLE_FILE_INFORMATION) -> u64 {
    (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow)
}

struct Find(HANDLE);
impl Drop for Find {
    fn drop(&mut self) { let _ = unsafe { FindClose(self.0) }; }
}

#[repr(align(8))]
struct DirectoryPage([u8; 65_536]);

impl Location {
    fn checked(&self, file: &OwnedHandle) -> Result<BY_HANDLE_FILE_INFORMATION, Error> {
        let info = file.file_info().map_err(native)?;
        if info.dwVolumeSerialNumber != self.serial || info.dwFileAttributes & REPARSE_POINT != 0 {
            return Err(Error::Offline);
        }
        Ok(info)
    }

    pub(crate) fn directory_records(
        &self,
        root: &Path,
        stop: &AtomicBool,
        mut visit: impl FnMut(&Record) -> Result<(), Error>,
    ) -> Result<(u64, u64), Error> {
        if !root.starts_with(&self.guid) { return Err(Error::Offline); }
        let mut stack = vec![(root.to_path_buf(), None)];
        let mut page = DirectoryPage([0; 65_536]);
        let mut entries = Vec::new();
        let (mut count, mut skipped) = (0, 0);
        while let Some((folder, expected)) = stack.pop() {
            if stop.load(Relaxed) { return Err(Error::Closed); }
            let opened = OwnedHandle::open(folder.as_os_str(), FILE_LIST_DIRECTORY.0 | FILE_READ_ATTRIBUTES.0, FLAGS)
                .map_err(native).and_then(|h| self.checked(&h).map(|info| (h, info)));
            let (directory, info) = match opened {
                Ok(pair) => pair,
                Err(err) if expected.is_none() => return Err(err),
                Err(_) => { skipped += 1; continue; }
            };
            let parent = id(&info);
            if info.dwFileAttributes & DIRECTORY == 0 || expected.is_some_and(|e| e != parent) {
                skipped += 1;
                continue;
            }
            loop {
                if stop.load(Relaxed) { return Err(Error::Closed); }
                page.0.fill(0);
                match unsafe { GetFileInformationByHandleEx(directory.0, FileIdBothDirectoryInfo,
                    page.0.as_mut_ptr().cast(), page.0.len() as u32) }
                {
                    Ok(()) => {}
                    Err(e) if e.code() == ERROR_NO_MORE_FILES.to_hresult() => break,
                    Err(e) if expected.is_none() => return Err(native(e)),
                    Err(_) => { skipped += 1; break; }
                }
                decode_directory(&page.0, &mut entries)?;
                for row in entries.drain(..) {
                    let Some(child) = row.id else { continue; };
                    let name = row.name.encode_wide().collect();
                    visit(&Record { id: child, parent, name, attributes: row.attributes, reason: 0 })?;
                    count += 1;
                    if row.attributes & (DIRECTORY | REPARSE_POINT) == DIRECTORY && child != parent {
                        stack.push((folder.join(row.name), Some(child)));
                    }
                }
            }
        }
        Ok((count, skipped))
    }

    // 只在所有别名及其父目录都经过卷和身份核验时替换整组。
    pub(crate) fn link_records(
        &self, hint: &OwnedHandle, file_id: u64, stop: &AtomicBool,
    ) -> Result<Vec<Record>, Error> {
        let descriptor = FILE_ID_DESCRIPTOR {
            dwSize: std::mem::size_of::<FILE_ID_DESCRIPTOR>() as u32,
            Type: FileIdType,
            Anonymous: FILE_ID_DESCRIPTOR_0 { FileId: file_id as i64 },
        };
        let file = match unsafe { OpenFileById(hint.0, &descriptor, FILE_READ_ATTRIBUTES.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, None, FLAGS) }
        {
            Ok(raw) => OwnedHandle(raw),
            Err(e) if e.code() == ERROR_FILE_NOT_FOUND.to_hresult() => return Ok(Vec::new()),
            Err(e) => return Err(native(e)),
        };
        let info = self.checked(&file)?;
        if id(&info) != file_id || info.dwFileAttributes & DIRECTORY != 0 { return Err(Error::InvalidRecord); }
        let mut full = vec![0u16; 32_768];
        let len = unsafe { GetFinalPathNameByHandleW(file.0, &mut full, VOLUME_NAME_GUID) } as usize;
        if len == 0 || len >= full.len() || !String::from_utf16_lossy(&full[..len]).to_ascii_lowercase()
            .starts_with(&self.guid.to_ascii_lowercase())
        {
            return Err(Error::Offline);
        }
        let mut name = vec![0u16; 32_768];
        let mut capacity = name.len() as u32;
        let find = Find(unsafe { FindFirstFileNameW(PCWSTR(full.as_ptr()), 0, &mut capacity,
            PWSTR(name.as_mut_ptr())) }.map_err(native)?);
        let mut found = Vec::new();
        loop {
            if stop.load(Relaxed) { return Err(Error::Closed); }
            let end = name.iter().position(|&u| u == 0).ok_or(Error::InvalidRecord)?;
            if end <= 1 || name[0] != 92 { return Err(Error::InvalidRecord); }
            let mut path = PathBuf::from(&self.guid);
            for part in name[1..end].split(|&u| u == 92) {
                if !child_name(part) { return Err(Error::InvalidRecord); }
                path.push(OsString::from_wide(part));
            }
            let dir = path.parent().ok_or(Error::InvalidRecord)?;
            let parent = OwnedHandle::open(dir.as_os_str(), FILE_LIST_DIRECTORY.0 | FILE_READ_ATTRIBUTES.0, FLAGS)
                .map_err(native)?;
            let parent = self.checked(&parent)?;
            let child = OwnedHandle::open(path.as_os_str(), FILE_READ_ATTRIBUTES.0, FLAGS).map_err(native)?;
            if parent.dwFileAttributes & DIRECTORY == 0 || id(&self.checked(&child)?) != file_id {
                return Err(Error::InvalidRecord);
            }
            found.push(Record {
                id: file_id,
                parent: id(&parent),
                name: path.file_name().ok_or(Error::InvalidRecord)?.encode_wide().collect(),
                attributes: info.dwFileAttributes,
                reason: 0,
            });
            capacity = name.len() as u32;
            name.fill(0);
            match unsafe { FindNextFileNameW(find.0, &mut capacity, PWSTR(name.as_mut_ptr())) } {
                Ok(()) => {}
                Err(e) if e.code() == ERROR_HANDLE_EOF.to_hresult() => break,
                Err(e) => return Err(native(e)),
            }
        }
        if found.len() != info.nNumberOfLinks as usize || self.checked(&file)?.nNumberOfLinks != info.nNumberOfLinks {
            return Err(Error::InvalidRecord);
        }
        Ok(found)
    }
}

impl Volume {
    pub(crate) fn links_for(
        &self, location: &Location, file_id: u64, stop: &AtomicBool,
    ) -> Result<Vec<Record>, Error> {
        location.link_records(&self.handle, file_id, stop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Index, Match, Query};
    use crate::record::{FILE_DELETE, HARD_LINK_CHANGE, RENAME_NEW, RENAME_OLD};
    use std::fs;
    use std::path::{Component, Prefix};
    use std::time::{SystemTime, UNIX_EPOCH};

    struct Fixture(PathBuf);
    impl Drop for Fixture {
        fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
    }

    fn names(db: &Index, location: &Location) -> Vec<String> {
        let mut guard = location.visibility();
        let query = Query::by_name(7, "ntfs-alias-", Match::Contains, 10);
        db.search(&query, &AtomicBool::new(false), |path, chain| guard.allows(path, chain))
            .unwrap().items.into_iter().map(|row| row.display_name).collect()
    }

    #[test]
    fn hardlink_ntfs_real_aliases_rename_delete_and_reopen() {
        let tmp = std::env::temp_dir();
        let Some(Component::Prefix(prefix)) = tmp.components().next() else { panic!("local NTFS temp required") };
        let drive = match prefix.kind() {
            Prefix::Disk(d) | Prefix::VerbatimDisk(d) => char::from(d),
            _ => panic!("local NTFS temp required"),
        };
        let location = Location::resolve(drive).unwrap();
        let identity = location.identity();
        let seed = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let folder = tmp.join(format!("luma-link-test-{}-{seed}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        let _fixture = Fixture(folder.clone());
        let child = folder.join("subfolder");
        fs::create_dir(&child).unwrap();
        let a = folder.join("ntfs-alias-a.txt");
        let b = child.join("ntfs-alias-b.txt");
        let c = child.join("ntfs-alias-c.txt");
        fs::write(&a, b"same content").unwrap();
        fs::hard_link(&a, &b).unwrap();
        let stop = AtomicBool::new(false);
        let mut root = PathBuf::from(&location.guid);
        let mut lineage = Vec::new();
        let hint = OwnedHandle::open(root.as_os_str(), FILE_LIST_DIRECTORY.0, FLAGS).unwrap();
        let mut parent = id(&location.checked(&hint).unwrap());
        for part in folder.components() {
            let Component::Normal(name) = part else { continue; };
            root.push(name);
            let dir = OwnedHandle::open(root.as_os_str(), FILE_LIST_DIRECTORY.0, FLAGS).unwrap();
            let info = location.checked(&dir).unwrap();
            lineage.push(Record { id: id(&info), parent, name: name.encode_wide().collect(),
                attributes: info.dwFileAttributes, reason: 0 });
            parent = id(&info);
        }
        let (scanned, skipped) = location.directory_records(&root, &stop, |record| {
            lineage.push(record.clone());
            Ok(())
        }).unwrap();
        assert_eq!((scanned, skipped), (3, 0));
        let mut original = lineage.iter().find(|r| String::from_utf16_lossy(&r.name) == "ntfs-alias-a.txt").unwrap().clone();
        let mut old = lineage.iter().find(|r| String::from_utf16_lossy(&r.name) == "ntfs-alias-b.txt").unwrap().clone();
        let file = original.id;
        assert_eq!(file, old.id);
        assert_eq!(location.link_records(&hint, file, &stop).unwrap().len(), 2);
        let db_file = folder.join("test.sqlite");
        let mut db = Index::open_writer(&db_file).unwrap();
        db.replace(&identity, 4, 10, &lineage).unwrap();
        assert_eq!(names(&db, &location), ["ntfs-alias-a.txt", "ntfs-alias-b.txt"]);
        {
            let browser = crate::Browser::start().unwrap();
            let mut q = Query::by_name(9, "ntfs-alias-", Match::Contains, 1);
            let relative: PathBuf = folder.components().filter_map(|part| match part {
                Component::Normal(name) => Some(name),
                _ => None,
            }).collect();
            q.filter.within = Some(relative.join("SubFolder"));
            let output = browser.search_committed_index(drive, db_file.clone(), q).unwrap()
                .wait(std::time::Duration::from_secs(5)).unwrap().unwrap();
            let page = output.page.unwrap();
            assert_eq!(page.items.len(), 1);
            assert_eq!(page.items[0].display_name, "ntfs-alias-b.txt");
            assert!(page.next_cursor.is_none());
        }
        let journal = (std::env::var("LUMA_TEST_INDEX_USN").as_deref() == Ok("1")).then(|| {
            let volume = Volume::open(&location).unwrap();
            let initial = volume.journal().unwrap();
            (volume, initial)
        });
        fs::rename(&b, &c).unwrap();
        old.reason = RENAME_OLD;
        let mut new = old.clone();
        new.reason = RENAME_NEW;
        new.name = "ntfs-alias-c.txt".encode_utf16().collect();
        db.apply(&identity, 4, 10, 12, [&old, &new], false).unwrap();
        assert_eq!(names(&db, &location), ["ntfs-alias-a.txt", "ntfs-alias-c.txt"]);
        fs::remove_file(&a).unwrap();
        original.reason = FILE_DELETE | HARD_LINK_CHANGE;
        db.apply(&identity, 4, 12, 14, [&original], false).unwrap();
        drop(db);
        let mut db = Index::open_writer(&db_file).unwrap();
        assert_eq!(db.pending_links().unwrap(), [file]);
        let stamp = db.checkpoint().unwrap().unwrap();
        let live = location.link_records(&hint, file, &stop).unwrap();
        assert_eq!(live.len(), 1);
        db.reconcile_links(&stamp, &[(file, Some(live))]).unwrap();
        assert_eq!(names(&db, &location), ["ntfs-alias-c.txt"]);
        fs::hard_link(&c, &a).unwrap();
        new.reason = HARD_LINK_CHANGE;
        let stamp = db.apply(&identity, 4, 14, 16, [&new], false).unwrap();
        let live = location.link_records(&hint, file, &stop).unwrap();
        db.reconcile_links(&stamp, &[(file, Some(live))]).unwrap();
        let expected = ["ntfs-alias-a.txt", "ntfs-alias-c.txt"];
        assert_eq!(names(&db, &location), expected);
        println!("hardlink_ntfs initial=2 renamed=2 removed=1 reopened=1 readded=2");
        if let Some((volume, start)) = journal {
            let mut replay = Index::in_memory().unwrap();
            replay.replace(&identity, start.id, start.next, &lineage).unwrap();
            let end = volume.journal().unwrap();
            assert_eq!(start.id, end.id);
            let mut buffer = vec![0; BUFFER_SIZE];
            let mut cursor = start.next;
            let mut events = 0usize;
            let mut reason = 0u32;
            while cursor < end.next {
                let mut records = Vec::new();
                let next = volume.read(start.id, cursor, &mut buffer, |r| {
                    if r.id == file { records.push(r.clone()); reason |= r.reason; }
                    Ok(())
                }).unwrap();
                assert!(next > cursor);
                events += records.len();
                replay.apply(&identity, start.id, cursor, next, &records, true).unwrap();
                cursor = next;
            }
            assert_ne!(reason & HARD_LINK_CHANGE, 0);
            assert_eq!(replay.pending_links().unwrap(), [file]);
            let latest = replay.checkpoint().unwrap().unwrap();
            let live = volume.links_for(&location, file, &stop).unwrap();
            replay.reconcile_links(&latest, &[(file, Some(live))]).unwrap();
            assert_eq!(names(&replay, &location), expected);
            println!("hardlink_usn records={events} final_aliases=2");
        }
    }
}

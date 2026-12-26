use super::{LocationRef, RawEntry, DIRECTORY, file_time, open_directory, OwnedHandle};
use rusqlite::{Connection, OptionalExtension, params};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;

const SKIP: u32 = 0x400 | 0x1000 | 0x40000 | 0x400000;
const TTL: i64 = 1800;

#[derive(Clone)]
pub struct FolderSizes(Arc<Mutex<Connection>>);

fn stamp(t: SystemTime) -> Option<i64> {
    i64::try_from(t.duration_since(UNIX_EPOCH).ok()?.as_nanos() / 100).ok()
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() as i64
}

fn identity(h: &OwnedHandle) -> Option<i64> {
    let info = h.file_info().ok()?;
    if info.dwFileAttributes & SKIP != 0 { return None; }
    let t = info.ftLastWriteTime;
    stamp(file_time(((t.dwHighDateTime as i64) << 32) | t.dwLowDateTime as i64)?)
}

impl FolderSizes {
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        let db = Connection::open(path)?;
        db.busy_timeout(Duration::from_millis(8))?;
        db.execute_batch("PRAGMA cache_size=-512;
            PRAGMA max_page_count=4096;
            CREATE TABLE IF NOT EXISTS folder_sizes(
              volume TEXT NOT NULL, directory INTEGER NOT NULL,
              modified INTEGER NOT NULL, bytes INTEGER NOT NULL, sampled INTEGER NOT NULL,
              PRIMARY KEY(volume,directory)) WITHOUT ROWID;
            CREATE INDEX IF NOT EXISTS age ON folder_sizes(sampled);")?;
        let _ = db.execute("DELETE FROM folder_sizes WHERE sampled < ?1", [now() - TTL]);
        db.busy_timeout(Duration::ZERO)?;
        Ok(Self(Arc::new(Mutex::new(db))))
    }

    // 只复用当前枚举得到的记录，未收齐子目录时不写入总数。
    pub(super) fn observe(&self, handle: &OwnedHandle, loc: &LocationRef, rows: &mut [RawEntry]) {
        let Some(modified) = identity(handle) else { return };
        self.merge(loc, modified, rows, now());
    }

    fn merge(&self, loc: &LocationRef, modified: i64, rows: &mut [RawEntry], time: i64) {
        let Ok(conn) = self.0.try_lock() else { return };
        let Ok(mut read) = conn.prepare_cached("SELECT bytes,sampled FROM folder_sizes
            WHERE volume=?1 AND directory=?2 AND modified=?3 AND sampled BETWEEN ?4 AND ?5") else { return };
        let mut total = Some(0u64);
        let mut oldest = time;
        let mut probes = 0usize;
        let start = Instant::now();
        for row in rows {
            if row.attributes & SKIP != 0 {
                total = None;
                continue;
            }
            if row.attributes & DIRECTORY != 0 {
                probes += 1;
                if probes > 512 || start.elapsed() >= Duration::from_millis(6) { return; }
                let cached = row.id.zip(row.modified.and_then(stamp)).and_then(|(id, m)| {
                    read.query_row(params![loc.volume, id as i64, m, time - TTL, time],
                        |r| Ok((r.get::<_, u64>(0)?, r.get::<_, i64>(1)?))).optional().ok().flatten()
                });
                row.size = cached.map(|(bytes, when)| { oldest = oldest.min(when); bytes });
            }
            total = total.and_then(|n| n.checked_add(row.size?));
        }
        drop(read);
        if let Some(bytes) = total {
            Self::write(&conn, loc, modified, bytes, oldest);
        } else {
            let _ = conn.execute("DELETE FROM folder_sizes WHERE volume=?1 AND directory=?2",
                params![loc.volume, loc.directory_id as i64]);
        }
        tracing::debug!(target:"luma_files::sizes", probes, complete=total.is_some(), "复用目录大小索引");
    }

    fn write(db: &Connection, loc: &LocationRef, modified: i64, bytes: u64, sampled: i64) {
        if loc.directory_id == 0 { return; }
        if let Err(error) = db.execute("INSERT INTO folder_sizes VALUES(?1,?2,?3,?4,?5)
            ON CONFLICT(volume,directory) DO UPDATE SET
            modified=excluded.modified,bytes=excluded.bytes,sampled=excluded.sampled
            WHERE modified!=excluded.modified OR bytes!=excluded.bytes OR sampled<excluded.sampled-60",
            params![loc.volume, loc.directory_id as i64, modified, bytes, sampled]) {
            tracing::debug!(target:"luma_files::sizes", %error, "暂缓目录大小索引写入");
        }
    }

    // 只收录扫描完整且期间未被替换的目录。
    pub fn remember(&self, path: &Path, bytes: u64, before: SystemTime) {
        let Ok((handle, loc)) = open_directory(path.to_path_buf(), FILE_FLAG_OPEN_REPARSE_POINT) else { return };
        if let Some(modified) = identity(&handle)
            && Some(modified) == stamp(before)
            && let Ok(db) = self.0.try_lock() {
            Self::write(&db, &loc, modified, bytes, now());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cached_folder_totals_survive_reopen_but_not_changes_or_expiry() {
        let path = std::env::temp_dir().join(format!("luma-folder-test-{}-{}.db", std::process::id(), stamp(SystemTime::now()).unwrap()));
        let loc = |id| LocationRef { path: "D:\\".into(), volume: "volume1".into(), directory_id: id };
        let entry = |id, attributes, size| RawEntry { id:Some(id), attributes, reparse_tag:0, size, name:"test".into(), created:None, modified:Some(UNIX_EPOCH) };
        let t = now();
        let index = FolderSizes::open(&path).unwrap();
        index.merge(&loc(2), 0, &mut [entry(21,0,Some(7)),entry(22,2,Some(13))], t);
        drop(index);
        let index = FolderSizes::open(&path).unwrap();
        let mut children = [entry(2,DIRECTORY,None), entry(3,0,Some(4))];
        index.merge(&loc(1), 0, &mut children, t+1);
        assert_eq!(children[0].size, Some(20));
        let mut parent = [entry(1,DIRECTORY,None)];
        index.merge(&loc(4),0,&mut parent,t+2);
        assert_eq!(parent[0].size,Some(24));
        parent[0].modified = Some(UNIX_EPOCH+Duration::from_secs(1));
        index.merge(&loc(4),0,&mut parent,t+3);
        assert_eq!(parent[0].size,None);
        index.merge(&loc(1),0,&mut [entry(5,DIRECTORY|SKIP,None)], t+4);
        parent[0].modified = Some(UNIX_EPOCH);
        index.merge(&loc(4),0,&mut parent,t+5);
        assert_eq!(parent[0].size,None);
        index.merge(&loc(1),0,&mut children,t+TTL+1);
        assert_eq!(children[0].size,None);
    }

    #[test]
    fn browse_reuses_only_previously_observed_subdirectories() {
        use super::super::{Browser, Locator, ListOptions};
        let root = std::env::temp_dir().join(format!("directory-index-test-{}-{}", std::process::id(), stamp(SystemTime::now()).unwrap()));
        let parent = root.join("parent");
        let child = parent.join("child");
        std::fs::create_dir_all(&child).unwrap();
        std::fs::write(child.join("a"), b"hello").unwrap();
        let db = root.join("cache.db");
        let list = |dir: &Path| {
            let browser = Browser::start().unwrap().with_folder_sizes(Some(FolderSizes::open(&db).unwrap()));
            let loc = browser.resolve_location(Locator::Path(dir.to_owned())).unwrap().wait(Duration::from_secs(3)).unwrap().unwrap();
            browser.list_entries(1,loc,ListOptions::default(), None, 20).unwrap().wait(Duration::from_secs(3)).unwrap().unwrap().entries
        };
        assert_eq!(list(&parent)[0].size, None);
        assert_eq!(list(&child)[0].size, Some(5));
        assert_eq!(list(&parent)[0].size, Some(5));
    }
}

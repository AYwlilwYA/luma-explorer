//! 只枚举索引目录中的已知文件，不打开数据库或访问被索引卷。
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Usage {
    pub db: u64,
    pub wal: u64,
    pub shm: u64,
}

impl Usage {
    pub fn total(self) -> u64 {
        self.db.saturating_add(self.wal).saturating_add(self.shm)
    }

    pub fn detail(self) -> String {
        format!(
            "主库 {}   ·   日志 {}   ·   共享内存 {}",
            bytes(self.db),
            bytes(self.wal),
            bytes(self.shm)
        )
    }
}

pub(crate) fn bytes(n: u64) -> String {
    match n {
        0..1024 => format!("{n} B"),
        1024..1048576 => format!("{:.1} KiB", n as f64 / 1024.),
        1048576..1073741824 => format!("{:.1} MiB", n as f64 / 1048576.),
        _ => format!("{:.2} GiB", n as f64 / 1073741824.),
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Storage {
    pub volumes: BTreeMap<char, Usage>,
    pub incomplete: bool,
    mask: u32,
}

impl Storage {
    fn record(&mut self, name: &str, len: u64) {
        let Some(name) = name.strip_prefix("mft-") else {
            return;
        };
        let Some((drive, suffix)) = name.split_once('.') else {
            return;
        };
        if drive.len() != 1 || !drive.as_bytes()[0].is_ascii_alphabetic() {
            return;
        }
        if !matches!(suffix, "db" | "db-wal" | "db-shm") {
            return;
        }
        let row = self
            .volumes
            .entry(drive.as_bytes()[0].to_ascii_uppercase() as char)
            .or_default();
        match suffix {
            "db" => row.db = len,
            "db-wal" => row.wal = len,
            _ => row.shm = len,
        }
    }

    pub fn total(&self) -> Usage {
        self.volumes.values().fold(Usage::default(), |a, b| Usage {
            db: a.db.saturating_add(b.db),
            wal: a.wal.saturating_add(b.wal),
            shm: a.shm.saturating_add(b.shm),
        })
    }

    pub fn absent(&self, drive: char) -> bool {
        self.mask != 0 && drive.is_ascii_uppercase() && self.mask & (1 << (drive as u8 - b'A')) == 0
    }

    #[cfg(windows)]
    pub fn read() -> Self {
        let mut data = Self {
            mask: unsafe { windows::Win32::Storage::FileSystem::GetLogicalDrives() },
            ..Self::default()
        };
        let path = crate::engine_worker::mft_db_path('C');
        match std::fs::read_dir(path.parent().unwrap()) {
            Ok(files) => {
                for file in files {
                    let Ok(file) = file else {
                        data.incomplete = true;
                        continue;
                    };
                    let Some(name) = file.file_name().to_str().map(str::to_ascii_lowercase) else {
                        continue;
                    };
                    if !name.starts_with("mft-") {
                        continue;
                    }
                    match file.metadata() {
                        Ok(meta) if meta.is_file() => data.record(&name, meta.len()),
                        Err(_) => data.incomplete = true,
                        _ => (),
                    }
                }
            }
            Err(_) => data.incomplete = true,
        }
        data
    }
}

#[test]
fn index_storage_counts_only_known_volume_files() {
    let mut s = Storage::default();
    for name in [
        "mft-c.db",
        "mft-c.db-wal",
        "mft-z.db-shm",
        "mft-c.db.writer.lock",
        "undo-journal.db",
        "mft-11.db",
        "mft-?.db",
        "mft-.db",
        "mft-c.db-backup",
    ] {
        s.record(name, 1024);
    }
    assert_eq!(s.volumes.len(), 2);
    assert_eq!(
        s.total(),
        Usage {
            db: 1024,
            wal: 1024,
            shm: 1024
        }
    );
    assert_eq!(s.volumes[&'C'].total(), 2048);
    assert!(!s.absent('Z'));
    s.mask = 1 << 2;
    assert!(s.absent('Z') && !s.absent('C'));
    assert_eq!(bytes(1024 * 1024 * 1024), "1.00 GiB");
}

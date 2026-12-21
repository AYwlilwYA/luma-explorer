use crate::browse::{child_name, extended_path, valid_location};
use crate::operations::move_entry;
use crate::{Browser, Error, Request};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

const MAX_ENTRIES: usize = 100_000;

impl Browser {
    pub fn zip_create(
        &self,
        destination: PathBuf,
        sources: Vec<PathBuf>,
    ) -> Result<Request<usize>, Error> {
        if !valid_location(&destination)
            || sources.is_empty()
            || sources.len() > MAX_ENTRIES
            || !sources
                .iter()
                .all(|path| valid_location(path) && path.file_name().is_some())
        {
            return Err(Error::InvalidInput);
        }
        self.submit_operation("zip_create", move |cancel| {
            if cancel.load(Relaxed) {
                return Err(Error::Cancelled);
            }
            let (target_parent, destination) = archive_destination(&destination)?;
            let mut pending = Vec::new();
            for source in sources {
                if cancel.load(Relaxed) {
                    return Err(Error::Cancelled);
                }
                let native = PathBuf::from(extended_path(&source));
                let canonical = fs::canonicalize(&native)?;
                if target_parent.starts_with(&canonical) {
                    return Err(Error::InvalidInput);
                }
                check_metadata(&native)?;
                pending.push((
                    native,
                    PathBuf::from(source.file_name().ok_or(Error::InvalidInput)?),
                ));
            }
            let (staging, output) =
                stage_archive(&target_parent, &destination, |path| File::create_new(path))?;
            let result = write_archive(output, pending, cancel);
            publish_archive(staging, &destination, cancel, result, |path| {
                fs::remove_file(path)
            })
        })
    }

    pub fn zip_extract(
        &self,
        archive: PathBuf,
        new_directory: PathBuf,
        max_bytes: u64,
    ) -> Result<Request<usize>, Error> {
        if !valid_location(&archive) || !valid_location(&new_directory) || max_bytes == 0 {
            return Err(Error::InvalidInput);
        }
        self.submit_operation("zip_extract", move |cancel| {
            if cancel.load(Relaxed) {
                return Err(Error::Cancelled);
            }
            let input = File::open(extended_path(&archive))?;
            let mut zip = ZipArchive::new(input).map_err(zip_error)?;
            if zip.len() > MAX_ENTRIES {
                return Err(Error::InvalidInput);
            }
            let mut pledged = 0_u64;
            let mut entries = Vec::with_capacity(zip.len());
            for index in 0..zip.len() {
                if cancel.load(Relaxed) {
                    return Err(Error::Cancelled);
                }
                let item = zip.by_index(index).map_err(zip_error)?;
                let name = item.enclosed_name().ok_or(Error::InvalidInput)?;
                if !safe_relative(&name) || item.is_symlink() {
                    return Err(Error::InvalidInput);
                }
                pledged = pledged
                    .checked_add(item.size())
                    .ok_or(Error::InvalidInput)?;
                if pledged > max_bytes {
                    return Err(Error::InvalidInput);
                }
                entries.push((name, item.is_dir(), item.size()));
            }
            let (parent, destination) = archive_destination(&new_directory)?;
            let (staging, ()) = stage_archive(&parent, &destination, |path| fs::create_dir(path))?;
            let result = (|| {
                for (index, (name, directory, size)) in entries.iter().enumerate() {
                    if cancel.load(Relaxed) {
                        return Err(Error::Cancelled);
                    }
                    if *directory {
                        ensure_subdirs(&staging, name)?;
                        continue;
                    }
                    ensure_subdirs(&staging, name.parent().ok_or(Error::InvalidInput)?)?;
                    let mut target = File::create_new(staging.join(name))?;
                    let mut item = zip.by_index(index).map_err(zip_error)?;
                    transfer(&mut item, &mut target, *size, cancel)?;
                    target.sync_all()?;
                }
                Ok(entries.len())
            })();
            publish_archive(staging, &destination, cancel, result, |path| {
                fs::remove_dir_all(path)
            })
        })
    }
}

fn archive_destination(path: &Path) -> Result<(PathBuf, PathBuf), Error> {
    let name = path.file_name().ok_or(Error::InvalidInput)?;
    if !safe_relative(Path::new(name)) {
        return Err(Error::InvalidInput);
    }
    let parent = path.parent().ok_or(Error::InvalidInput)?;
    let parent = fs::canonicalize(extended_path(parent))?;
    let destination = parent.join(name);
    match fs::symlink_metadata(&destination) {
        Ok(_) => Err(Error::Conflict),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok((parent, destination)),
        Err(error) => Err(error.into()),
    }
}

fn stage_archive<T>(
    parent: &Path,
    destination: &Path,
    create: impl Fn(&Path) -> std::io::Result<T>,
) -> Result<(PathBuf, T), Error> {
    static NEXT_ARCHIVE: AtomicU64 = AtomicU64::new(0);
    let prefix = if destination
        .file_name()
        .unwrap_or_default()
        .as_encoded_bytes()
        .starts_with(b".")
    {
        "_key-shell-zip"
    } else {
        ".key-shell-zip"
    };
    for _ in 0..128 {
        let serial = NEXT_ARCHIVE.fetch_add(1, Relaxed);
        let staging = parent.join(format!("{prefix}-{}-{serial}.partial", std::process::id()));
        match create(&staging) {
            Ok(output) => return Ok((staging, output)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.into()),
        }
    }
    Err(Error::Conflict)
}

fn publish_archive(
    staging: PathBuf,
    destination: &Path,
    cancel: &AtomicBool,
    result: Result<usize, Error>,
    cleanup: impl FnOnce(&Path) -> std::io::Result<()>,
) -> Result<usize, Error> {
    let result = result.and_then(|count| {
        if cancel.load(Relaxed) {
            return Err(Error::Cancelled);
        }
        move_entry(&staging, destination, false)?;
        Ok(count)
    });
    match result {
        Err(cause) => match cleanup(&staging) {
            Ok(()) => Err(cause),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Err(cause),
            Err(error) => {
                tracing::warn!(kind = ?error.kind(), "archive staging cleanup failed");
                Err(Error::ArchiveStaging {
                    staging,
                    cause: Box::new(cause),
                })
            }
        },
        success => success,
    }
}

fn write_archive(
    output: File,
    mut pending: Vec<(PathBuf, PathBuf)>,
    cancel: &AtomicBool,
) -> Result<usize, Error> {
    let mut zip = ZipWriter::new(output);
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .large_file(true);
    let mut count = 0;
    while let Some((source, relative)) = pending.pop() {
        if cancel.load(Relaxed) {
            return Err(Error::Cancelled);
        }
        count += 1;
        if count > MAX_ENTRIES || !safe_relative(&relative) {
            return Err(Error::InvalidInput);
        }
        let name = relative
            .to_str()
            .ok_or(Error::InvalidInput)?
            .replace('\\', "/");
        let metadata = check_metadata(&source)?;
        if metadata.is_dir() {
            zip.add_directory(format!("{name}/"), options)
                .map_err(zip_error)?;
            for entry in fs::read_dir(source)? {
                let entry = entry?;
                if pending.len() >= MAX_ENTRIES {
                    return Err(Error::InvalidInput);
                }
                pending.push((entry.path(), relative.join(entry.file_name())));
            }
        } else {
            zip.start_file(name, options).map_err(zip_error)?;
            transfer(&mut File::open(source)?, &mut zip, metadata.len(), cancel)?;
        }
    }
    zip.finish().map_err(zip_error)?.sync_all()?;
    Ok(count)
}

fn check_metadata(path: &Path) -> Result<fs::Metadata, Error> {
    let meta = fs::symlink_metadata(path)?;
    if meta.file_attributes() & 0x400 != 0 {
        return Err(Error::Unsupported);
    }
    Ok(meta)
}

fn safe_relative(path: &Path) -> bool {
    !path.as_os_str().is_empty()
        && path.components().all(|part| {
            let Component::Normal(name) = part else {
                return false;
            };
            let wide = name.encode_wide().collect::<Vec<_>>();
            child_name(&wide)
                && !wide.last().is_some_and(|unit| matches!(unit, 32 | 46))
                && !wide
                    .iter()
                    .any(|c| matches!(*c, 1..=31 | 34 | 42 | 60 | 62 | 63 | 124))
        })
}

fn ensure_subdirs(base: &Path, name: &Path) -> Result<(), Error> {
    let mut path = base.to_owned();
    for part in name.components() {
        path.push(part.as_os_str());
        match fs::create_dir(&path) {
            Ok(()) => {}
            Err(error)
                if error.kind() == std::io::ErrorKind::AlreadyExists
                    && check_metadata(&path)?.is_dir() => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

fn transfer(
    input: &mut impl Read,
    output: &mut impl Write,
    expected: u64,
    cancel: &AtomicBool,
) -> Result<(), Error> {
    let mut buffer = [0; 65_536];
    let mut written = 0_u64;
    loop {
        if cancel.load(Relaxed) {
            return Err(Error::Cancelled);
        }
        let amount = input.read(&mut buffer)?;
        if amount == 0 {
            break;
        }
        written = written
            .checked_add(amount as u64)
            .ok_or(Error::InvalidRecord)?;
        if written > expected {
            return Err(Error::InvalidRecord);
        }
        output.write_all(&buffer[..amount])?;
    }
    if written != expected {
        return Err(Error::InvalidRecord);
    }
    Ok(())
}

fn zip_error(error: zip::result::ZipError) -> Error {
    match error {
        zip::result::ZipError::Io(error) => error.into(),
        _ => Error::InvalidRecord,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    struct Fixture(PathBuf);

    impl Fixture {
        fn new() -> Self {
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            static SERIAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let id = SERIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let root = std::env::temp_dir().join(format!("key-shell-zip-{}-{stamp}-{id}", std::process::id()));
            fs::create_dir(&root).unwrap();
            Self(root)
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn zip_create_and_extract_publish_complete_outputs() {
        let fixture = Fixture::new();
        let source = fixture.0.join("source");
        fs::create_dir(&source).unwrap();
        let file = source.join("file.txt");
        fs::write(&file, b"original contents").unwrap();
        let zip = fixture.0.join("archive.zip");
        let output = fixture.0.join("output");
        let browser = Browser::start().unwrap();
        let ready = |result: Result<Request<usize>, Error>| {
            result
                .unwrap()
                .wait(Duration::from_secs(10))
                .unwrap()
                .unwrap()
        };
        assert_eq!(ready(browser.zip_create(zip.clone(), vec![source])), 2);
        assert_eq!(ready(browser.zip_extract(zip, output.clone(), 1024)), 2);
        assert_eq!(
            fs::read(output.join("source/file.txt")).unwrap(),
            b"original contents"
        );
        assert_eq!(fs::read_dir(&fixture.0).unwrap().count(), 3);
    }

    #[test]
    fn broken_archive_leaves_no_published_directory() {
        let fixture = Fixture::new();
        let root = &fixture.0;
        let mut zip = ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        zip.start_file("first.txt", stored).unwrap();
        zip.write_all(b"first").unwrap();
        zip.start_file("second.txt", stored).unwrap();
        let payload = b"this second payload is corruptible";
        zip.write_all(payload).unwrap();
        let mut bytes = zip.finish().unwrap().into_inner();
        let offset = bytes
            .windows(payload.len())
            .position(|part| part == payload)
            .unwrap();
        bytes[offset] ^= 1;
        let input = root.join("broken.zip");
        fs::write(&input, bytes).unwrap();
        let destination = root.join("unpacked");
        let browser = Browser::start().unwrap();
        let request = browser
            .zip_extract(input, destination.clone(), 1024)
            .unwrap();
        assert!(request.wait(Duration::from_secs(10)).is_err());
        assert!(!destination.exists());
        assert_eq!(fs::read_dir(root).unwrap().count(), 1);
    }

    #[test]
    fn publication_cancel_and_collision_leave_no_partial_file() {
        let fixture = Fixture::new();
        let staging = fixture.0.join("sample.partial");
        let destination = fixture.0.join("sample.zip");
        fs::write(&staging, b"prepared").unwrap();
        let cleanup = |path: &Path| fs::remove_file(path);
        assert!(matches!(
            publish_archive(
                staging.clone(),
                &destination,
                &AtomicBool::new(true),
                Ok(1),
                cleanup
            ),
            Err(Error::Cancelled)
        ));
        assert!(!staging.exists());
        assert!(!destination.exists());

        fs::write(&staging, b"prepared").unwrap();
        fs::write(&destination, b"new owner").unwrap();
        assert!(matches!(
            publish_archive(
                staging.clone(),
                &destination,
                &AtomicBool::new(false),
                Ok(1),
                cleanup
            ),
            Err(Error::Conflict)
        ));
        assert!(!staging.exists());
        assert_eq!(fs::read(&destination).unwrap(), b"new owner");
    }

    #[test]
    fn failed_rollback_reports_location_and_original_error() {
        let staging = PathBuf::from("staged");
        let error = publish_archive(
            staging.clone(),
            Path::new("destination"),
            &AtomicBool::new(false),
            Err(Error::InvalidRecord),
            |_| Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied)),
        )
        .unwrap_err();
        assert!(
            matches!(error, Error::ArchiveStaging { staging: path, cause } if path == staging && matches!(*cause, Error::InvalidRecord))
        );
    }
}

use super::*;
use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
use windows::Win32::{Foundation::HANDLE, Storage::FileSystem::*};

pub(super) fn update(
    file: &Path,
    stamp: &DeleteIdentity,
    prefix: &Path,
    add: &[PathBuf],
    remove: &[PathBuf],
) -> Result<usize, String> {
    update_with_receipt(file, stamp, prefix, add, remove).map(|(n, _)| n)
}

pub(super) fn update_with_receipt(
    file: &Path,
    stamp: &DeleteIdentity,
    prefix: &Path,
    add: &[PathBuf],
    remove: &[PathBuf],
) -> Result<(usize, Option<TargetStamp>), String> {
    let parent = file.parent().ok_or("缺少压缩包路径")?;
    if !file.is_absolute()
        || !file
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("zip"))
    {
        return Err("仅能更新 ZIP".into());
    }
    let actual = file.canonicalize().map_err(|e| e.to_string())?;
    for source in add {
        if !source.is_absolute()
            || actual.starts_with(source.canonicalize().map_err(|e| e.to_string())?)
        {
            return Err("不能将压缩包或上级文件夹添加到自身".into());
        }
    }
    let (src, key) = locked_target(file).ok_or("压缩包正被使用、只读或不支持安全替换")?;
    if stamp.volume != Some(key.volume)
        || stamp.index != Some((u64::from(key.id.0) << 32) | u64::from(key.id.1))
        || stamp.modified != ((u64::from(key.written.0) << 32) | u64::from(key.written.1))
        || stamp.size != ((u64::from(key.size.0) << 32) | u64::from(key.size.1))
    {
        return Err("确认后压缩包已变更，请刷新".into());
    }
    let streams = named_streams(file, HANDLE(src.as_raw_handle()))?;
    let backup = conflicts::backup_path(file)?;
    let tmp = parent.join(format!(
        ".luma-zip-{}-{}.partial",
        std::process::id(),
        TRANSFER_JOB_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let stage = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .access_mode(
            (FILE_GENERIC_WRITE
                | FILE_GENERIC_READ
                | DELETE
                | READ_CONTROL
                | WRITE_DAC
                | WRITE_OWNER)
                .0,
        )
        .share_mode(0)
        .open(&tmp)
        .map_err(|e| e.to_string())?;
    let result = (|| {
        let dup = |f: &std::fs::File| f.try_clone().map_err(|e| e.to_string());
        let n = file_engine::archive::rewrite_zip(dup(&src)?, dup(&stage)?, prefix, add, remove)
            .map_err(|e| friendly_error(&e))?;
        // 保留下载来源等备用流，持有读取句柄直到替换操作结束。
        let mut held = Vec::new();
        let idle = Flag::default();
        for (name, len) in &streams {
            let mut from = file.as_os_str().to_owned();
            from.push(name);
            let mut into = tmp.as_os_str().to_owned();
            into.push(name);
            let mut reader = std::fs::OpenOptions::new()
                .read(true)
                .share_mode((FILE_SHARE_READ | FILE_SHARE_DELETE).0)
                .open(from)
                .map_err(|e| format!("无法读取压缩包备用流，保留原件 · {e}"))?;
            let mut writer = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create_new(true)
                .share_mode(FILE_SHARE_DELETE.0)
                .open(into)
                .map_err(|e| format!("无法保留压缩包备用流，保留原件 · {e}"))?;
            if std::io::copy(&mut reader, &mut writer).map_err(|e| e.to_string())? != *len {
                return Err("压缩包备用流长度已变，保留原件".into());
            }
            writer.sync_all().map_err(|e| e.to_string())?;
            verify_named_stream(&reader, &writer, &idle, &idle)?;
            held.push((reader, writer));
        }
        if named_streams(file, HANDLE(src.as_raw_handle()))? != streams {
            return Err("压缩包备用流已变化，保留原件".into());
        }
        tracing::debug!(target:"luma_files::zip",streams=streams.len(),"verified");
        publish_locked_replacement(
            file,
            key,
            &backup,
            src,
            Some((
                &data_dir().join("replacements"),
                &stage,
                ReplacementMode::Copy,
            )),
            || rename_locked(&stage, file),
        )?;
        // 已发布的文件不能再按失败暂存文件清理。
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        let receipt = unsafe { GetFileInformationByHandle(HANDLE(stage.as_raw_handle()), &mut info) }
            .ok().map(|_| TargetStamp::from_info(info));
        Ok((n, receipt))
    })();
    if result.is_err() {
        discard_stage(HANDLE(stage.as_raw_handle()));
    }
    result
}

#[cfg(test)]
#[test]
fn zip_roundtrip() {
    let Some(root) = std::env::var_os("LUMA_OPS_LAB") else {
        return;
    };
    let dir = PathBuf::from(root).join("zip-write");
    std::fs::create_dir(&dir).unwrap();
    let f = dir.join("data.zip");
    let a = dir.join("目标.txt");
    std::fs::write(&f, b"PK\x05\x06\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0").unwrap();
    let zone = dir.join("data.zip:Zone.Identifier");
    let note = dir.join("data.zip:note");
    let marker = b"[ZoneTransfer]\r\nZoneId=3\r\n";
    std::fs::write(&zone, marker).unwrap();
    std::fs::write(&note, [0, 1, 2, 3, 255]).unwrap();
    let before = capture_delete_identity(&f).unwrap();
    std::fs::write(&a, b"original").unwrap();
    let add =
        |key: &DeleteIdentity| update(&f, key, Path::new("sub"), std::slice::from_ref(&a), &[]);
    assert_eq!(add(&before).unwrap(), 1);
    assert!(add(&before).is_err());
    assert_eq!(std::fs::read(&zone).unwrap(), marker);
    assert_eq!(std::fs::read(&note).unwrap(), [0, 1, 2, 3, 255]);
    std::fs::write(&a, b"updated").unwrap();
    assert_eq!(add(&capture_delete_identity(&f).unwrap()).unwrap(), 1);
    let rows =
        crate::engine_worker::parse_zip_central_directory(&std::fs::read(&f).unwrap()).unwrap();
    assert_eq!(rows.iter().find(|r| !r.is_dir).unwrap().size_bytes, 7);
    let member = PathBuf::from("sub/目标.txt");
    let read = dir.join("read.txt");
    file_engine::archive::extract_zip_member(&f, &member, &read, 100).unwrap();
    assert_eq!(std::fs::read(read).unwrap(), b"updated");
    let browser = Browser::start().unwrap();
    let (temp, items) = stage(&browser, &f, &dir, &TransferFlags::default()).unwrap();
    let dest = items.as_slice()[0].join("目标.txt");
    assert_eq!(std::fs::read(&dest).unwrap(), b"updated");
    drop(temp);
    assert!(!dest.exists());
    assert_eq!(
        update(
            &f,
            &capture_delete_identity(&f).unwrap(),
            Path::new(""),
            &[],
            &[member]
        )
        .unwrap(),
        1
    );
    assert_eq!(std::fs::read(&zone).unwrap(), marker);
    assert_eq!(std::fs::read(&note).unwrap(), [0, 1, 2, 3, 255]);
}

pub(super) fn stage(
    browser: &Browser,
    archive: &Path,
    dest: &Path,
    flags: &TransferFlags,
) -> Result<(crate::engine_worker::PreviewCache, TransferSources), String> {
    use crate::engine_worker::{PreviewCache, new_archive_cache_dir, register_archive_cache_dir};
    if !dest.is_absolute() || !dest.is_dir() || !archive.is_file() {
        return Err("请选择实际的压缩包与目标文件夹".into());
    }
    let cache = PreviewCache(new_archive_cache_dir(
        "preview",
        &archive.to_string_lossy(),
        "extract",
    )?);
    register_archive_cache_dir(&cache.0);
    let root = cache.0.join("contents");
    let req = browser
        .zip_extract(archive.to_owned(), root.clone(), 512 * 1024 * 1024)
        .map_err(|e| friendly_error(&e))?;
    loop {
        if flags.cancel.load(std::sync::atomic::Ordering::Acquire) {
            req.cancel();
        }
        if req
            .wait(Duration::from_millis(120))
            .map_err(|e| friendly_error(&e))?
            .is_some()
        {
            break;
        }
    }
    let mut paths = Vec::new();
    for item in root.read_dir().map_err(|e| e.to_string())? {
        let file = item.map_err(|e| e.to_string())?;
        if archive
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case(file.file_name()))
            && archive.parent().and_then(|p| p.canonicalize().ok()) == dest.canonicalize().ok()
        {
            return Err("压缩包中含有原包同名文件，请提取到新目录".into());
        }
        paths.push(file.path());
    }
    Ok((
        cache,
        TransferSources::new(paths).map_err(|_| "压缩包为空")?,
    ))
}

use super::*;
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};

#[derive(Clone, Copy, Debug)]
pub enum PackFormat {
    Tar,
    SevenZip,
    SevenZipFast,
    SevenZipUltra,
}

pub(super) fn pack_siblings(
    sources: &[PathBuf],
    format: PackFormat,
    cancel: &AtomicBool,
) -> Result<usize, Error> {
    let base = sources
        .first()
        .and_then(|p| p.parent())
        .ok_or(Error::InvalidInput)?;
    if !valid_location(base) || sources.len() > MAX_ENTRIES {
        return Err(Error::InvalidInput);
    }
    let tar = matches!(format, PackFormat::Tar);
    let ext = if tar { "tar" } else { "7z" };
    let exe = if tar {
        PathBuf::from(std::env::var_os("SystemRoot").ok_or(Error::Unsupported)?)
            .join("System32")
            .join("tar.exe")
    } else {
        ["ProgramFiles", "ProgramFiles(x86)"]
            .into_iter()
            .filter_map(std::env::var_os)
            .map(|p| PathBuf::from(p).join("7-Zip").join("7z.exe"))
            .find(|p| p.is_file())
            .ok_or(Error::Unsupported)?
    };
    if !exe.is_absolute() || !exe.is_file() {
        return Err(Error::Unsupported);
    }
    let mut names = Vec::new();
    for path in sources {
        if path.parent() != Some(base) || !valid_location(path) {
            return Err(Error::InvalidInput);
        }
        let name = path.file_name().ok_or(Error::InvalidInput)?;
        if !valid_member_path(Path::new(name)) {
            return Err(Error::InvalidInput);
        }
        names.push(Path::new(".").join(name));
    }
    let mut pending = sources.to_vec();
    let mut count = 0;
    while let Some(path) = pending.pop() {
        if cancel.load(Relaxed) {
            return Err(Error::Cancelled);
        }
        count += 1;
        if check_metadata(&path)?.is_dir() {
            for child in fs::read_dir(path)? {
                if count + pending.len() >= MAX_ENTRIES {
                    return Err(Error::InvalidInput);
                }
                pending.push(child?.path());
            }
        }
    }
    let stem = if sources.len() == 1 {
        sources[0]
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned()
    } else {
        "归档".into()
    };
    let mut suffix = 0;
    let (parent, dest) = loop {
        if cancel.load(Relaxed) {
            return Err(Error::Cancelled);
        }
        let file = if suffix == 0 {
            format!("{stem}.{ext}")
        } else {
            format!("{stem} ({suffix}).{ext}")
        };
        match archive_destination(&base.join(file)) {
            Err(Error::Conflict) if suffix < 9999 => suffix += 1,
            other => break other?,
        }
    };
    let (dir, ()) = stage_archive(&parent, &dest, |p| fs::create_dir(p))?;
    let output = dir.join(format!("output.{ext}"));
    let result = (|| {
        let mut cmd = Command::new(exe);
        cmd.current_dir(base)
            .creation_flags(0x08000000)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        if tar {
            cmd.arg("-cf").arg(&output).arg("--");
        } else {
            cmd.args([
                "a",
                "-t7z",
                "-spd",
                "-mmt=2",
                match format {
                    PackFormat::SevenZipFast => "-mx=1",
                    PackFormat::SevenZipUltra => "-mx=9",
                    _ => "-mx=5",
                },
            ])
            .arg(&output)
            .arg("--");
        }
        let mut child = cmd.args(&names).spawn()?;
        loop {
            if cancel.load(Relaxed) {
                let _ = child.kill();
                let _ = child.wait();
                return Err(Error::Cancelled);
            }
            if let Some(status) = child.try_wait()? {
                tracing::debug!(?format, code=?status.code(), count, "pack_exit");
                if !status.success() {
                    return Err(Error::Unsupported);
                }
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(60));
        }
        if !check_metadata(&output)?.is_file() {
            return Err(Error::InvalidInput);
        }
        Ok(count)
    })();
    let published = publish_archive(output, &dest, cancel, result, |p| fs::remove_file(p));
    if fs::remove_dir(dir).is_err() {
        tracing::warn!("pack_stage_retained");
    }
    published
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "专用客机，需要 7-Zip 与系统 tar"]
    fn pack_roundtrip() {
        let root = std::env::temp_dir().join(format!("pack-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let dir = root.join("中文 目录");
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("内容.txt"), b"hello").unwrap();
        let file = root.join("-test.txt");
        fs::write(&file, b"test").unwrap();
        let paths = [dir, file];
        for ext in ["tar", "7z"] {
            fs::write(root.join(format!("归档.{ext}")), b"preserve").unwrap();
        }
        for (i, format) in [
            PackFormat::Tar,
            PackFormat::SevenZip,
            PackFormat::SevenZipFast,
            PackFormat::SevenZipUltra,
        ]
        .into_iter()
        .enumerate()
        {
            assert!(matches!(
                pack_siblings(&paths, format, &AtomicBool::new(true)),
                Err(Error::Cancelled)
            ));
            assert_eq!(
                pack_siblings(&paths, format, &AtomicBool::new(false)).unwrap(),
                3
            );
            let ext = if i == 0 { "tar" } else { "7z" };
            let archive = root.join(format!("归档 ({}).{ext}", i.max(1)));
            assert_eq!(
                fs::read(root.join(format!("归档.{ext}"))).unwrap(),
                b"preserve"
            );
            let out = root.join(format!("out{i}"));
            let tool =
                PathBuf::from(std::env::var_os("ProgramFiles").unwrap()).join(r"7-Zip\7z.exe");
            assert!(
                Command::new(tool)
                    .arg("x")
                    .arg(archive)
                    .arg(format!("-o{}", out.display()))
                    .status()
                    .unwrap()
                    .success()
            );
            assert_eq!(fs::read(out.join("中文 目录/内容.txt")).unwrap(), b"hello");
            assert_eq!(fs::read(out.join("-test.txt")).unwrap(), b"test");
        }
    }
}

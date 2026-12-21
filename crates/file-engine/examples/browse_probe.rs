#[cfg(not(windows))]
fn main() {
    eprintln!("The folder browser probe requires Windows");
    std::process::exit(1);
}

#[cfg(windows)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use key_shell_file_engine::{
        Browser, DirectoryChange, Error, KnownFolder, ListOptions, Locator, Place,
    };
    use std::ffi::{OsStr, OsString};
    use std::io::Write;
    use std::os::windows::fs::OpenOptionsExt;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};

    let timeout = Duration::from_secs(10);
    let mut args = std::env::args_os().skip(1);
    let root = PathBuf::from(
        args.next()
            .ok_or("expected a new absolute fixture directory")?,
    );
    let unc = args.next().map(PathBuf::from);
    if !root.is_absolute() || args.next().is_some() {
        return Err("expected a fixture directory and optional corresponding UNC path".into());
    }
    std::fs::create_dir(&root)?;
    std::fs::create_dir(root.join("00-folder"))?;
    std::fs::File::create_new(root.join("01-file.txt"))?.write_all(b"key-shell browse")?;
    std::fs::File::create_new(root.join("02-旧名字.txt"))?;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .attributes(0x2)
        .open(root.join("03-hidden.txt"))?;

    let browser = Browser::start()?;
    let places = browser
        .get_places()?
        .wait(timeout)?
        .ok_or("get places timed out")?;
    if !places.contains(&Place::KnownFolder(KnownFolder::Profile))
        || !places.iter().any(|p| matches!(p, Place::Drive(_)))
    {
        return Err("expected drives and known folders".into());
    }
    let profile = browser
        .resolve_location(Locator::KnownFolder(KnownFolder::Profile))?
        .wait(timeout)?
        .ok_or("known folder resolution timed out")?;
    if !profile.path().is_absolute() {
        return Err("known folder is not an absolute location".into());
    }
    let location = browser
        .resolve_location(Locator::Path(root.clone()))?
        .wait(timeout)?
        .ok_or("resolve timed out")?;
    let options = ListOptions::default();
    let first = browser
        .list_entries(1, location.clone(), options, None, 2)?
        .wait(timeout)?
        .ok_or("first page timed out")?;
    let cursor = first.next_cursor.clone().ok_or("missing continuation")?;
    if first.total_entries != 3
        || first.entries[0].name != OsStr::new("00-folder")
        || first.entries[1].size != Some(16)
        || first
            .entries
            .iter()
            .any(|entry| entry.item.is_none() || entry.modified.is_none())
    {
        return Err("incorrect folder/name/size/identity metadata".into());
    }
    println!(
        "PLACES_PAGINATION=OK visible={} snapshot={}",
        first.total_entries, first.snapshot_id
    );

    let watch = browser.watch_location(location.clone(), None)?;
    if watch
        .wait(timeout)?
        .ok_or("watch readiness timed out")?
        .change
        != DirectoryChange::Ready
    {
        return Err("expected the watcher to arm before the mutation".into());
    }
    let before = OsString::from("02-旧名字.txt");
    let after = OsString::from("02-新名字.txt");
    let changed = Instant::now();
    std::fs::rename(root.join(&before), root.join(&after))?;
    let expected = DirectoryChange::Renamed {
        from: before.clone(),
        to: after.clone(),
    };
    loop {
        if changed.elapsed() >= timeout {
            return Err("native rename event timed out".into());
        }
        if let Some(event) = watch.wait(Duration::from_millis(250))?
            && event.change == expected
        {
            println!(
                "NATIVE_RENAME=OK sequence={} elapsed_ms={}",
                event.sequence,
                changed.elapsed().as_millis()
            );
            break;
        }
    }
    let second = browser
        .list_entries(2, location.clone(), options, Some(cursor.clone()), 2)?
        .wait(timeout)?
        .ok_or("continuation timed out")?;
    if second.snapshot_id != first.snapshot_id || second.entries[0].name != before {
        return Err("continuation changed its snapshot".into());
    }
    let filter = ListOptions {
        include_hidden: true,
        ..options
    };
    let fresh = browser
        .list_entries(3, location.clone(), filter, None, 10)?
        .wait(timeout)?
        .ok_or("refresh timed out")?;
    if fresh.snapshot_id == first.snapshot_id
        || fresh.total_entries != 4
        || fresh.entries[2].name != after
    {
        return Err("refresh did not include the updated or hidden entry".into());
    }
    let mismatched = browser
        .list_entries(4, location.clone(), filter, Some(cursor), 2)?
        .wait(timeout);
    if !matches!(mismatched, Err(Error::SnapshotExpired)) {
        return Err("mixed page parameters were accepted".into());
    }
    println!("SNAPSHOT_REFRESH=OK visible={}", fresh.total_entries);

    let resumed = browser.watch_location(location.clone(), Some(first.snapshot_id))?;
    if resumed
        .wait(timeout)?
        .ok_or("resumed watch timed out")?
        .change
        != DirectoryChange::Ready
        || resumed
            .wait(timeout)?
            .ok_or("watch reset timed out")?
            .change
            != DirectoryChange::ResetRequired
    {
        return Err("watch starting from a past snapshot must request a reset".into());
    }
    watch.cancel();
    resumed.cancel();
    for subscription in [&watch, &resumed] {
        let deadline = Instant::now() + timeout;
        loop {
            match subscription.wait(Duration::from_millis(250)) {
                Err(Error::Closed) => break,
                _ if Instant::now() < deadline => {}
                result => {
                    return Err(format!("watch cancellation did not close: {result:?}").into());
                }
            }
        }
    }
    println!("WATCH_CANCEL_RESET=OK");

    if let Some(unc) = unc {
        let remote = browser
            .resolve_location(Locator::Path(unc))?
            .wait(timeout)?
            .ok_or("UNC resolve timed out")?;
        let listing = browser
            .list_entries(5, remote, options, None, 10)?
            .wait(timeout)?
            .ok_or("UNC list timed out")?;
        if listing.total_entries != 3 || listing.entries[2].name != after {
            return Err("UNC listing differs from fixture".into());
        }
        println!("UNC_LIST=OK");
    }

    let child_path = root.join("00-folder");
    let child = browser
        .resolve_location(Locator::Path(child_path.clone()))?
        .wait(timeout)?
        .ok_or("child resolve timed out")?;
    std::fs::rename(&child_path, root.join("00-original"))?;
    std::fs::create_dir(&child_path)?;
    let stale = browser
        .list_entries(6, child, options, None, 10)?
        .wait(timeout);
    if !matches!(stale, Err(Error::StaleReference)) {
        return Err("reused folder path retained prior identity".into());
    }
    if !location
        .path()
        .starts_with(root.parent().unwrap_or(Path::new("")))
    {
        return Err("fixture location changed".into());
    }
    println!("DIRECTORY_IDENTITY=OK");
    Ok(())
}

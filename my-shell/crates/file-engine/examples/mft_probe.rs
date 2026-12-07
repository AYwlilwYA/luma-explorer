#[cfg(not(windows))]
fn main() {
    eprintln!("The NTFS probe requires Windows");
    std::process::exit(1);
}

#[cfg(windows)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use key_shell_file_engine::{
        Browser, Engine, IndexState, ListOptions, Locator, Match, Query, SearchPage,
    };
    use std::error::Error;
    use std::io::Write;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};

    fn arguments() -> Result<(char, PathBuf, PathBuf), Box<dyn Error>> {
        let mut args = std::env::args_os().skip(1);
        let drive_arg = args
            .next()
            .ok_or("expected drive letter, database path and new fixture directory")?;
        let drive = drive_arg.to_str().ok_or("invalid drive letter")?;
        if drive.len() != 1 || !drive.as_bytes()[0].is_ascii_alphabetic() {
            return Err("expected one ASCII drive letter".into());
        }
        let database = PathBuf::from(args.next().ok_or("missing database path")?);
        let fixture = PathBuf::from(args.next().ok_or("missing fixture directory")?);
        if !database.is_absolute() || !fixture.is_absolute() || args.next().is_some() {
            return Err("expected exactly two absolute paths following the drive letter".into());
        }
        Ok((
            char::from(drive.as_bytes()[0]).to_ascii_uppercase(),
            database,
            fixture,
        ))
    }

    fn wait_ready(engine: &Engine, timeout: Duration) -> Result<(), Box<dyn Error>> {
        let start = Instant::now();
        let mut next_report = Duration::from_secs(15);
        loop {
            let status = engine.index_status();
            match status.state {
                IndexState::Ready => return Ok(()),
                IndexState::Building | IndexState::Rebuilding | IndexState::CatchingUp => {}
                _ => return Err(format!("index unavailable: {status:?}").into()),
            }
            if start.elapsed() >= timeout {
                return Err(format!("waiting for index timed out: {status:?}").into());
            }
            if start.elapsed() >= next_report {
                println!(
                    "INDEX_PROGRESS elapsed_s={} scanned_records={:?} state={:?}",
                    start.elapsed().as_secs(),
                    status.scanned_records,
                    status.state
                );
                next_report += Duration::from_secs(15);
            }
            std::thread::sleep(Duration::from_millis(150));
        }
    }

    fn search(engine: &Engine, name: &str) -> Result<SearchPage, Box<dyn Error>> {
        let task = engine.search(Query::by_name(1, name, Match::Exact, 10))?;
        let result = task
            .wait(Duration::from_secs(5))?
            .ok_or("search timed out")?;
        result
            .page
            .ok_or_else(|| format!("no search snapshot: {:?}", result.coverage).into())
    }

    fn has_path(page: &SearchPage, name: &str, fixture_root: &Path) -> bool {
        page.items.iter().any(|entry| {
            entry.display_name == name && entry.relative_path.ends_with(fixture_root.join(name))
        })
    }

    let (drive, database, fixture) = arguments()?;
    if database.exists() {
        return Err("the probe expects a new database file".into());
    }
    let root = PathBuf::from(format!("{drive}:\\"));
    let relative = fixture.strip_prefix(&root)?.to_owned();
    std::fs::create_dir(&fixture)?;
    let marker = fixture
        .file_name()
        .and_then(|value| value.to_str())
        .ok_or("invalid fixture name")?;
    let before = format!("{marker}-before.txt");
    let after = format!("{marker}-after.txt");
    let restarted = format!("{marker}-restart.txt");
    std::fs::File::create_new(fixture.join(&before))?.write_all(b"key-shell NTFS probe\n")?;
    let link_names = [
        format!("{marker}-link-a.txt"),
        format!("{marker}-link-b.txt"),
    ];
    std::fs::File::create_new(fixture.join(&link_names[0]))?;
    std::fs::hard_link(fixture.join(&link_names[0]), fixture.join(&link_names[1]))?;

    let start = Instant::now();
    let engine = Engine::start(drive, &database)?;
    wait_ready(&engine, Duration::from_secs(900))?;
    let baseline = search(&engine, &before)?;
    if !has_path(&baseline, &before, &relative) {
        return Err("baseline fixture is missing".into());
    }
    println!(
        "BASELINE=OK version={} elapsed_ms={}",
        baseline.snapshot_id,
        start.elapsed().as_millis()
    );
    let mut linked_names_visible = 0;
    for name in &link_names {
        linked_names_visible += usize::from(has_path(&search(&engine, name)?, name, &relative));
    }
    println!("WHOLE_VOLUME_HARD_LINK_NAMES={linked_names_visible}/2");

    let browser = Browser::start()?;
    let location = browser
        .resolve_location(Locator::Path(fixture.clone()))?
        .wait(Duration::from_secs(5))?
        .ok_or("browser location timed out")?;
    let listing = browser
        .list_entries(2, location, ListOptions::default(), None, 10)?
        .wait(Duration::from_secs(5))?
        .ok_or("browser listing timed out")?;
    let browsed = listing
        .entries
        .iter()
        .find(|entry| entry.display_name == before)
        .and_then(|entry| entry.item.as_ref())
        .ok_or("browser fixture identity is missing")?;
    let indexed = baseline
        .items
        .iter()
        .find(|entry| {
            entry.display_name == before && entry.relative_path.ends_with(relative.join(&before))
        })
        .ok_or("indexed fixture identity is missing")?;
    if browsed != &indexed.item {
        return Err("browser identity and MFT identity disagree".into());
    }
    println!("BROWSE_SEARCH_IDENTITY=OK");

    std::fs::rename(fixture.join(&before), fixture.join(&after))?;
    engine.refresh_index()?;
    let start = Instant::now();
    loop {
        let page = search(&engine, &after)?;
        if page.snapshot_id > baseline.snapshot_id && has_path(&page, &after, &relative) {
            if has_path(&search(&engine, &before)?, &before, &relative) {
                return Err("old name remains visible".into());
            }
            println!(
                "USN_RENAME=OK version={} elapsed_ms={}",
                page.snapshot_id,
                start.elapsed().as_millis()
            );
            break;
        }
        if start.elapsed() > Duration::from_secs(15) {
            return Err("USN rename did not reach the index".into());
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    engine.shutdown();

    let mut query = Query::by_name(8, "", Match::Contains, 10);
    query.filter.within = Some(relative.clone());
    query.filter.path_contains = Some(after.clone());
    query.filter.min_size = Some(1);
    let read_only = browser
        .search_committed_index(drive, database.clone(), query)?
        .wait(Duration::from_secs(5))?
        .ok_or("read-only query timed out")?;
    let page = read_only.page.ok_or("read-only index is unavailable")?;
    if read_only.coverage.state != IndexState::ReadOnly || !has_path(&page, &after, &relative) {
        return Err("read-only index did not return the scoped file".into());
    }
    println!("COMMITTED_INDEX_PATH_AND_SIZE=OK");

    std::fs::rename(fixture.join(&after), fixture.join(&restarted))?;
    let start = Instant::now();
    let engine = Engine::start(drive, database)?;
    wait_ready(&engine, Duration::from_secs(15))?;
    let page = search(&engine, &restarted)?;
    if !has_path(&page, &restarted, &relative) {
        return Err("restart did not replay the saved checkpoint".into());
    }
    println!(
        "RESTART_REPLAY=OK version={} elapsed_ms={}",
        page.snapshot_id,
        start.elapsed().as_millis()
    );
    engine.shutdown();
    Ok(())
}

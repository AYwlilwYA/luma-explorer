#[cfg(not(windows))]
fn main() {
    eprintln!("This probe requires Windows");
}

#[cfg(windows)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use key_shell_file_engine::{Browser, Error, Request};
    use std::io::Write;
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    fn ready<T>(request: Request<T>) -> Result<T, Box<dyn std::error::Error>> {
        request
            .wait(Duration::from_secs(15))?
            .ok_or_else(|| "request timed out".into())
    }

    let root = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .ok_or("missing fixture directory")?,
    );
    let browser = Browser::start()?;
    let path = root.join("file & [\u{4e2d}\u{6587}].txt");
    std::fs::File::create_new(&path)?.write_all(b"probe payload")?;
    let file = ready(browser.resolve_file_target(path.clone())?)?;
    let default =
        ready(browser.query_default_app(file.clone())?)?.ok_or("TXT association missing")?;
    let mut choices = ready(browser.list_open_with(file.clone())?)?;
    assert_eq!(
        choices.default_app.as_ref().map(|app| &app.prog_id),
        Some(&default.prog_id)
    );
    assert!(!choices.applications.is_empty());
    let count = choices.applications.len();
    let icons = choices
        .applications
        .iter()
        .filter_map(|choice| choice.icon.clone())
        .filter(|icon| {
            browser
                .open_app_icon(icon.clone(), 32)
                .ok()
                .and_then(|job| ready(job).ok())
                .is_some_and(|image| image.width > 0 && image.height > 0)
        })
        .count();
    assert!(icons > 0);
    let other = Browser::start()?;
    let choice = choices.applications.pop().ok_or("missing test choice")?;
    assert!(matches!(
        other.open_with_choice(choice.token),
        Err(Error::StaleReference)
    ));
    println!("ASSOCIATED_CHOICES={count} ICONS={icons} DEFAULT_QUERY=OK");

    for name in ["no-extension", "unknown.ks-open-fixture-f09f64"] {
        let unknown_path = root.join(name);
        std::fs::File::create_new(&unknown_path)?.write_all(b"unknown")?;
        let unknown = ready(browser.resolve_file_target(unknown_path)?)?;
        let choices = ready(browser.list_open_with(unknown.clone())?)?;
        assert!(
            choices.default_app.is_none(),
            "{name} unexpectedly has a default: {:?}",
            choices.default_app
        );
        if name == "no-extension" {
            assert!(choices.applications.is_empty());
        }
        println!(
            "{name}: NO_DEFAULT, ALTERNATIVES={}",
            choices.applications.len()
        );
        assert!(matches!(
            browser
                .open_default_file(unknown)?
                .wait(Duration::from_secs(15)),
            Err(Error::NoFileAssociation)
        ));
    }
    assert!(matches!(
        browser
            .inspect_open_program(file.clone())?
            .wait(Duration::from_secs(15)),
        Err(Error::Unsupported)
    ));

    let exe = ready(browser.resolve_file_target(root.join("open-fixture.exe"))?)?;
    let program = ready(browser.inspect_open_program(exe.clone())?)?;
    let pid = ready(browser.open_with_program(file.clone(), program.token)?)?;
    assert_ne!(pid, 0);
    let output = path.with_extension("received");
    let start = Instant::now();
    while !output.is_file() && start.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(30));
    }
    assert_eq!(std::fs::read(&output)?, b"probe payload");
    let after = ready(browser.query_default_app(file.clone())?)?
        .ok_or("TXT association unexpectedly missing")?;
    assert_eq!(default.prog_id, after.prog_id);
    std::fs::rename(&path, path.with_extension("moved"))?;
    let program = ready(browser.inspect_open_program(exe)?)?;
    let request = browser.open_with_program(file, program.token)?;
    assert!(matches!(
        request.wait(Duration::from_secs(15)),
        Err(Error::StaleReference | Error::NotFound)
    ));
    println!("ONE_TIME_PROGRAM_UTF16_PATH=OK DEFAULT_UNCHANGED=OK STALE_SELECTION_REJECTED=OK");
    Ok(())
}

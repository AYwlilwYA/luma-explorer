#[cfg(not(windows))]
fn main() {
    eprintln!("This probe requires Windows");
}

#[cfg(windows)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use key_shell_file_engine::operations::{Collision, FileAction, ItemResult, Target};
    use key_shell_file_engine::shell::{ImageKind, ShellLocation, ShellRoot};
    use key_shell_file_engine::{Browser, ListOptions, Locator, Request};
    use std::path::PathBuf;
    use std::time::Duration;

    fn ready<T>(request: Request<T>) -> Result<T, Box<dyn std::error::Error>> {
        request
            .wait(Duration::from_secs(30))?
            .ok_or_else(|| "request timed out".into())
    }

    let root: PathBuf = std::env::args_os()
        .nth(1)
        .ok_or("expected absolute new fixture path")?
        .into();
    if !root.is_absolute() {
        return Err("fixture must be an absolute new path".into());
    }
    std::fs::create_dir(&root)?;
    let browser = Browser::start()?;
    let folder = ready(browser.resolve_location(Locator::Path(root.clone()))?)?;
    let report = ready(
        browser
            .file_batch(
                vec![
                    FileAction::NewFile {
                        folder: folder.clone(),
                        name: "example.txt".into(),
                    },
                    FileAction::NewFile {
                        folder: folder.clone(),
                        name: "example.txt".into(),
                    },
                    FileAction::NewDirectory {
                        folder: folder.clone(),
                        name: "folder".into(),
                    },
                ],
                Collision::Fail,
            )?
            .request,
    )?;
    assert!(matches!(
        report.as_slice(),
        [
            ItemResult::Done { .. },
            ItemResult::Failed(key_shell_file_engine::Error::Conflict),
            ItemResult::Done { .. }
        ]
    ));
    std::fs::write(root.join("example.txt"), b"hello engine")?;
    let page = ready(browser.list_entries(1, folder.clone(), ListOptions::default(), None, 20)?)?;
    let item = page
        .entries
        .iter()
        .find(|entry| entry.name == "example.txt")
        .ok_or("fixture not listed")?;
    let target = Target::from_entry(folder.clone(), item)?;
    let mut report = ready(
        browser
            .file_batch(
                vec![
                    FileAction::Copy {
                        source: target.clone(),
                        folder: folder.clone(),
                        name: "copied.txt".into(),
                    },
                    FileAction::Rename {
                        source: target,
                        name: "renamed.txt".into(),
                    },
                ],
                Collision::Fail,
            )?
            .request,
    )?;
    assert_eq!(std::fs::read(root.join("copied.txt"))?, b"hello engine");
    let ItemResult::Done {
        undo: Some(undo), ..
    } = report.pop().ok_or("missing rename result")?
    else {
        return Err("rename did not provide undo".into());
    };
    let journal = root.join("undo.sqlite3");
    let undo_id = ready(browser.save_undo(journal.clone(), undo)?)?;
    let reopened = Browser::start()?;
    let saved = ready(reopened.undo_history(journal.clone(), 10)?)?;
    assert_eq!(
        saved,
        [(
            undo_id,
            key_shell_file_engine::operations::UndoState::Available
        )]
    );
    let report = ready(reopened.apply_saved_undo(journal.clone(), undo_id)?)?;
    assert!(matches!(report, ItemResult::Done { .. }));
    let saved = ready(reopened.undo_history(journal, 10)?)?;
    assert_eq!(
        saved,
        [(
            undo_id,
            key_shell_file_engine::operations::UndoState::Completed
        )]
    );
    std::fs::hard_link(root.join("example.txt"), root.join("alias.txt"))?;
    assert_eq!(
        ready(browser.hard_link_names(root.join("example.txt"))?)?.len(),
        2
    );
    println!("OPERATIONS_COPY_RENAME_UNDO_CONFLICT_LINKS=OK");

    assert_eq!(
        ready(browser.zip_create(root.join("sample.zip"), vec![root.join("example.txt")])?)?,
        1
    );
    assert_eq!(
        ready(browser.zip_extract(root.join("sample.zip"), root.join("unpacked"), 1024)?)?,
        1
    );
    assert_eq!(
        std::fs::read(root.join("unpacked").join("example.txt"))?,
        b"hello engine"
    );
    let malicious = std::fs::File::create_new(root.join("unsafe.zip"))?;
    let mut zip = zip::ZipWriter::new(malicious);
    zip.start_file("../escaped.txt", zip::write::SimpleFileOptions::default())?;
    use std::io::Write;
    zip.write_all(b"unsafe path fixture")?;
    zip.finish()?;
    assert!(
        matches!(ready(browser.zip_extract(root.join("unsafe.zip"), root.join("rejected"), 1024)?), Err(error) if error.downcast_ref::<key_shell_file_engine::Error>().is_some_and(|e| matches!(e, key_shell_file_engine::Error::InvalidInput)))
    );
    assert!(!root.join("rejected").exists());
    println!("ZIP_ROUNDTRIP_AND_TRAVERSAL_REJECTION=OK");

    ready(browser.create_shortcut(root.join("sample.lnk"), root.join("example.txt"))?)?;
    let link = ready(browser.read_shortcut(root.join("sample.lnk"))?)?;
    assert_eq!(
        std::fs::canonicalize(link)?,
        std::fs::canonicalize(root.join("example.txt"))?
    );
    let info = ready(browser.security_descriptor(root.join("example.txt"))?)?;
    assert!(info.contains("D:"));
    assert_eq!(ready(browser.cloud_state(root.join("example.txt"))?)?, 0);
    let here = ShellLocation::Path(root.join("example.txt"));
    let image = ready(browser.shell_image(here.clone(), 32, ImageKind::Icon, false)?)?;
    assert_eq!(
        image.bgra.len(),
        image.width as usize * image.height as usize * 4
    );
    let result = ready(browser.shell_properties(here, vec!["System.Size".into()])?)?;
    assert!(result[0].1.is_some());
    let sources = [
        ShellLocation::Path(root.join("example.txt")),
        ShellLocation::Path(root.join("sample.lnk")),
    ];
    let transferred = key_shell_file_engine::interop::with_transfer_data(
        &sources,
        key_shell_file_engine::interop::transfer_items,
    )?;
    assert_eq!(transferred.len(), 2);
    let paths = [root.join("example.txt"), root.join("sample.lnk")];
    assert_drag_formats(&sources, &paths)?;
    let roots = ready(browser.shell_children(ShellLocation::Root(ShellRoot::ThisPc))?)?;
    assert!(!roots.is_empty());
    let library = ready(browser.shell_children(ShellLocation::Root(ShellRoot::Libraries))?)?;
    println!(
        "SHELL_ROOTS_DETAILS_LINKS=OK this_pc={} libraries={}",
        roots.len(),
        library.len()
    );

    let page = ready(browser.list_entries(2, folder.clone(), ListOptions::default(), None, 30)?)?;
    let item = page
        .entries
        .iter()
        .find(|entry| entry.name == "copied.txt")
        .ok_or("copy not found")?;
    let target = Target::from_entry(folder, item)?;
    let mut report = ready(
        browser
            .file_batch(vec![FileAction::Recycle(target)], Collision::Fail)?
            .request,
    )?;
    let recycle_result = report.pop().ok_or("missing recycle result")?;
    let ItemResult::Done {
        recycled: Some(recycled),
        undo: None,
        ..
    } = recycle_result
    else {
        return Err(format!("recycle receipt unavailable: {recycle_result:?}").into());
    };
    assert!(!root.join("copied.txt").exists());
    let report = ready(
        browser
            .file_batch(vec![FileAction::Restore(recycled)], Collision::Fail)?
            .request,
    )?;
    if !matches!(
        report.as_slice(),
        [ItemResult::Failed(
            key_shell_file_engine::Error::Unsupported
        )]
    ) {
        return Err(format!("unexpected restore result: {report:?}").into());
    }
    assert!(!root.join("copied.txt").exists());
    println!("WINDOWS_RECYCLE_AND_NATIVE_RESTORE_BLOCK=OK");

    std::fs::create_dir(root.join("engine-trash"))?;
    let vault = ready(browser.resolve_location(Locator::Path(root.join("engine-trash")))?)?;
    let original = ready(browser.resolve_location(Locator::Path(root.clone()))?)?;
    let view =
        ready(browser.list_entries(4, original.clone(), ListOptions::default(), None, 100)?)?;
    let selected = view
        .entries
        .iter()
        .find(|row| row.name == "example.txt")
        .ok_or("trash fixture absent")?;
    let source = Target::from_entry(original, selected)?;
    let mut outcomes = ready(
        browser
            .file_batch(vec![FileAction::Trash { source, vault }], Collision::Fail)?
            .request,
    )?;
    let result = outcomes.pop().ok_or("trash outcome absent")?;
    let ItemResult::Done {
        undo: Some(undo), ..
    } = result
    else {
        return Err(format!("engine trash failed: {result:?}").into());
    };
    assert!(!root.join("example.txt").exists());
    let journal = root.join("undo.sqlite3");
    let id = ready(browser.save_undo(journal.clone(), undo)?)?;
    assert!(matches!(
        ready(browser.apply_saved_undo(journal, id)?)?,
        ItemResult::Done { .. }
    ));
    assert_eq!(std::fs::read(root.join("example.txt"))?, b"hello engine");
    println!("ENGINE_TRASH_AND_SILENT_RESTORE=OK");

    if let Some(destination) = std::env::args_os().nth(2) {
        let destination = PathBuf::from(destination);
        assert!(destination.is_absolute());
        std::fs::create_dir(&destination)?;
        let source_dir = root.join("folder");
        std::fs::create_dir(source_dir.join("nested"))?;
        std::fs::write(
            source_dir.join("nested").join("file.txt"),
            b"cross volume fixture",
        )?;
        let source_root = ready(browser.resolve_location(Locator::Path(root.clone()))?)?;
        let dest_root = ready(browser.resolve_location(Locator::Path(destination.clone()))?)?;
        let page = ready(browser.list_entries(
            3,
            source_root.clone(),
            ListOptions::default(),
            None,
            100,
        )?)?;
        let row = page
            .entries
            .iter()
            .find(|entry| entry.name == "folder")
            .ok_or("source directory not listed")?;
        let source = Target::from_entry(source_root, row)?;
        let mut result = ready(
            browser
                .file_batch(
                    vec![FileAction::Move {
                        source,
                        folder: dest_root,
                        name: "moved".into(),
                    }],
                    Collision::Fail,
                )?
                .request,
        )?;
        let outcome = result.pop().ok_or("missing move result")?;
        let ItemResult::Done {
            retained_source: Some(recovery),
            ..
        } = outcome
        else {
            return Err(format!("cross-volume move failed: {outcome:?}").into());
        };
        assert!(!source_dir.exists());
        assert_eq!(
            std::fs::read(destination.join("moved/nested/file.txt"))?,
            b"cross volume fixture"
        );
        assert_eq!(
            std::fs::read(recovery.join("nested/file.txt"))?,
            b"cross volume fixture"
        );
        println!("CROSS_VOLUME_DIRECTORY_MOVE_AND_RETAINED_ORIGINAL=OK");
    }
    Ok(())
}

#[cfg(windows)]
fn assert_drag_formats(
    sources: &[key_shell_file_engine::shell::ShellLocation],
    paths: &[std::path::PathBuf],
) -> Result<(), key_shell_file_engine::Error> {
    use key_shell_file_engine::{
        Error,
        interop::{DragMode, with_drag_data},
    };
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL};
    use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    use windows::Win32::System::Ole::{CF_HDROP, CF_UNICODETEXT, ReleaseStgMedium};
    use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
    let format = |id: u16| FORMATETC {
        cfFormat: id,
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
        ..Default::default()
    };
    let text = format(CF_UNICODETEXT.0);
    let files = format(CF_HDROP.0);
    let expected: Vec<u16> = paths[0]
        .as_os_str()
        .encode_wide()
        .chain([13, 10])
        .chain(paths[1].as_os_str().encode_wide())
        .chain([0])
        .collect();
    for (mode, want_files, want_text) in [
        (DragMode::Files, true, false),
        (DragMode::Paths, false, true),
        (DragMode::FilesAndPaths, true, true),
    ] {
        with_drag_data(sources, mode, |object| {
            let have_files = unsafe { object.QueryGetData(&files) }.is_ok();
            let have_text = unsafe { object.QueryGetData(&text) }.is_ok();
            if have_files != want_files || (want_text && !have_text) {
                return Err(Error::InvalidRecord);
            }
            if want_files {
                let mut data = unsafe { object.GetData(&files) }
                    .map_err(|e| Error::Windows(e.code().0 as u32))?;
                let count = unsafe { DragQueryFileW(HDROP(data.u.hGlobal.0), u32::MAX, None) };
                unsafe { ReleaseStgMedium(&mut data) };
                if count as usize != paths.len() {
                    return Err(Error::InvalidRecord);
                }
            }
            if want_text {
                let mut data = unsafe { object.GetData(&text) }
                    .map_err(|e| Error::Windows(e.code().0 as u32))?;
                let memory = unsafe { data.u.hGlobal };
                let bytes = unsafe { GlobalSize(memory) };
                let ptr = unsafe { GlobalLock(memory) }.cast::<u16>();
                let valid = !ptr.is_null()
                    && bytes >= expected.len() * 2
                    && unsafe { std::slice::from_raw_parts(ptr, expected.len()) } == expected;
                if !ptr.is_null() {
                    let _ = unsafe { GlobalUnlock(memory) };
                }
                unsafe { ReleaseStgMedium(&mut data) };
                if !valid {
                    return Err(Error::InvalidRecord);
                }
            }
            Ok(())
        })?;
    }
    println!("OLE_DRAG_FILES_PATHS_AND_COMBINED=OK");
    Ok(())
}

use crate::browse::{decode_directory, extended_path, valid_location};
use crate::watch::{Changes, DirectoryChange, SharedWatch, decode_changes};
use std::ffi::OsString;
use std::path::Path;

fn notification(action: u32, name: &str) -> Vec<u8> {
    let encoded: Vec<_> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut record = vec![0; 12];
    record[4..8].copy_from_slice(&action.to_le_bytes());
    record[8..12].copy_from_slice(&(encoded.len() as u32).to_le_bytes());
    record.extend(encoded);
    record
}

#[test]
fn directory_records_validate_bounds_and_keep_native_file_id() {
    use std::mem::offset_of;
    use windows::Win32::Storage::FileSystem::FILE_ID_BOTH_DIR_INFO as Layout;
    let filename = offset_of!(Layout, FileName);
    let encoded: Vec<_> = "带空格 🧾.txt"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    let mut record = vec![0; filename];
    let created = offset_of!(Layout, CreationTime);
    record[created..created + 8].copy_from_slice(&116444736010000000_i64.to_le_bytes());
    let file_id = offset_of!(Layout, FileId);
    let name_len = offset_of!(Layout, FileNameLength);
    record[file_id..file_id + 8].copy_from_slice(&42_u64.to_le_bytes());
    record[name_len..name_len + 4].copy_from_slice(&(encoded.len() as u32).to_le_bytes());
    record.extend(encoded);
    let mut rows = Vec::new();
    decode_directory(&record, &mut rows).unwrap();
    assert_eq!(rows[0].name, "带空格 🧾.txt");
    assert_eq!(rows[0].id, Some(42));
    assert_eq!(rows[0].created, Some(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1)));
    assert!(decode_directory(&record[..record.len() - 1], &mut Vec::new()).is_err());
}

#[test]
fn device_paths_do_not_enter_the_directory_browser() {
    assert!(valid_location(Path::new(r"F:\Test")));
    assert!(valid_location(Path::new(r"\\server\share\中文")));
    assert_eq!(
        extended_path(Path::new(r"\\server\share\中文")),
        OsString::from(r"\\?\UNC\server\share\中文")
    );
    assert!(!valid_location(Path::new(r"F:relative")));
    assert!(!valid_location(Path::new(r"\\.\PhysicalDrive0")));
    assert!(!valid_location(Path::new(
        r"\\?\GLOBALROOT\Device\HarddiskVolume1"
    )));
}

#[test]
fn rename_spanning_reads_is_one_ordered_event() {
    let mut state = Changes::default();
    let mut updates = Vec::new();
    state.add(
        decode_changes(&notification(4, "旧名.txt")).unwrap(),
        |event| updates.push(event),
    );
    assert!(updates.is_empty());
    state.add(
        decode_changes(&notification(5, "新名.txt")).unwrap(),
        |event| updates.push(event),
    );
    assert_eq!(
        updates,
        [DirectoryChange::Renamed {
            from: "旧名.txt".into(),
            to: "新名.txt".into()
        }]
    );
    assert!(decode_changes(&notification(1, r"..\escaping.txt")).is_err());
}

#[test]
fn overflow_keeps_a_reset_and_latest_sequence() {
    let mut watch = SharedWatch::new(2);
    watch.push(DirectoryChange::Ready);
    watch.push(DirectoryChange::Upserted("a".into()));
    watch.push(DirectoryChange::Upserted("b".into()));
    watch.push(DirectoryChange::Removed("b".into()));
    let reset = watch.queue.pop_front().unwrap();
    assert_eq!(reset.change, DirectoryChange::ResetRequired);
    assert_eq!(reset.sequence, 3);
    assert_eq!(watch.queue.pop_front().unwrap().sequence, 4);
}

#[test]
fn native_path_normalizes_mixed_separators() {
    use crate::browse::extended_path;
    assert_eq!(extended_path(Path::new(r"D:/demo\子目录/a")), r"\\?\D:\demo\子目录\a");
    assert_eq!(extended_path(Path::new(r"\\host\share/demo")), r"\\?\UNC\host\share\demo");
}

#[test]
fn only_tree_watch_accepts_nested_relative_names() {
    let valid = notification(1, r"资料\新建.txt");
    assert!(decode_changes(&valid).is_err());
    assert!(crate::watch::decode_records(&valid, true).is_ok());
    for invalid in [r"..\x", r"a\..\x", r"a\\x", r"\x", r"a\C:\x", "a/x", r"a\."] {
        assert!(crate::watch::decode_records(&notification(1,invalid),true).is_err());
    }
}

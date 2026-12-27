use super::{Index, Match, Query, decode_v2};
use std::sync::atomic::AtomicBool;

#[test]
fn scoped_path_search_filters_directory_and_extension() {
    let mut index = Index::in_memory().unwrap();
    let folder = decode_v2(&record(44, ROOT, "限定目录", 0x10, 0)).unwrap();
    let found = decode_v2(&record(55, 44, "项目.txt", 0x20, 0)).unwrap();
    let other_extension = decode_v2(&record(56, 44, "项目.pdf", 0x20, 0)).unwrap();
    let other_scope = decode_v2(&record(57, ROOT, "项目.txt", 0x20, 0)).unwrap();
    index
        .replace(
            "volume",
            7,
            20,
            [&folder, &found, &other_extension, &other_scope],
        )
        .unwrap();
    let mut query = Query::by_name(7, "", Match::Contains, 10);
    query.filter.within = Some("限定目录".into());
    query.filter.path_contains = Some("项目".into());
    query.filter.extension = Some(".TXT".into());
    let page = index
        .search(&query, &AtomicBool::new(false), |_, _| true)
        .unwrap();
    assert_eq!(page.items.len(), 1);
    assert_eq!(
        page.items[0].relative_path,
        std::path::Path::new("限定目录").join("项目.txt")
    );
    query.filter.within = Some("../outside".into());
    assert!(matches!(
        index.search(&query, &AtomicBool::new(false), |_, _| true),
        Err(super::Error::InvalidInput)
    ));
}

const ROOT: u64 = 0x0005_0000_0000_0005;

fn record(id: u64, parent: u64, name: &str, attributes: u32, reason: u32) -> Vec<u8> {
    let name = name.encode_utf16().collect::<Vec<_>>();
    let size = (60 + 2 * name.len()).next_multiple_of(8);
    let mut buffer = vec![0; size];
    buffer[..4].copy_from_slice(&(size as u32).to_le_bytes());
    buffer[4..6].copy_from_slice(&2_u16.to_le_bytes());
    buffer[8..16].copy_from_slice(&id.to_le_bytes());
    buffer[16..24].copy_from_slice(&parent.to_le_bytes());
    buffer[40..44].copy_from_slice(&reason.to_le_bytes());
    buffer[52..56].copy_from_slice(&attributes.to_le_bytes());
    buffer[56..58].copy_from_slice(&((2 * name.len()) as u16).to_le_bytes());
    buffer[58..60].copy_from_slice(&60_u16.to_le_bytes());
    for (dst, value) in buffer[60..].chunks_exact_mut(2).zip(name) {
        dst.copy_from_slice(&value.to_le_bytes());
    }
    buffer
}

#[test]
fn v2_decodes_ntfs_fields_and_rejects_bad_name_bounds() {
    let mut bytes = record(42, ROOT, "文件😀.txt", 0x20, 0x100);
    let decoded = decode_v2(&bytes).unwrap();
    assert_eq!(decoded.id, 42);
    assert_eq!(decoded.parent, ROOT);
    assert_eq!(
        decoded.name,
        "文件😀.txt".encode_utf16().collect::<Vec<_>>()
    );
    assert_eq!(decoded.attributes, 0x20);
    assert_eq!(decoded.reason, 0x100);
    bytes[58..60].copy_from_slice(&u16::MAX.to_le_bytes());
    assert!(decode_v2(&bytes).is_err());
}

#[test]
fn directory_rename_changes_descendant_paths_and_invalidates_old_cursor() {
    let mut index = Index::in_memory().unwrap();
    let folder = decode_v2(&record(44, ROOT, "旧目录", 0x10, 0)).unwrap();
    let first = decode_v2(&record(55, 44, "文件 A", 0x20, 0)).unwrap();
    let second = decode_v2(&record(56, 44, "文件 B", 0x20, 0)).unwrap();
    index
        .replace("volume", 7, 20, [&folder, &first, &second])
        .unwrap();
    let mut query = Query::by_name(1, "文件", Match::Contains, 1);
    let cancel = AtomicBool::new(false);
    let page = index.search(&query, &cancel, |_, _| true).unwrap();
    assert_eq!(page.items[0].display_name, "文件 A");
    assert_eq!(
        page.items[0].relative_path.to_string_lossy(),
        "旧目录\\文件 A"
    );
    query.cursor = page.next_cursor;
    assert!(query.cursor.is_some());
    let next = index.search(&query, &cancel, |_, _| true).unwrap();
    assert_eq!(next.items[0].display_name, "文件 B");
    assert!(next.next_cursor.is_none());
    query.session = 1;
    assert!(matches!(
        index.search(&query, &cancel, |_, _| true),
        Err(super::Error::SnapshotExpired)
    ));
    query.session = 0;
    let rename = decode_v2(&record(44, ROOT, "新目录", 0x10, 0x2000)).unwrap();
    index.apply("volume", 7, 20, 24, [&rename], false).unwrap();
    assert!(matches!(
        index.search(&query, &cancel, |_, _| true),
        Err(super::Error::SnapshotExpired)
    ));
    query.cursor = None;
    let fresh = index.search(&query, &cancel, |_, _| true).unwrap();
    assert_eq!(
        fresh.items[0].relative_path.to_string_lossy(),
        "新目录\\文件 A"
    );
}

#[test]
fn no_op_journal_batch_preserves_persisted_checkpoint_and_search_snapshot() {
    let mut index = Index::in_memory().unwrap();
    let bytes = record(55, ROOT, "file.txt", 0x20, 0x01);
    let unchanged = decode_v2(&bytes).unwrap();
    let baseline = index.replace("volume", 7, 20, [&unchanged]).unwrap();
    let ignored = index.apply("volume", 7, 20, 24, [&unchanged], false).unwrap();
    assert_eq!(ignored.next_usn, 20);
    assert_eq!(ignored.version, baseline.version);
    let persisted = index.apply("volume", 7, 20, 26, [&unchanged], true).unwrap();
    assert_eq!(persisted.next_usn, 26);
    assert_eq!(persisted.version, baseline.version);
    let deletion = decode_v2(&record(55, ROOT, "file.txt", 0x20, 0x200)).unwrap();
    let deleted = index.apply("volume", 7, 26, 28, [&deletion], false).unwrap();
    assert_eq!(deleted.next_usn, 28);
    let query = Query::by_name(1, "file", Match::Contains, 10);
    assert!(
        index
            .search(&query, &AtomicBool::new(false), |_, _| true)
            .unwrap()
            .items
            .is_empty()
    );
}

#[cfg(windows)]
#[test]
#[ignore = "固定低空间客机，索引盘可用空间小于 256 MiB"]
fn low_space_rebuild_preserves_checkpoint() {
    let dir = std::path::PathBuf::from(std::env::var_os("LUMA_OPS_LAB").unwrap());
    let mut index = Index::open_writer(&dir.join("reserve.sqlite")).unwrap();
    let original = decode_v2(&record(55, ROOT, "original.txt", 0x20, 0)).unwrap();
    let before = index.replace("volume", 7, 20, [&original]).unwrap();
    let result = index.rebuild("volume", 8, |_| panic!("unexpected volume scan"));
    assert!(matches!(result, Err(super::Error::Windows(112))));
    assert_eq!(index.checkpoint().unwrap().unwrap().version, before.version);
    let query = Query::by_name(1, "original", Match::Contains, 10);
    let page = index.search(&query, &AtomicBool::new(false), |_, _| true).unwrap();
    assert_eq!(page.items.len(), 1);
}

#[test]
fn failed_rebuild_keeps_the_prior_rows_fts_and_checkpoint() {
    let mut index = Index::in_memory().unwrap();
    let original = decode_v2(&record(55, ROOT, "original.txt", 0x20, 0)).unwrap();
    let replacement = decode_v2(&record(56, ROOT, "replacement.txt", 0x20, 0)).unwrap();
    let original_stamp = index.replace("volume", 7, 20, [&original]).unwrap();
    let rejected = index.rebuild("volume", 8, |writer| {
        writer.baseline(&replacement)?;
        Err(super::Error::JournalGap)
    });
    assert!(matches!(rejected, Err(super::Error::JournalGap)));
    let stamp = index.checkpoint().unwrap().unwrap();
    assert_eq!(stamp.journal, original_stamp.journal);
    assert_eq!(stamp.next_usn, original_stamp.next_usn);
    assert_eq!(stamp.version, original_stamp.version);
    for (name, expected) in [("original", 1), ("replacement", 0)] {
        let query = Query::by_name(1, name, Match::Contains, 10);
        assert_eq!(
            index
                .search(&query, &AtomicBool::new(false), |_, _| true)
                .unwrap()
                .items
                .len(),
            expected
        );
    }
}

#[test]
fn denied_rows_do_not_leak_into_pagination() {
    let mut index = Index::in_memory().unwrap();
    let denied_a = decode_v2(&record(55, ROOT, "prefix-a.txt", 0x20, 0)).unwrap();
    let allowed = decode_v2(&record(56, ROOT, "prefix-b.txt", 0x20, 0)).unwrap();
    let denied_c = decode_v2(&record(57, ROOT, "prefix-c.txt", 0x20, 0)).unwrap();
    index
        .replace("volume", 7, 20, [&denied_a, &allowed, &denied_c])
        .unwrap();
    let query = Query::by_name(2, "pref", Match::Prefix, 1);
    let page = index
        .search(&query, &AtomicBool::new(false), |_, chain| {
            chain.last().unwrap().0 == 56
        })
        .unwrap();
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].display_name, "prefix-b.txt");
    assert!(page.next_cursor.is_none());
}

#[test]
fn searches_prefix_and_trigram_without_losing_literal_punctuation() {
    let mut index = Index::in_memory().unwrap();
    let hit = decode_v2(&record(55, ROOT, "A[BC]文件.txt", 0x20, 0)).unwrap();
    let trap = decode_v2(&record(56, ROOT, "ABC文件.txt", 0x20, 0)).unwrap();
    index.replace("volume", 7, 20, [&hit, &trap]).unwrap();
    for (needle, matching) in [
        ("a[", Match::Prefix),
        ("[bC]", Match::Contains),
        ("a[bc]文件.txt", Match::Exact),
    ] {
        let query = Query::by_name(1, needle, matching, 4);
        let page = index
            .search(&query, &AtomicBool::new(false), |_, _| true)
            .unwrap();
        assert_eq!(page.items.len(), 1);
        assert_eq!(page.items[0].display_name, "A[BC]文件.txt");
    }
}

#[test]
fn directory_scope_precedes_first_page_limit() {
    let mut db = Index::in_memory().unwrap();
    let mut records = vec![decode_v2(&record(44, ROOT, "scope", 0x10, 0)).unwrap()];
    for n in 0..250 {
        records.push(decode_v2(&record(1000+n, ROOT, &format!("hit-{n:03}"), 0x20, 0)).unwrap());
    }
    records.push(decode_v2(&record(8000, 44, "hit-last", 0x20, 0)).unwrap());
    db.replace("volume", 7, 20, records.iter()).unwrap();
    let mut q = Query::by_name(2, "hit", Match::Contains, 250);
    q.filter.within = Some("scope".into());
    let page = db.search(&q, &AtomicBool::new(false), |_, _| true).unwrap();
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].display_name, "hit-last");
}

#[test]
fn hidden_subtrees_do_not_displace_visible_hits() {
    let mut db = Index::in_memory().unwrap();
    let rows = [
        (31, ROOT, "parent", 18), (32, 31, "hidden", 18),
        (33, 32, "hit-a", 32), (34, 31, "hit-b", 36), (35, 31, "hit-c", 32),
    ].map(|(id, parent, name, attrs)| decode_v2(&record(id, parent, name, attrs, 0)).unwrap());
    db.replace("volume", 1, 10, &rows).unwrap();
    let mut q = Query::by_name(1, "hit", Match::Contains, 1);
    q.filter.within = Some("parent".into());
    q.scope_id = Some((0, 31));
    q.filter.exclude_attributes = 2 | 4;
    let page = db.search(&q, &AtomicBool::new(false), |_, _| true).unwrap();
    assert_eq!(page.items[0].display_name, "hit-c");
    assert!(page.next_cursor.is_none());
    q.filter.exclude_attributes = 0;
    let page = db.search(&q, &AtomicBool::new(false), |_, _| true).unwrap();
    assert_eq!(page.items[0].display_name, "hit-a");
    assert!(page.next_cursor.is_some());
}

#[test]
fn scope_identity_precedes_paging_and_expires_with_replacement() {
    let mut db = Index::in_memory().unwrap();
    let rows = [
        (41, ROOT, "Docs", 16), (42, ROOT, "DOCS", 16), (43, ROOT, "Docs2", 16),
        (44, 41, "nested", 16), (45, 42, "hit-a", 32), (46, 43, "hit-b", 32),
        (47, 41, "hit-c", 32), (48, 44, "hit-d", 32),
    ].map(|(id, parent, name, attrs)| decode_v2(&record(id, parent, name, attrs, 0)).unwrap());
    db.replace("volume", 1, 10, &rows).unwrap();
    let mut q = Query::by_name(1, "hit", Match::Contains, 1);
    q.filter.within = Some("docs".into());
    q.scope_id = Some((0, 41));
    let cancel = AtomicBool::new(false);
    let page = db.search(&q, &cancel, |_, _| true).unwrap();
    assert_eq!(page.items[0].display_name, "hit-c");
    q.cursor = page.next_cursor;
    assert!(q.cursor.is_some());
    let next = db.search(&q, &cancel, |_, _| true).unwrap();
    assert_eq!(next.items[0].display_name, "hit-d");
    assert!(next.next_cursor.is_none());
    q.scope_id = Some((0, 42));
    assert!(matches!(db.search(&q, &cancel, |_, _| true), Err(super::Error::SnapshotExpired)));
}

#[test]
fn hardlink_same_name_paginates_by_directory_entry_and_preserves_identity() {
    let mut db = Index::in_memory().unwrap();
    let a = decode_v2(&record(11, ROOT, "one", 0x10, 0)).unwrap();
    let b = decode_v2(&record(12, ROOT, "two", 0x10, 0)).unwrap();
    let one = decode_v2(&record(42, 11, "shared-file", 0x20, 0)).unwrap();
    let two = decode_v2(&record(42, 12, "shared-file", 0x20, 0)).unwrap();
    db.replace("A", 3, 10, [&a, &b, &one, &two, &two]).unwrap();
    let cancel = AtomicBool::new(false);
    let mut q = Query::by_name(1, "shared", Match::Contains, 1);
    let first = db.search(&q, &cancel, |_, _| true).unwrap();
    q.cursor = first.next_cursor;
    assert!(q.cursor.is_some());
    let second = db.search(&q, &cancel, |_, _| true).unwrap();
    assert!(second.next_cursor.is_none());
    assert_ne!(first.items[0].relative_path, second.items[0].relative_path);
    assert!(first.items[0].item.same_file(&second.items[0].item));
    assert_ne!(first.items[0].item, second.items[0].item);
    let mut remove = one.clone();
    remove.reason = crate::record::FILE_DELETE;
    assert!(matches!(db.apply("B", 3, 10, 11, [&remove], true), Err(crate::Error::JournalGap)));
    db.apply("A", 3, 10, 11, [&remove], true).unwrap();
    assert!(matches!(db.search(&q, &cancel, |_, _| true), Err(crate::Error::SnapshotExpired)));
    q.cursor = None;
    assert_eq!(db.search(&q, &cancel, |_, _| true).unwrap().items[0].relative_path,
        std::path::Path::new("two").join("shared-file"));
    let mut old = two.clone();
    old.reason = crate::record::RENAME_OLD;
    let new = decode_v2(&record(42, 11, "shared-new", 0x20, crate::record::RENAME_NEW)).unwrap();
    db.apply("A", 3, 11, 12, [&old], true).unwrap();
    db.apply("A", 3, 12, 13, [&new], true).unwrap();
    let result = db.search(&q, &cancel, |_, _| true).unwrap();
    assert_eq!(result.items[0].display_name, "shared-new");
    assert!(result.next_cursor.is_none());
}

#[test]
fn hardlink_unresolved_event_is_checkpointed_and_never_applied_to_another_volume() {
    let mut db = Index::in_memory().unwrap();
    let one = decode_v2(&record(66, ROOT, "alias-a", 0x20, 0)).unwrap();
    let mut event = one.clone();
    event.reason = crate::record::HARD_LINK_CHANGE;
    let two = decode_v2(&record(66, ROOT, "alias-b", 0x20, 0)).unwrap();
    let prior = db.replace("A", 1, 101, [&one]).unwrap();
    let stamp = db.apply("A", 1, 101, 110, [&event], false).unwrap();
    assert_eq!(stamp.next_usn, 110);
    assert_eq!(db.pending_links().unwrap(), [66]);
    db.reconcile_links(&stamp, &[(66, None)]).unwrap();
    assert_eq!(db.pending_links().unwrap(), [66]);
    let current = db.reconcile_links(&stamp, &[(66, Some(vec![one.clone(), two]))]).unwrap();
    assert!(current.version > prior.version);
    assert!(db.pending_links().unwrap().is_empty());
    let q = Query::by_name(2, "alias-", Match::Prefix, 3);
    assert_eq!(db.search(&q, &AtomicBool::new(false), |_, _| true).unwrap().items.len(), 2);
    db.replace("B", 1, 110, [&one]).unwrap();
    assert!(matches!(db.reconcile_links(&current, &[(66, Some(Vec::new()))]), Err(crate::Error::JournalGap)));
    assert_eq!(db.search(&q, &AtomicBool::new(false), |_, _| true).unwrap().items.len(), 1);
}

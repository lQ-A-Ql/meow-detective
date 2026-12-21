use chrono::Utc;
use persistence_fjall::{
    CatalogEntryType, CatalogRecordStore, DatabaseConfig, FileEntryRecord, PersistMode,
    ScanDirection,
};

fn record(
    source: &str,
    id: &str,
    parent_id: Option<&str>,
    name: &str,
    path: &str,
) -> FileEntryRecord {
    FileEntryRecord {
        id: id.to_owned(),
        parent_id: parent_id.map(str::to_owned),
        data_source_id: source.to_owned(),
        path: path.to_owned(),
        name: name.to_owned(),
        entry_type: CatalogEntryType::File,
        size: Some(42),
        ext: Some("txt".to_owned()),
        deleted: false,
        hidden: false,
        system: false,
        read_only: false,
        archive: false,
        encrypted: Some(false),
        created: Some(Utc::now()),
        modified: None,
        accessed: None,
        changed: None,
        hash_sha256: Some("abc".to_owned()),
        partition_index: Some(1),
        unix_mode: Some(0o644),
    }
}

#[test]
fn catalog_membership_preserves_source_identity_and_snapshot_visibility() {
    let root = tempfile::tempdir().unwrap();
    let store = CatalogRecordStore::open(root.path(), DatabaseConfig::default()).unwrap();
    store
        .upsert_batch(
            &[
                record("source-a", "42", None, "first", "/first"),
                record("source-b", "42", None, "second", "/second"),
            ],
            PersistMode::SyncAll,
        )
        .unwrap();
    let original = store.read_snapshot();
    assert!(store.contains(&original, "source-a", "42").unwrap());
    assert!(store.contains(&original, "source-b", "42").unwrap());
    assert!(!store.contains(&original, "source-c", "42").unwrap());
    store
        .delete("source-a", "42", PersistMode::SyncAll)
        .unwrap();
    let current = store.read_snapshot();
    assert!(!store.contains(&current, "source-a", "42").unwrap());
    assert!(store.contains(&current, "source-b", "42").unwrap());
    persistence_fjall::instrumentation::enable();
    persistence_fjall::instrumentation::reset();
    assert!(store.contains(&original, "source-a", "42").unwrap());
    assert_eq!(persistence_fjall::instrumentation::snapshot().bytes_read, 0);
}

#[test]
fn bounded_catalog_pages_keep_real_cursors_and_full_page_eof() {
    let root = tempfile::tempdir().unwrap();
    let store = CatalogRecordStore::open(root.path(), DatabaseConfig::default()).unwrap();
    let records = (0..6)
        .map(|index| {
            let id = format!("file-{index}");
            record("source", &id, None, &id, &format!("/etc/{id}"))
        })
        .collect::<Vec<_>>();
    store.upsert_batch(&records, PersistMode::SyncAll).unwrap();
    let snapshot = store.read_snapshot();
    for (direction, expected) in [
        (ScanDirection::Forward, records.clone()),
        (
            ScanDirection::Reverse,
            records.iter().rev().cloned().collect(),
        ),
    ] {
        let mut cursor = None;
        let mut actual = Vec::new();
        for page_index in 0..3 {
            let page = store
                .list_all_bounded(
                    &snapshot,
                    "source",
                    cursor.as_deref(),
                    direction,
                    2,
                    16 * 1024,
                )
                .unwrap();
            assert_eq!(page.records.len(), 2);
            assert_eq!(page.next_cursor.is_none(), page_index == 2);
            assert_ne!(page.next_cursor, cursor);
            actual.extend(page.records);
            cursor = page.next_cursor;
        }
        assert_eq!(actual, expected);
    }
    assert!(matches!(
        store.list_all_bounded(&snapshot, "source", None, ScanDirection::Forward, 2, 1),
        Err(persistence_fjall::FjallStorageError::ReadPageLimit { limit: 1, .. })
    ));
}

#[test]
fn source_write_session_rebuilds_catalog_statistics_once_after_all_appends() {
    let root = tempfile::tempdir().unwrap();
    let store = CatalogRecordStore::open(root.path(), DatabaseConfig::default()).unwrap();
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let session = store.begin_write("source").unwrap();
    let measurement = persistence_fjall::instrumentation::ProcessMeasurement::start().unwrap();
    for partition in 1..=3 {
        let mut batch = Some(
            (0..192)
                .map(|position| {
                    let id = format!("p{partition}-{position}");
                    let mut value = record("source", &id, None, &id, &format!("/{id}"));
                    value.partition_index = Some(partition);
                    value
                })
                .collect(),
        );
        session.append(&cancel, || Ok(batch.take())).unwrap();
        assert_eq!(measurement.snapshot().scan_entries, 0);
    }
    let report = session.finish(&cancel).unwrap();
    assert_eq!(measurement.snapshot().scan_entries, 577);
    drop(measurement);
    assert_eq!(report.workers_used, 8);
    let snapshot = store.read_snapshot();
    assert_eq!(store.count(&snapshot, Some("source")).unwrap(), 576);
    assert_eq!(store.file_count(&snapshot, "source").unwrap(), 576);
    assert!(!root.path().join("native-write-incomplete").exists());
}

#[test]
fn cancelled_catalog_session_keeps_the_generation_unpublishable() {
    let root = tempfile::tempdir().unwrap();
    let store = CatalogRecordStore::open(root.path(), DatabaseConfig::default()).unwrap();
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let session = store.begin_write("source").unwrap();
    let mut batch = Some(vec![record("source", "f", None, "file", "/file")]);
    session.append(&cancel, || Ok(batch.take())).unwrap();
    cancel.store(true, std::sync::atomic::Ordering::Release);
    assert!(matches!(
        session.finish(&cancel),
        Err(persistence_fjall::FjallStorageError::Cancelled)
    ));
    assert!(root.path().join("native-write-incomplete").exists());
    drop(store);
    assert!(matches!(
        CatalogRecordStore::open(root.path(), DatabaseConfig::default()),
        Err(persistence_fjall::FjallStorageError::WriteSessionFailed)
    ));
}

#[test]
fn initial_catalog_keeps_placeholder_identity_and_finishes_without_a_record_scan() {
    use persistence_fjall::{CatalogBrowseQuery, CatalogSort};
    let dir = tempfile::tempdir().unwrap();
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let old = "__partition_placeholder__/1/queued";
    let mut root = record("s", "root", None, "volume", old);
    root.entry_type = CatalogEntryType::Directory;
    let mut children = Vec::new();
    for index in 0..8 {
        let id = format!("mft:1:{index}");
        let mut item = record("s", &id, Some("root"), &id, &id);
        if index < 4 {
            item.entry_type = CatalogEntryType::Directory;
        }
        item.deleted = index & 2 != 0;
        item.system = index & 1 != 0;
        children.push(item);
    }
    let store = CatalogRecordStore::open(dir.path(), DatabaseConfig::default()).unwrap();
    store.upsert(&root, PersistMode::SyncAll).unwrap();
    root.path.clear();
    let mut session = store.begin_initial_catalog("s").unwrap();
    let mut batches = children.chunks(3);
    session
        .append_partition(root.clone(), true, &cancel, || {
            Ok(batches
                .next()
                .map(|rows| (rows.to_vec(), Box::new(()) as _)))
        })
        .unwrap();
    persistence_fjall::instrumentation::enable();
    persistence_fjall::instrumentation::reset();
    session.finish(&cancel).unwrap();
    assert_eq!(
        persistence_fjall::instrumentation::snapshot().scan_entries,
        0
    );
    drop(store);
    let store = CatalogRecordStore::open(dir.path(), DatabaseConfig::default()).unwrap();
    let snapshot = store.read_snapshot();
    assert_eq!(store.get(&snapshot, "s", "root").unwrap(), Some(root));
    assert_eq!(store.count(&snapshot, None).unwrap(), 9);
    assert_eq!(store.file_count(&snapshot, "s").unwrap(), 4);
    assert!(store
        .find_by_path(&snapshot, "s", old, None, ScanDirection::Forward, 2)
        .unwrap()
        .records
        .is_empty());
    for (directories_only, show_hidden, expected) in [
        (true, true, 4),
        (true, false, 2),
        (false, true, 8),
        (false, false, 4),
    ] {
        let query = CatalogBrowseQuery {
            source: "s",
            parent: Some("root"),
            directories_only,
            show_hidden,
            sort: CatalogSort::Name,
            descending: false,
            offset: 0,
            limit: 10,
        };
        let page = store.browse(&snapshot, &query).unwrap();
        assert_eq!(page.total, expected);
        assert_eq!(page.records.len() as u64, expected);
    }
}

#[test]
fn initial_catalog_rejects_duplicate_mft_across_batches_and_prevents_publication() {
    let dir = tempfile::tempdir().unwrap();
    let store = CatalogRecordStore::open(dir.path(), DatabaseConfig::default()).unwrap();
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let mut session = store.begin_initial_catalog("s").unwrap();
    let mut root = record("s", "root", None, "partition", "");
    root.entry_type = CatalogEntryType::Directory;
    let mut records = ["first", "second"].into_iter();
    let result = session.append_partition(root, true, &cancel, || {
        Ok(records.next().map(|name| {
            let row = record("s", "mft:1:7", Some("root"), name, name);
            (vec![row], Box::new(()) as _)
        }))
    });
    assert!(matches!(
        result,
        Err(persistence_fjall::FjallStorageError::CatalogRecordIdentityMismatch)
    ));
    assert!(session.finish(&cancel).is_err());
    assert!(dir.path().join("native-write-incomplete").exists());
}

#[test]
fn interrupted_initial_counts_leave_the_build_unpublishable() {
    use persistence_fjall::{instrumentation, FjallStorageError};
    if let Some(path) = std::env::var_os("MEOW_CATALOG_COUNTS_TEST_ROOT") {
        let store = CatalogRecordStore::open(path, DatabaseConfig::default()).unwrap();
        let mut session = store.begin_initial_catalog("s").unwrap();
        let mut root = record("s", "root", None, "volume", "");
        root.entry_type = CatalogEntryType::Directory;
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let mut next = 0;
        instrumentation::enable();
        session
            .append_partition(root, true, &cancel, || {
                if next == 8192 {
                    assert!(instrumentation::snapshot().write_batches > 0);
                    std::process::exit(76);
                }
                if next == 0 {
                    instrumentation::reset();
                }
                let mut rows = Vec::new();
                for i in next..next + 1024 {
                    let id = format!("mft:1:{i}");
                    let parent = if i == 0 {
                        "root".to_owned()
                    } else {
                        format!("mft:1:{}", i - 1)
                    };
                    let mut item = record("s", &id, Some(&parent), &id, &id);
                    item.entry_type = CatalogEntryType::Directory;
                    rows.push(item);
                }
                next += rows.len();
                Ok(Some((rows, Box::new(()))))
            })
            .unwrap();
        panic!("expected interruption after writing browse counts");
    }
    let dir = tempfile::tempdir().unwrap();
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "interrupted_initial_counts_leave_the_build_unpublishable",
        ])
        .env("MEOW_CATALOG_COUNTS_TEST_ROOT", dir.path())
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(76));
    assert!(dir.path().join("native-write-incomplete").exists());
    assert!(matches!(
        CatalogRecordStore::open(dir.path(), DatabaseConfig::default()),
        Err(FjallStorageError::WriteSessionFailed)
    ));
}

#[test]
fn existing_catalog_rejects_initial_mode_without_poisoning_the_generation() {
    let dir = tempfile::tempdir().unwrap();
    let store = CatalogRecordStore::open(dir.path(), DatabaseConfig::default()).unwrap();
    let file = record("s", "mft:1:0", Some("root"), "$MFT", "$MFT");
    store.upsert(&file, PersistMode::SyncAll).unwrap();
    assert!(store.begin_initial_catalog("s").is_err());
    assert!(!dir.path().join("native-write-incomplete").exists());
    assert!(store.delete("s", &file.id, PersistMode::SyncAll).unwrap());
    assert!(store.begin_initial_catalog("s").is_err());
    assert!(!dir.path().join("native-write-incomplete").exists());
    store.upsert(&file, PersistMode::SyncAll).unwrap();
    assert_eq!(store.count(&store.read_snapshot(), Some("s")).unwrap(), 1);
}

#[test]
fn parallel_catalog_batches_account_for_encoded_records_and_all_indexes() {
    let root = tempfile::tempdir().unwrap();
    let store = CatalogRecordStore::open(root.path(), DatabaseConfig::default()).unwrap();
    let mut next = 0usize;
    let parent = "catalog-directory/".repeat(12);
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let session = store.begin_write("source").unwrap();
    session
        .append(&cancel, || {
            if next == 40_960 {
                return Ok(None);
            }
            let records = (next..next + 512)
                .map(|index| {
                    let id = format!("catalog-record-{index:08}");
                    let name = format!("file-{index}.txt");
                    record("source", &id, None, &name, &format!("{parent}{name}"))
                })
                .collect();
            next += 512;
            Ok(Some(records))
        })
        .unwrap();
    let report = session.finish(&cancel).unwrap();
    assert_eq!(report.workers_used, 8);
    let snapshot = store.read_snapshot();
    assert_eq!(store.count(&snapshot, Some("source")).unwrap(), 40_960);
    assert_eq!(store.file_count(&snapshot, "source").unwrap(), 40_960);
    for index in [0usize, 40_959] {
        let path = format!("{parent}file-{index}.txt");
        let page = store
            .find_by_path(&snapshot, "source", &path, None, ScanDirection::Forward, 10)
            .unwrap();
        assert_eq!(page.records.len(), 1);
        assert_eq!(page.records[0].id, format!("catalog-record-{index:08}"));
        let folded = store
            .find_by_partition_path_ci(&snapshot, "source", 1, &path.to_uppercase(), None, 10)
            .unwrap();
        assert_eq!(folded.records[0].id, page.records[0].id);
    }
}

#[test]
fn partition_path_index_tracks_renames_deletion_and_partition_collisions() {
    let root = tempfile::tempdir().unwrap();
    let store = CatalogRecordStore::open(root.path(), DatabaseConfig::default()).unwrap();
    let mut first = record("s", "first", None, "SAM", "[P1]/Windows/SAM");
    let mut second = first.clone();
    second.id = "second".into();
    second.partition_index = Some(2);
    second.path = "/Windows/SAM".into();
    store
        .upsert_batch(&[first.clone(), second], PersistMode::SyncAll)
        .unwrap();
    let snapshot = store.read_snapshot();
    for (partition, expected) in [(1, "first"), (2, "second")] {
        let page = store
            .find_by_partition_path_ci(&snapshot, "s", partition, "windows/sam", None, 10)
            .unwrap();
        assert_eq!(page.records.len(), 1);
        assert_eq!(page.records[0].id, expected);
    }
    first.path = "Windows/SOFTWARE".into();
    store.upsert(&first, PersistMode::SyncAll).unwrap();
    let latest = store.read_snapshot();
    assert!(store
        .find_by_partition_path_ci(&latest, "s", 1, "windows/sam", None, 10)
        .unwrap()
        .records
        .is_empty());
    assert_eq!(
        store
            .find_by_partition_path_ci(&snapshot, "s", 1, "windows/sam", None, 10)
            .unwrap()
            .records
            .len(),
        1
    );
    store.delete("s", "first", PersistMode::SyncAll).unwrap();
    assert!(store
        .find_by_partition_path_ci(&store.read_snapshot(), "s", 1, "windows/software", None, 10)
        .unwrap()
        .records
        .is_empty());
}

#[test]
fn catalog_counts_and_binary_id_feed_follow_atomic_changes() {
    let root = tempfile::tempdir().unwrap();
    let store = CatalogRecordStore::open(root.path(), DatabaseConfig::default()).unwrap();
    let first = record("s", "a-long-id", None, "file", "file");
    let second = record("s", "b", None, "file2", "file2");
    let other = record("other", "x", None, "foreign", "foreign");
    store
        .upsert_batch(
            &[first.clone(), second.clone(), first.clone(), other],
            PersistMode::SyncAll,
        )
        .unwrap();
    let before = store.read_snapshot();
    assert_eq!(store.count(&before, None).unwrap(), 3);
    assert_eq!(store.count(&before, Some("s")).unwrap(), 2);
    assert_eq!(store.file_count(&before, "s").unwrap(), 2);
    let revision = store.cursor_revision(&before).unwrap();
    assert_eq!(
        store.list_by_id(&before, "s", None, 1).unwrap().records[0].id,
        "a-long-id"
    );
    assert_eq!(
        store
            .list_by_id(&before, "s", Some("a-long-id"), 1)
            .unwrap()
            .records[0]
            .id,
        "b"
    );
    let mut directory = first.clone();
    directory.entry_type = CatalogEntryType::Directory;
    store.upsert(&directory, PersistMode::SyncAll).unwrap();
    store.delete("s", "b", PersistMode::SyncAll).unwrap();
    let after = store.read_snapshot();
    assert_eq!(store.count(&after, None).unwrap(), 2);
    assert_eq!(store.file_count(&after, "s").unwrap(), 0);
    assert_eq!(store.cursor_revision(&after).unwrap(), revision + 2);
    assert_eq!(store.count(&before, Some("s")).unwrap(), 2);
    store.upsert(&directory, PersistMode::SyncAll).unwrap();
    assert_eq!(
        store.cursor_revision(&store.read_snapshot()).unwrap(),
        revision + 2
    );
    let invalid = record("s", "bad\0id", None, "bad", "bad");
    assert!(store
        .upsert_batch(&[second, invalid], PersistMode::SyncAll)
        .is_err());
    assert_eq!(store.count(&store.read_snapshot(), None).unwrap(), 2);
    assert!(store
        .get(&store.read_snapshot(), "s", "b")
        .unwrap()
        .is_none());
    drop(before);
    drop(after);
    drop(store);
    let reopened = CatalogRecordStore::open(root.path(), DatabaseConfig::default()).unwrap();
    assert_eq!(
        reopened
            .count(&reopened.read_snapshot(), Some("s"))
            .unwrap(),
        1
    );
}

#[test]
fn catalog_rejects_unbounded_page_requests() {
    let root = tempfile::tempdir().unwrap();
    let store = CatalogRecordStore::open(root.path(), DatabaseConfig::default()).unwrap();
    let snapshot = store.read_snapshot();

    let error = store
        .list_by_parent(
            &snapshot,
            "s",
            None,
            None,
            ScanDirection::Forward,
            usize::MAX,
        )
        .unwrap_err();
    assert!(error.to_string().contains("scan page limit exceeds"));
}

#[test]
fn partition_assignment_streams_the_full_subtree_in_one_revision() {
    let root = tempfile::tempdir().unwrap();
    let store = CatalogRecordStore::open(root.path(), DatabaseConfig::default()).unwrap();
    let mut directory = record("source", "dir", None, "dir", "dir");
    directory.entry_type = CatalogEntryType::Directory;
    let mut child_directory = record("source", "child", Some("dir"), "child", "dir/child");
    child_directory.entry_type = CatalogEntryType::Directory;
    let file = record("source", "file", Some("child"), "file", "dir/child/file");
    store
        .upsert_batch(&[directory, child_directory, file], PersistMode::SyncAll)
        .unwrap();
    let before = store.read_snapshot();
    let revision = store.cursor_revision(&before).unwrap();

    let updated = store
        .assign_partition_to_subtree("source", "dir", 7, PersistMode::SyncAll)
        .unwrap();

    assert_eq!(updated, 3);
    let after = store.read_snapshot();
    for id in ["dir", "child", "file"] {
        assert_eq!(
            store
                .get(&after, "source", id)
                .unwrap()
                .unwrap()
                .partition_index,
            Some(7)
        );
    }
    assert_eq!(store.count(&after, Some("source")).unwrap(), 3);
    assert_eq!(store.cursor_revision(&after).unwrap(), revision + 1);
}

#[test]
fn file_feed_uses_binary_path_and_id_order_with_stable_snapshot() {
    let root = tempfile::tempdir().unwrap();
    let store = CatalogRecordStore::open(root.path(), DatabaseConfig::default()).unwrap();
    let mut records = vec![
        record("s", "long-id", None, "a", "a"),
        record("s", "b", None, "a", "a"),
        record("s", "short", None, "z", "z"),
        record("s", "other", None, "aa", "aa"),
        record("foreign", "foreign", None, "a", "a"),
    ];
    let mut directory = record("s", "dir", None, "dir", "0");
    directory.entry_type = CatalogEntryType::Directory;
    records.push(directory);
    store.upsert_batch(&records, PersistMode::SyncAll).unwrap();
    let snapshot = store.read_snapshot();
    let first = store.list_files_by_path(&snapshot, "s", None, 2).unwrap();
    assert_eq!(
        first
            .records
            .iter()
            .map(|row| row.id.as_str())
            .collect::<Vec<_>>(),
        vec!["b", "long-id"]
    );
    store.delete("s", "other", PersistMode::SyncAll).unwrap();
    let next = store
        .list_files_by_path(&snapshot, "s", Some(("a", "long-id")), 2)
        .unwrap();
    assert_eq!(
        next.records
            .iter()
            .map(|row| row.path.as_str())
            .collect::<Vec<_>>(),
        vec!["aa", "z"]
    );
    let current = store
        .list_files_by_path(&store.read_snapshot(), "s", None, 10)
        .unwrap();
    assert_eq!(current.records.len(), 3);
    let mut updated = records[0].clone();
    updated.path = "0".into();
    updated.entry_type = CatalogEntryType::Directory;
    store.upsert(&updated, PersistMode::SyncAll).unwrap();
    assert_eq!(
        store
            .list_files_by_path(&store.read_snapshot(), "s", None, 10)
            .unwrap()
            .records
            .len(),
        2
    );
}

#[test]
fn upsert_updates_indexes_and_removes_old_entries() {
    let directory = tempfile::tempdir().unwrap();
    let store = CatalogRecordStore::open(directory.path(), DatabaseConfig::default()).unwrap();
    let mut entry = record("source-a", "file-1", Some("dir-1"), "one.txt", "/one.txt");
    store.upsert(&entry, PersistMode::SyncData).unwrap();
    entry.name = "two.txt".to_owned();
    entry.path = "/two.txt".to_owned();
    entry.hash_sha256 = Some("def".to_owned());
    store.upsert(&entry, PersistMode::SyncData).unwrap();
    let snapshot = store.read_snapshot();
    assert!(store
        .find_by_path(
            &snapshot,
            "source-a",
            "/one.txt",
            None,
            ScanDirection::Forward,
            10
        )
        .unwrap()
        .records
        .is_empty());
    assert_eq!(
        store
            .find_by_path(
                &snapshot,
                "source-a",
                "/two.txt",
                None,
                ScanDirection::Forward,
                10
            )
            .unwrap()
            .records,
        vec![entry.clone()]
    );
    assert!(store
        .find_by_hash(
            &snapshot,
            "source-a",
            "abc",
            None,
            ScanDirection::Forward,
            10
        )
        .unwrap()
        .records
        .is_empty());
    assert_eq!(
        store
            .find_by_hash(
                &snapshot,
                "source-a",
                "def",
                None,
                ScanDirection::Forward,
                10
            )
            .unwrap()
            .records,
        vec![entry]
    );
}

#[test]
fn delete_removes_record_and_indexes() {
    let directory = tempfile::tempdir().unwrap();
    let store = CatalogRecordStore::open(directory.path(), DatabaseConfig::default()).unwrap();
    let entry = record("source-a", "file-1", None, "one.txt", "/one.txt");
    store.upsert(&entry, PersistMode::SyncData).unwrap();
    assert!(store
        .delete("source-a", "file-1", PersistMode::SyncData)
        .unwrap());
    let snapshot = store.read_snapshot();
    assert!(store
        .get(&snapshot, "source-a", "file-1")
        .unwrap()
        .is_none());
    assert!(store
        .list_by_parent(
            &snapshot,
            "source-a",
            None,
            None,
            ScanDirection::Forward,
            10
        )
        .unwrap()
        .records
        .is_empty());
}

#[test]
fn parent_listing_is_keyset_paginated_and_source_isolated() {
    let directory = tempfile::tempdir().unwrap();
    let store = CatalogRecordStore::open(directory.path(), DatabaseConfig::default()).unwrap();
    for id in ["a", "b", "c"] {
        store
            .upsert(
                &record("source-a", id, Some("dir"), id, &format!("/{id}")),
                PersistMode::SyncData,
            )
            .unwrap();
    }
    store
        .upsert(
            &record("source-b", "other", Some("dir"), "other", "/other"),
            PersistMode::SyncData,
        )
        .unwrap();
    let snapshot = store.read_snapshot();
    let first = store
        .list_by_parent(
            &snapshot,
            "source-a",
            Some("dir"),
            None,
            ScanDirection::Forward,
            2,
        )
        .unwrap();
    assert_eq!(first.records.len(), 2);
    let second = store
        .list_by_parent(
            &snapshot,
            "source-a",
            Some("dir"),
            first.next_cursor.as_deref(),
            ScanDirection::Forward,
            2,
        )
        .unwrap();
    assert_eq!(second.records.len(), 1);
    assert!(store
        .list_by_parent(
            &snapshot,
            "source-b",
            Some("dir"),
            None,
            ScanDirection::Forward,
            10
        )
        .unwrap()
        .records
        .iter()
        .all(|item| item.data_source_id == "source-b"));
}

#[test]
fn batch_upsert_preserves_parent_and_orphan_indexes() {
    let directory = tempfile::tempdir().unwrap();
    let store = CatalogRecordStore::open(directory.path(), DatabaseConfig::default()).unwrap();
    let records = vec![
        record("source-a", "parent", None, "parent", "/parent"),
        record(
            "source-a",
            "child",
            Some("parent"),
            "child",
            "/parent/child",
        ),
    ];
    store.upsert_batch(&records, PersistMode::SyncData).unwrap();
    let snapshot = store.read_snapshot();
    assert_eq!(
        store
            .list_by_parent(
                &snapshot,
                "source-a",
                Some("parent"),
                None,
                ScanDirection::Forward,
                10,
            )
            .unwrap()
            .records,
        vec![records[1].clone()]
    );
    assert!(store
        .list_orphan_directories(&snapshot, "source-a", None, ScanDirection::Forward, 10,)
        .unwrap()
        .records
        .is_empty());
}

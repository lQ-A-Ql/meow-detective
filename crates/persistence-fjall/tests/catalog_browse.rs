use persistence_fjall::{
    instrumentation::ProcessMeasurement, CatalogBrowseQuery, CatalogEntryType, CatalogRecordStore,
    CatalogSort, DatabaseConfig, FileEntryRecord, PersistMode,
};

fn record(index: usize, name: &str) -> FileEntryRecord {
    FileEntryRecord {
        id: format!("entry-{index}"),
        parent_id: Some("parent".into()),
        data_source_id: "source".into(),
        path: format!("/{name}"),
        name: name.into(),
        entry_type: CatalogEntryType::Directory,
        size: Some((index % 3) as u64),
        ext: Some(format!("type{}", index % 3)),
        deleted: false,
        hidden: false,
        system: false,
        read_only: false,
        archive: false,
        encrypted: Some(false),
        created: None,
        modified: match index % 3 {
            0 => None,
            value => chrono::DateTime::from_timestamp(value as i64 - 2, 123),
        },
        accessed: None,
        changed: None,
        hash_sha256: None,
        partition_index: Some(0),
        unix_mode: None,
    }
}

fn query() -> CatalogBrowseQuery<'static> {
    CatalogBrowseQuery {
        source: "source",
        parent: Some("parent"),
        directories_only: true,
        show_hidden: false,
        sort: CatalogSort::Name,
        descending: false,
        offset: 0,
        limit: 20,
    }
}

#[test]
fn unpublished_catalog_pages_bound_pending_writes_and_preserve_indexes() {
    let directory = tempfile::tempdir().unwrap();
    let build = CatalogRecordStore::open(
        directory.path().join("source.fjall.build.test"),
        DatabaseConfig::default(),
    )
    .unwrap();
    let mut parent = record(0, "parent");
    parent.id = "parent".into();
    parent.parent_id = None;
    let cap = 16 * 1024;
    let reserve = || {
        let mut used = 0;
        move |bytes| {
            used += bytes;
            if used > cap {
                return Err(std::io::Error::other("page admission cap"));
            }
            Ok(())
        }
    };
    build
        .append_unpublished_page("source", 7, &mut [parent], reserve())
        .unwrap();
    for i in 1..=32 {
        build
            .append_unpublished_page("source", 7, &mut [record(i, &i.to_string())], reserve())
            .unwrap();
    }
    let mut wrong_source = record(34, "wrong");
    wrong_source.data_source_id = "foreign".into();
    assert!(build
        .append_unpublished_page(
            "source",
            7,
            &mut [record(33, "rolled-back"), wrong_source],
            reserve(),
        )
        .is_err());
    let snapshot = build.read_snapshot();
    assert_eq!(build.count(&snapshot, Some("source")).unwrap(), 33);
    let listed = build.browse(&snapshot, &query()).unwrap();
    assert_eq!(listed.records.len(), 20);
    assert!(listed
        .records
        .iter()
        .all(|record| record.partition_index == Some(7)));
    let published = CatalogRecordStore::open(
        directory.path().join("source.fjall"),
        DatabaseConfig::default(),
    )
    .unwrap();
    assert!(published
        .append_unpublished_page("source", 7, &mut [record(1, "rejected")], reserve())
        .is_err());
}

#[test]
fn native_browse_preserves_natural_order_and_descending_value_ties() {
    let root = tempfile::tempdir().unwrap();
    let store = CatalogRecordStore::open(root.path(), DatabaseConfig::default()).unwrap();
    let names = [
        "!", "0", "00", "1", "01", "2", "10", "A", "a", "a0", "a1", "a2", "a02", "a10", "b", "中",
    ];
    let records = names
        .iter()
        .enumerate()
        .map(|(index, name)| record(index, name))
        .collect::<Vec<_>>();
    store.upsert_batch(&records, PersistMode::SyncAll).unwrap();
    let snapshot = store.read_snapshot();
    let page = store.browse(&snapshot, &query()).unwrap();
    assert_eq!(
        page.records
            .iter()
            .map(|record| record.name.as_str())
            .collect::<Vec<_>>(),
        names
    );
    for sort in [
        CatalogSort::Size,
        CatalogSort::Modified,
        CatalogSort::Extension,
    ] {
        let mut request = query();
        request.directories_only = false;
        request.sort = sort;
        request.descending = true;
        let mut expected = records.clone();
        expected.sort_by_key(|record| std::cmp::Reverse(record.size.unwrap()));
        let actual = store.browse(&snapshot, &request).unwrap();
        assert_eq!(actual.records, expected);
        for (position, entry) in expected.iter().enumerate() {
            assert_eq!(
                store
                    .entry_position(&snapshot, &request, &entry.id)
                    .unwrap(),
                Some(position as u64),
            );
        }
        assert_eq!(
            store
                .entry_position(&snapshot, &request, "missing")
                .unwrap(),
            None
        );
        request.offset = 3;
        request.limit = 4;
        assert_eq!(
            store.browse(&snapshot, &request).unwrap().records,
            expected[3..7]
        );
    }
}

#[test]
fn browse_pages_and_fully_filtered_counts_do_not_scan_the_directory() {
    let root = tempfile::tempdir().unwrap();
    let store = CatalogRecordStore::open(root.path(), DatabaseConfig::default()).unwrap();
    let mut batch = Vec::new();
    for index in 0..20_000 {
        let mut entry = record(index, &format!("folder{index}"));
        entry.system = index % 2 == 0;
        batch.push(entry);
        if batch.len() == 500 {
            store.upsert_batch(&batch, PersistMode::Buffer).unwrap();
            batch.clear();
        }
    }
    let snapshot = store.read_snapshot();
    let measurement = ProcessMeasurement::start().unwrap();
    let mut request = query();
    request.offset = 10;
    request.limit = 5;
    let page = store.browse(&snapshot, &request).unwrap();
    assert_eq!(page.total, 10_000);
    assert_eq!(page.records[0].name, "folder21");
    assert!(measurement.snapshot().scan_entries <= 60);
    assert_eq!(
        store
            .child_directory_count(&snapshot, "source", Some("parent"), false)
            .unwrap(),
        10_000
    );
    drop(measurement);
    request.offset = 8_190;
    request.limit = 7;
    let deep = store.browse(&snapshot, &request).unwrap();
    assert_eq!(
        deep.records
            .iter()
            .map(|entry| entry.name.clone())
            .collect::<Vec<_>>(),
        (8_190..8_197)
            .map(|index| format!("folder{}", index * 2 + 1))
            .collect::<Vec<_>>(),
    );
    request.offset += request.limit;
    assert_eq!(
        store.browse(&snapshot, &request).unwrap().records[0].name,
        "folder16395",
    );
    request.directories_only = false;
    request.sort = CatalogSort::Size;
    request.descending = true;
    request.offset = 8_193;
    let mut expected = (0..20_000)
        .filter(|index| index % 2 != 0)
        .collect::<Vec<_>>();
    expected.sort_by_key(|index| (std::cmp::Reverse(index % 3), *index));
    assert_eq!(
        store
            .browse(&snapshot, &request)
            .unwrap()
            .records
            .iter()
            .map(|entry| entry.name.clone())
            .collect::<Vec<_>>(),
        expected[8_193..8_200]
            .iter()
            .map(|index| format!("folder{index}"))
            .collect::<Vec<_>>(),
    );
    request.offset = usize::MAX;
    assert!(store
        .browse(&snapshot, &request)
        .unwrap()
        .records
        .is_empty());
    let mut hidden = record(20_001, "hidden");
    hidden.parent_id = Some("all-hidden".into());
    hidden.hidden = true;
    store.upsert(&hidden, PersistMode::SyncAll).unwrap();
    let snapshot = store.read_snapshot();
    let measurement = ProcessMeasurement::start().unwrap();
    assert_eq!(
        store
            .child_directory_count(&snapshot, "source", Some("all-hidden"), false)
            .unwrap(),
        0
    );
    assert_eq!(measurement.snapshot().scan_entries, 0);
}

#[test]
fn parallel_replacement_moves_and_deletes_keep_parent_counts_consistent() {
    let root = tempfile::tempdir().unwrap();
    let store = CatalogRecordStore::open(root.path(), DatabaseConfig::default()).unwrap();
    let entries = (0..1_024)
        .map(|index| record(index, &format!("folder{index}")))
        .collect::<Vec<_>>();
    for _ in 0..2 {
        let mut chunks = entries.chunks(128);
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let session = store.begin_write("source").unwrap();
        session
            .append(&cancel, || Ok(chunks.next().map(|batch| batch.to_vec())))
            .unwrap();
        session.finish(&cancel).unwrap();
        assert_eq!(
            store
                .browse(&store.read_snapshot(), &query())
                .unwrap()
                .total,
            1_024
        );
    }
    let mut moved = entries[0].clone();
    moved.parent_id = Some("other-parent".into());
    moved.system = true;
    store.upsert(&moved, PersistMode::SyncAll).unwrap();
    store
        .delete("source", &entries[1].id, PersistMode::SyncAll)
        .unwrap();
    let snapshot = store.read_snapshot();
    assert_eq!(store.browse(&snapshot, &query()).unwrap().total, 1_022);
    assert_eq!(
        store
            .child_directory_count(&snapshot, "source", Some("other-parent"), false)
            .unwrap(),
        0
    );
    assert_eq!(
        store
            .child_directory_count(&snapshot, "source", Some("other-parent"), true)
            .unwrap(),
        1
    );
}

#[test]
fn streamed_replacement_counts_commit_and_rollback_with_catalog_records() {
    let root = tempfile::tempdir().unwrap();
    let store = CatalogRecordStore::open(root.path(), DatabaseConfig::default()).unwrap();
    let mut parent = record(0, "parent");
    parent.id = "parent".into();
    parent.parent_id = None;
    let mut first = Some(vec![record(1, "first"), record(2, "second")]);
    store
        .replace_subtree_streamed::<std::io::Error, _, _>(
            "source",
            &parent,
            0,
            PersistMode::SyncAll,
            |_| Ok(()),
            || Ok(first.take()),
        )
        .unwrap();
    let before = store
        .browse(&store.read_snapshot(), &query())
        .unwrap()
        .records;
    let mut pending = Some(vec![record(3, "third")]);
    let interrupted = store.replace_subtree_streamed::<std::io::Error, _, _>(
        "source",
        &parent,
        0,
        PersistMode::SyncAll,
        |_| Ok(()),
        || {
            if let Some(records) = pending.take() {
                return Ok(Some(records));
            }
            std::fs::File::open(root.path().join("missing-evidence-input"))?;
            Ok(None)
        },
    );
    assert!(interrupted.is_err());
    let page = store.browse(&store.read_snapshot(), &query()).unwrap();
    assert_eq!(page.total, 2);
    assert_eq!(page.records, before);

    let remaining = std::rc::Rc::new(std::cell::Cell::new(None));
    let budget = remaining.clone();
    let mut pending = Some(vec![record(5, "rejected")]);
    let rejected = store.replace_subtree_streamed::<std::io::Error, _, _>(
        "source",
        &parent,
        0,
        PersistMode::SyncAll,
        move |bytes| {
            assert!(bytes > 0);
            if let Some(remaining) = budget.get() {
                if remaining == 0 {
                    return Err(std::io::Error::from(std::io::ErrorKind::WouldBlock));
                }
                budget.set(Some(remaining - 1));
            }
            Ok(())
        },
        || {
            remaining.set(Some(2));
            Ok(pending.take())
        },
    );
    assert!(matches!(
        rejected,
        Err(persistence_fjall::CatalogStreamError::Storage(
            persistence_fjall::FjallStorageError::Io(error)
        )) if error.kind() == std::io::ErrorKind::WouldBlock
    ));
    let page = store.browse(&store.read_snapshot(), &query()).unwrap();
    assert_eq!(page.total, 2);
    assert_eq!(page.records, before);

    let mut replacement = Some(vec![record(4, "fourth")]);
    store
        .replace_subtree_streamed::<std::io::Error, _, _>(
            "source",
            &parent,
            0,
            PersistMode::SyncAll,
            |_| Ok(()),
            || Ok(replacement.take()),
        )
        .unwrap();
    let page = store.browse(&store.read_snapshot(), &query()).unwrap();
    assert_eq!(page.total, 1);
    assert_eq!(page.records[0].name, "fourth");
}

#[test]
fn timeline_page_parent_merge_handles_order_duplicates_sparse_gaps_and_snapshot_isolation() {
    use persistence_fjall::{
        FjallStorageError, SourceStore, TimelineParentKind, TimelineRecord, TimelineRecordStore,
    };
    let root = tempfile::tempdir().unwrap();
    let source = SourceStore::open(root.path(), DatabaseConfig::default()).unwrap();
    let catalog = CatalogRecordStore::from_source_store(source.clone());
    let timeline = TimelineRecordStore::from_source_store(source);
    let before = timeline.read_snapshot();
    let mut entries: Vec<_> = (0..130)
        .map(|i| {
            let mut entry = record(i, "entry");
            entry.id = format!("file-{i:03}");
            entry
        })
        .collect();
    entries[50].data_source_id = "foreign".into();
    for (index, id) in [(130, "file-2"), (131, "file-10"), (132, "file-猫")] {
        let mut entry = record(index, id);
        entry.id = id.into();
        entries.push(entry);
    }
    catalog
        .upsert_batch(&entries, PersistMode::SyncAll)
        .unwrap();
    let event = |id: &str| TimelineRecord {
        id: format!("event-{id}"),
        data_source_id: "source".into(),
        source_object_id: id.into(),
        parent_kind: TimelineParentKind::File,
        event_type: "FILE_CREATED".into(),
        timestamp: chrono::DateTime::UNIX_EPOCH,
        title: String::new(),
        description: String::new(),
        parser_id: None,
        parser_version: None,
        confidence: None,
        source_attribution: None,
        attrs: Default::default(),
    };
    let events = [
        event("file-129"),
        event("file-000"),
        event("file-000"),
        event("file-001"),
    ];
    assert!(matches!(
        timeline.require_page_parents(&before, "source", &events),
        Err(FjallStorageError::InvalidEnvelope(message))
            if message == "read snapshot catalog changed after capture"
    ));
    let after = timeline.read_snapshot();
    timeline
        .require_page_parents(&after, "source", &events)
        .unwrap();
    let mixed = [
        event("file-10"),
        event("file-2"),
        event("file-猫"),
        event("file-10"),
    ];
    timeline
        .require_page_parents(&after, "source", &mixed)
        .unwrap();
    assert!(matches!(
        timeline.require_page_parents(&after, "source", &[event("file-050")]),
        Err(FjallStorageError::TimelineIndexCorrupt)
    ));
    assert!(matches!(
        timeline.require_page_parents(&after, "foreign", &events),
        Err(FjallStorageError::TimelineRecordIdentityMismatch)
    ));
}

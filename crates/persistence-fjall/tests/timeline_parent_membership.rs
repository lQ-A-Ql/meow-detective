use std::{collections::BTreeMap, path::Path, sync::atomic::AtomicBool};

use chrono::{TimeZone, Utc};
use persistence_fjall::{
    ArtifactRecord, ArtifactRecordStore, CatalogEntryType, CatalogRecordStore, DatabaseConfig,
    FileEntryRecord, FjallStorageError, PersistMode, ScanDirection, SegmentLimits,
    SourceReadSnapshot, SourceStore, TimelineParentKind, TimelineRecord, TimelineRecordStore,
};

fn workspace() -> tempfile::TempDir {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.codex-tmp/parent-membership");
    std::fs::create_dir_all(&root).unwrap();
    tempfile::tempdir_in(root).unwrap()
}

fn file(source: &str, id: &str) -> FileEntryRecord {
    FileEntryRecord {
        id: id.into(),
        parent_id: None,
        data_source_id: source.into(),
        path: format!("/{id}"),
        name: id.into(),
        entry_type: CatalogEntryType::File,
        size: Some(1),
        ext: None,
        deleted: false,
        hidden: false,
        system: false,
        read_only: false,
        archive: false,
        encrypted: Some(false),
        created: None,
        modified: None,
        accessed: None,
        changed: None,
        hash_sha256: None,
        partition_index: None,
        unix_mode: None,
    }
}

fn artifact(source: &str, id: &str) -> ArtifactRecord {
    ArtifactRecord {
        id: id.into(),
        data_source_id: source.into(),
        artifact_type: "Native".into(),
        source_object_id: None,
        content_sha256: None,
        attrs: serde_json::json!({}),
    }
}

fn event(id: &str, parent: &str) -> TimelineRecord {
    TimelineRecord {
        id: id.into(),
        data_source_id: "source".into(),
        source_object_id: parent.into(),
        event_type: "event".into(),
        timestamp: Utc.timestamp_opt(1_700_000_000, 0).unwrap(),
        title: id.into(),
        description: parent.into(),
        parser_id: None,
        parser_version: None,
        confidence: None,
        source_attribution: None,
        attrs: BTreeMap::new(),
    }
}

fn records(store: &TimelineRecordStore, snapshot: &SourceReadSnapshot) -> Vec<TimelineRecord> {
    let mut cursor = None;
    let mut records = Vec::new();
    loop {
        let page = store
            .scan_by_source(snapshot, "source", cursor.as_deref(), 128)
            .unwrap();
        records.extend(page.records);
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    records
}

#[test]
fn parent_membership_merges_unique_parents_and_restores_exact_primary_order() {
    let root = workspace();
    let source = SourceStore::open(root.path().join("source"), DatabaseConfig::default()).unwrap();
    let catalog = CatalogRecordStore::from_source_store(source.clone());
    catalog
        .upsert_batch(
            &[
                file("source", "9"),
                file("source", "10"),
                file("other", "artifact"),
            ],
            PersistMode::SyncAll,
        )
        .unwrap();
    ArtifactRecordStore::from_source_store(source.clone())
        .upsert_batch(&[artifact("source", "artifact")], PersistMode::SyncAll)
        .unwrap();
    let timeline = TimelineRecordStore::from_source_store(source);
    let events = (0..513)
        .map(|index| {
            event(
                &format!("event-{index:04}"),
                ["9", "10", "artifact", "source"][index % 4],
            )
        })
        .collect::<Vec<_>>();
    timeline
        .upsert_batch(&events, PersistMode::SyncAll)
        .unwrap();
    let snapshot = timeline.read_snapshot();
    persistence_fjall::instrumentation::enable();
    persistence_fjall::instrumentation::reset();
    let mut membership = timeline
        .prepare_parent_membership(
            &snapshot,
            "source",
            root.path(),
            SegmentLimits {
                max_records: 3,
                max_bytes: 4096,
            },
            &AtomicBool::new(false),
            None,
        )
        .unwrap();
    let work = persistence_fjall::instrumentation::snapshot();
    assert_eq!(work.point_reads, 0);
    assert!(work.scan_entries <= 513 + 513 / 3 + 5, "{work:?}");
    let actual = records(&timeline, &snapshot);
    assert_eq!(actual, events);
    for record in &actual {
        let kind = membership.require(record).unwrap();
        assert_eq!(
            kind,
            match record.source_object_id.as_str() {
                "9" | "10" => TimelineParentKind::File,
                "artifact" => TimelineParentKind::Artifact,
                "source" => TimelineParentKind::SourceRevision,
                _ => unreachable!(),
            }
        );
    }
    membership.finish().unwrap();
    assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 1);
}

#[test]
fn parent_membership_preserves_old_snapshot_and_rejects_ambiguous_or_missing_parents() {
    let root = workspace();
    let source = SourceStore::open(root.path().join("source"), DatabaseConfig::default()).unwrap();
    let catalog = CatalogRecordStore::from_source_store(source.clone());
    catalog
        .upsert(&file("source", "42"), PersistMode::SyncAll)
        .unwrap();
    let artifacts = ArtifactRecordStore::from_source_store(source.clone());
    let timeline = TimelineRecordStore::from_source_store(source);
    let record = event("event", "42");
    timeline.upsert(&record, PersistMode::SyncAll).unwrap();
    let original = timeline.read_snapshot();
    artifacts
        .upsert(&artifact("source", "42"), PersistMode::SyncAll)
        .unwrap();
    let mut membership = timeline
        .prepare_parent_membership(
            &original,
            "source",
            root.path(),
            SegmentLimits {
                max_records: 2,
                max_bytes: 4096,
            },
            &AtomicBool::new(false),
            None,
        )
        .unwrap();
    assert_eq!(
        membership.require(&record).unwrap(),
        TimelineParentKind::File
    );
    membership.finish().unwrap();
    assert!(matches!(
        timeline.prepare_parent_membership(
            &timeline.read_snapshot(),
            "source",
            root.path(),
            SegmentLimits {
                max_records: 2,
                max_bytes: 4096
            },
            &AtomicBool::new(false),
            None,
        ),
        Err(FjallStorageError::TimelineIndexCorrupt)
    ));
    catalog
        .delete("source", "42", PersistMode::SyncAll)
        .unwrap();
    artifacts
        .delete("source", "42", PersistMode::SyncAll)
        .unwrap();
    assert!(matches!(
        timeline.prepare_parent_membership(
            &timeline.read_snapshot(),
            "source",
            root.path(),
            SegmentLimits {
                max_records: 2,
                max_bytes: 4096
            },
            &AtomicBool::new(false),
            None,
        ),
        Err(FjallStorageError::TimelineIndexCorrupt)
    ));
    assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 1);
}

#[test]
fn parent_membership_rejects_wrong_order_changed_records_and_unconsumed_events() {
    let root = workspace();
    let source = SourceStore::open(root.path().join("source"), DatabaseConfig::default()).unwrap();
    CatalogRecordStore::from_source_store(source.clone())
        .upsert(&file("source", "file"), PersistMode::SyncAll)
        .unwrap();
    let timeline = TimelineRecordStore::from_source_store(source);
    let events = vec![event("1", "file"), event("22", "file")];
    timeline
        .upsert_batch(&events, PersistMode::SyncAll)
        .unwrap();
    let snapshot = timeline.read_snapshot();
    for corruption in ["order", "parent", "timestamp", "unconsumed"] {
        let mut membership = timeline
            .prepare_parent_membership(
                &snapshot,
                "source",
                root.path(),
                SegmentLimits {
                    max_records: 1,
                    max_bytes: 4096,
                },
                &AtomicBool::new(false),
                None,
            )
            .unwrap();
        if corruption == "unconsumed" {
            membership.require(&events[0]).unwrap();
            assert!(membership.finish().is_err());
            continue;
        }
        let mut record = events[usize::from(corruption == "order")].clone();
        if corruption == "parent" {
            record.source_object_id = "changed".into();
        }
        if corruption == "timestamp" {
            record.timestamp += chrono::Duration::seconds(1);
        }
        assert!(membership.require(&record).is_err());
    }
    assert!(matches!(
        timeline.prepare_parent_membership(
            &snapshot,
            "source",
            root.path(),
            SegmentLimits {
                max_records: 1,
                max_bytes: 4096
            },
            &AtomicBool::new(true),
            None,
        ),
        Err(FjallStorageError::Cancelled)
    ));
    assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 1);
}

#[test]
fn sparse_parent_membership_bounds_unrelated_key_scans() {
    let root = workspace();
    let source = SourceStore::open(root.path().join("source"), DatabaseConfig::default()).unwrap();
    let catalog = CatalogRecordStore::from_source_store(source.clone());
    let files = (0..2048)
        .map(|index| file("source", &format!("parent-{index:04}")))
        .collect::<Vec<_>>();
    catalog.upsert_batch(&files, PersistMode::SyncAll).unwrap();
    let timeline = TimelineRecordStore::from_source_store(source);
    let events = [event("1", "parent-0000"), event("2", "parent-2047")];
    timeline
        .upsert_batch(&events, PersistMode::SyncAll)
        .unwrap();
    let snapshot = timeline.read_snapshot();
    persistence_fjall::instrumentation::enable();
    persistence_fjall::instrumentation::reset();
    let mut membership = timeline
        .prepare_parent_membership(
            &snapshot,
            "source",
            root.path(),
            SegmentLimits {
                max_records: 2,
                max_bytes: 4096,
            },
            &AtomicBool::new(false),
            None,
        )
        .unwrap();
    let counters = persistence_fjall::instrumentation::snapshot();
    assert_eq!(counters.point_reads, 0);
    assert!(counters.scan_entries <= 36, "{counters:?}");
    for record in events {
        assert_eq!(
            membership.require(&record).unwrap(),
            TimelineParentKind::File
        );
    }
    membership.finish().unwrap();
    assert!(catalog
        .list_all(&snapshot, "source", None, ScanDirection::Forward, 1)
        .is_ok());
}

#[test]
fn catalog_reference_parent_membership_checks_index_identity_deadline_and_snapshot_owner() {
    let root = workspace();
    let source = SourceStore::open(root.path().join("source"), DatabaseConfig::default()).unwrap();
    CatalogRecordStore::from_source_store(source.clone())
        .upsert(&file("source", "file"), PersistMode::SyncAll)
        .unwrap();
    persistence_fjall::seal_source_generation_with_control(
        &source,
        "source",
        "initial",
        &"a".repeat(64),
        &AtomicBool::new(false),
        |_, _| {},
    )
    .unwrap();
    let derived = persistence_fjall::clone_catalog_generation_with_control(
        &source,
        "source",
        root.path().join("derived"),
        DatabaseConfig::default(),
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap();
    let timeline = TimelineRecordStore::from_source_store(derived.clone());
    let record = event("event", "file");
    timeline.upsert(&record, PersistMode::SyncAll).unwrap();
    let snapshot = timeline.read_snapshot();
    let limits = SegmentLimits {
        max_records: 2,
        max_bytes: 4096,
    };
    let mut membership = timeline
        .prepare_parent_membership(
            &snapshot,
            "source",
            root.path(),
            limits,
            &AtomicBool::new(false),
            None,
        )
        .unwrap();
    assert_eq!(
        membership.require(&record).unwrap(),
        TimelineParentKind::File
    );
    membership.finish().unwrap();
    assert!(matches!(timeline.prepare_parent_membership(
        &snapshot, "source", root.path(), limits, &AtomicBool::new(false), Some(1),
    ), Err(FjallStorageError::Io(error)) if error.kind() == std::io::ErrorKind::TimedOut));
    assert!(timeline
        .prepare_parent_membership(
            &source.database().read_snapshot(),
            "source",
            root.path(),
            limits,
            &AtomicBool::new(false),
            None,
        )
        .is_err());
    let entries = snapshot
        .keyset(
            persistence_fjall::KeyspaceName::TimelineIndexes,
            &persistence_fjall::encode_key(
                "timeline.object",
                &[persistence_fjall::KeyPart::Text("source".into())],
            )
            .unwrap(),
            None,
            ScanDirection::Forward,
            1,
        )
        .unwrap();
    derived
        .write_raw(
            persistence_fjall::KeyspaceName::TimelineIndexes,
            entries[0].key.clone(),
            b"wrong-primary-key".to_vec(),
            PersistMode::SyncAll,
        )
        .unwrap();
    assert!(matches!(
        timeline.prepare_parent_membership(
            &timeline.read_snapshot(),
            "source",
            root.path(),
            limits,
            &AtomicBool::new(false),
            None,
        ),
        Err(FjallStorageError::TimelineIndexCorrupt)
    ));
    assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 2);
}

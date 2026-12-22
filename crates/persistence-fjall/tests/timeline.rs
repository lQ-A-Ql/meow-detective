use chrono::{DateTime, TimeZone, Utc};
use persistence_fjall::{
    decode_timestamp_desc, encode_timestamp_desc, DatabaseConfig, FjallStorageError, PersistMode,
    ScanDirection, TimelineRecord, TimelineRecordStore,
};
use serde_json::json;
use std::collections::BTreeMap;

fn timestamp(seconds: i64) -> DateTime<Utc> {
    Utc.timestamp_opt(seconds, 0).single().unwrap()
}

fn record(
    source: &str,
    id: &str,
    event_type: &str,
    object_id: &str,
    seconds: i64,
) -> TimelineRecord {
    TimelineRecord {
        id: id.to_owned(),
        data_source_id: source.to_owned(),
        source_object_id: object_id.to_owned(),
        parent_kind: persistence_fjall::TimelineParentKind::File,
        event_type: event_type.to_owned(),
        timestamp: timestamp(seconds),
        title: format!("title-{id}"),
        description: format!("description-{id}"),
        parser_id: Some("parser".to_owned()),
        parser_version: Some("1".to_owned()),
        confidence: Some(0.9),
        source_attribution: Some("fixture".to_owned()),
        attrs: BTreeMap::from([(String::from("key"), json!(id))]),
    }
}

#[test]
fn typed_timeline_parent_belongs_to_the_captured_source_snapshot() {
    use persistence_fjall::{ArtifactRecord, ArtifactRecordStore, SourceStore, TimelineParentKind};
    let root = tempfile::tempdir().unwrap();
    let source_store = SourceStore::open(root.path(), DatabaseConfig::default()).unwrap();
    let artifacts = ArtifactRecordStore::from_source_store(source_store.clone());
    let timeline = TimelineRecordStore::from_source_store(source_store);
    let before = timeline.read_snapshot();
    artifacts
        .upsert(
            &ArtifactRecord {
                id: "parent".into(),
                data_source_id: "source".into(),
                artifact_type: "Native".into(),
                source_object_id: None,
                content_sha256: None,
                attrs: json!({}),
            },
            PersistMode::SyncAll,
        )
        .unwrap();
    let mut event = record("source", "event", "activity", "parent", 0);
    event.parent_kind = TimelineParentKind::Artifact;
    timeline.upsert(&event, PersistMode::SyncAll).unwrap();
    assert!(timeline.require_parent(&before, &event).is_err());
    let after = timeline.read_snapshot();
    let persisted = timeline.get(&after, "source", "event").unwrap().unwrap();
    assert_eq!(persisted, event);
    timeline.require_parent(&after, &persisted).unwrap();
    event.parent_kind = TimelineParentKind::File;
    assert!(timeline.require_parent(&after, &event).is_err());
    event.parent_kind = TimelineParentKind::SourceRevision;
    assert!(timeline.require_parent(&after, &event).is_err());
    event.source_object_id = "source".into();
    timeline.require_parent(&after, &event).unwrap();
}

#[test]
fn bounded_source_scan_preserves_every_record_and_rejects_an_oversized_body() {
    let root = tempfile::tempdir().unwrap();
    let store = TimelineRecordStore::open(root.path(), DatabaseConfig::default()).unwrap();
    let records = (0..9)
        .map(|index| {
            record(
                "source",
                &format!("event-{index}"),
                "FILE_CREATED",
                "file",
                index,
            )
        })
        .collect::<Vec<_>>();
    store.upsert_batch(&records, PersistMode::SyncAll).unwrap();
    let snapshot = store.read_snapshot();
    let mut cursor = None;
    let mut actual = Vec::new();
    let complete = store.scan_by_source(&snapshot, "source", None, 9).unwrap();
    assert_eq!(complete.records, records);
    assert!(complete.next_cursor.is_none());
    assert!(store
        .scan_by_source(&snapshot, "source", None, 0)
        .unwrap()
        .records
        .is_empty());
    loop {
        let page = store
            .scan_by_source_bounded(&snapshot, "source", cursor.as_deref(), 2, 4096)
            .unwrap();
        assert!(page.records.len() <= 2);
        actual.extend(page.records.into_iter().map(|record| record.id));
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    assert_eq!(
        actual,
        records
            .iter()
            .map(|record| record.id.clone())
            .collect::<Vec<_>>()
    );
    assert!(matches!(
        store.scan_by_source_bounded(&snapshot, "source", None, 2, 1),
        Err(FjallStorageError::ReadPageLimit { .. })
    ));
}

#[test]
fn replacement_commits_records_counts_indexes_and_revision_together() {
    let root = tempfile::tempdir().unwrap();
    let store = TimelineRecordStore::open(root.path(), DatabaseConfig::default()).unwrap();
    let mut original = record("source", "old", "FILE_CREATED", "file", 10);
    original.parser_id = Some("timeline.file_created".into());
    let unrelated = record("source", "analysis", "LOGON", "file", 20);
    store
        .upsert_batch(&[original.clone(), unrelated], PersistMode::SyncAll)
        .unwrap();
    let before = store.read_snapshot();
    let revision = store.cursor_revision(&before).unwrap();
    let mut replacement = record("source", "new", "FILE_MODIFIED", "file", 30);
    replacement.parser_id = Some("timeline.file_modified".into());
    let mut invalid = replacement.clone();
    invalid.id.clear();
    let mut invalid_batch = Some(vec![replacement.clone(), invalid]);
    assert!(store
        .replace_by_parser_prefix_streamed::<persistence_fjall::FjallStorageError, _>(
            "source",
            "timeline.file_",
            PersistMode::SyncAll,
            || Ok(invalid_batch.take()),
        )
        .is_err());
    let failed = store.read_snapshot();
    assert_eq!(store.get(&failed, "source", "old").unwrap(), Some(original));
    assert_eq!(store.cursor_revision(&failed).unwrap(), revision);
    let mut batch = Some(vec![replacement]);
    store
        .replace_by_parser_prefix_streamed::<persistence_fjall::FjallStorageError, _>(
            "source",
            "timeline.file_",
            PersistMode::SyncAll,
            || Ok(batch.take()),
        )
        .unwrap();
    let after = store.read_snapshot();
    assert!(store.get(&after, "source", "old").unwrap().is_none());
    assert!(store.get(&before, "source", "old").unwrap().is_some());
    assert!(store.get(&after, "source", "analysis").unwrap().is_some());
    assert_eq!(
        store.count_by_time(&after, "source", None, None).unwrap(),
        2
    );
    assert_eq!(
        store
            .count_by_type(&after, "source", "FILE_CREATED", None, None)
            .unwrap(),
        0
    );
    assert_eq!(
        store
            .count_by_type(&after, "source", "FILE_MODIFIED", None, None)
            .unwrap(),
        1
    );
    assert_eq!(store.cursor_revision(&after).unwrap(), revision + 1);
}

#[test]
fn empty_timeline_without_count_marker_reports_zero() {
    let root = tempfile::tempdir().unwrap();
    let store = TimelineRecordStore::open(root.path(), DatabaseConfig::default()).unwrap();
    let snapshot = store.read_snapshot();

    assert_eq!(
        store
            .count_by_time(&snapshot, "source", None, None)
            .unwrap(),
        0
    );
    assert_eq!(
        store
            .count_by_type(&snapshot, "source", "LOGON", None, None)
            .unwrap(),
        0
    );
}

#[test]
fn streamed_replacement_rolls_back_every_batch_when_the_producer_fails() {
    let root = tempfile::tempdir().unwrap();
    let store = TimelineRecordStore::open(root.path(), DatabaseConfig::default()).unwrap();
    let mut original = record("source", "old", "FILE_CREATED", "file", 10);
    original.parser_id = Some("timeline.file_created".into());
    let unrelated = record("source", "analysis", "LOGON", "file", 20);
    store
        .upsert_batch(&[original.clone(), unrelated.clone()], PersistMode::SyncAll)
        .unwrap();
    let before = store.read_snapshot();
    let revision = store.cursor_revision(&before).unwrap();
    let mut replacement = record("source", "new", "FILE_MODIFIED", "file", 30);
    replacement.parser_id = Some("timeline.file_modified".into());
    let mut calls = 0usize;

    let error = store
        .replace_by_parser_prefix_streamed(
            "source",
            "timeline.file_",
            PersistMode::SyncAll,
            move || match calls {
                0 => {
                    calls += 1;
                    Ok(Some(vec![replacement.clone()]))
                }
                _ => Err(FjallStorageError::InvalidEnvelope(
                    "injected producer failure".into(),
                )),
            },
        )
        .unwrap_err();

    assert!(matches!(
        error,
        persistence_fjall::TimelineStreamError::Producer(_)
    ));
    let after = store.read_snapshot();
    assert_eq!(store.get(&after, "source", "old").unwrap(), Some(original));
    assert!(store.get(&after, "source", "new").unwrap().is_none());
    assert_eq!(
        store.get(&after, "source", "analysis").unwrap(),
        Some(unrelated)
    );
    assert_eq!(
        store.count_by_time(&after, "source", None, None).unwrap(),
        2
    );
    assert_eq!(store.cursor_revision(&after).unwrap(), revision);
}

#[test]
fn streamed_timeline_deletion_updates_counts_and_cluster_indexes_atomically() {
    let root = tempfile::tempdir().unwrap();
    let store = TimelineRecordStore::open(root.path(), DatabaseConfig::default()).unwrap();
    let mut first = record("source", "first", "FILE_MODIFIED", "file", 10);
    first.description = "same cluster".into();
    first.parser_id = Some("timeline.file_modified".into());
    let mut second = record("source", "second", "FILE_MODIFIED", "file", 20);
    second.description = "same cluster".into();
    second.parser_id = Some("timeline.file_modified".into());
    let mut keep = record("source", "keep", "FILE_MODIFIED", "file", 30);
    keep.description = "same cluster".into();
    keep.parser_id = Some("analysis.keep".into());
    store
        .upsert_batch(&[first, second, keep.clone()], PersistMode::SyncAll)
        .unwrap();
    let before = store.read_snapshot();
    let revision = store.cursor_revision(&before).unwrap();

    let deleted = store
        .delete_by_source_object_where("source", "file", PersistMode::SyncAll, |record| {
            record.parser_id.as_deref() == Some("timeline.file_modified")
        })
        .unwrap();

    assert_eq!(deleted, 2);
    let after = store.read_snapshot();
    assert_eq!(store.get(&after, "source", "keep").unwrap(), Some(keep));
    assert_eq!(
        store
            .count_by_type(&after, "source", "FILE_MODIFIED", None, None)
            .unwrap(),
        1
    );
    assert_eq!(store.cursor_revision(&after).unwrap(), revision + 1);
    assert_eq!(
        store
            .list_by_cluster(&after, "source", None, ScanDirection::Forward, 10)
            .unwrap()
            .records
            .iter()
            .map(|record| record.id.as_str())
            .collect::<Vec<_>>(),
        vec!["keep"]
    );
}

#[test]
fn upsert_and_delete_clean_all_timeline_indexes() {
    let directory = tempfile::tempdir().unwrap();
    let store = TimelineRecordStore::open(directory.path(), DatabaseConfig::default()).unwrap();
    let mut event = record("source-a", "event-1", "FILE_MODIFIED", "file-1", 10);
    store.upsert(&event, PersistMode::SyncData).unwrap();
    event.title = "updated".to_owned();
    event.event_type = "FILE_CREATED".to_owned();
    event.source_object_id = "file-2".to_owned();
    event.timestamp = timestamp(20);
    store.upsert(&event, PersistMode::SyncData).unwrap();

    let snapshot = store.read_snapshot();
    assert_eq!(
        store
            .list_by_type(
                &snapshot,
                "source-a",
                "FILE_CREATED",
                None,
                ScanDirection::Forward,
                10,
            )
            .unwrap()
            .records,
        vec![event.clone()]
    );
    assert!(store
        .list_by_type(
            &snapshot,
            "source-a",
            "FILE_MODIFIED",
            None,
            ScanDirection::Forward,
            10,
        )
        .unwrap()
        .records
        .is_empty());
    assert!(store
        .list_by_source_object(
            &snapshot,
            "source-a",
            "file-1",
            None,
            ScanDirection::Forward,
            10,
        )
        .unwrap()
        .records
        .is_empty());

    assert!(store
        .delete("source-a", "event-1", PersistMode::SyncData)
        .unwrap());
    let snapshot = store.read_snapshot();
    assert!(store
        .get(&snapshot, "source-a", "event-1")
        .unwrap()
        .is_none());
    assert!(store
        .list_by_source(&snapshot, "source-a", None, ScanDirection::Forward, 10)
        .unwrap()
        .records
        .is_empty());
    assert!(!store
        .delete("source-a", "event-1", PersistMode::SyncData)
        .unwrap());
}

#[test]
fn timeline_batch_upsert_writes_all_records_and_indexes() {
    let directory = tempfile::tempdir().unwrap();
    let store = TimelineRecordStore::open(directory.path(), DatabaseConfig::default()).unwrap();
    let records = vec![
        record("source-a", "batch-a", "FILE_MODIFIED", "file-a", 30),
        record("source-a", "batch-b", "FILE_MODIFIED", "file-b", 20),
    ];
    store.upsert_batch(&records, PersistMode::SyncData).unwrap();
    let snapshot = store.read_snapshot();
    assert_eq!(
        store
            .list_by_source(&snapshot, "source-a", None, ScanDirection::Forward, 10)
            .unwrap()
            .records,
        records
    );
}

#[test]
fn timeline_index_counts_match_type_and_time_filters() {
    let directory = tempfile::tempdir().unwrap();
    let store = TimelineRecordStore::open(directory.path(), DatabaseConfig::default()).unwrap();
    let records = [
        record("source-a", "a", "CREATE", "file-a", 30),
        record("source-a", "b", "MODIFY", "file-b", 20),
        record("source-a", "c", "CREATE", "file-c", 10),
    ];
    store.upsert_batch(&records, PersistMode::SyncData).unwrap();
    let snapshot = store.read_snapshot();
    assert_eq!(
        store
            .count_by_time(
                &snapshot,
                "source-a",
                Some(timestamp(15)),
                Some(timestamp(30))
            )
            .unwrap(),
        2
    );
    assert_eq!(
        store
            .count_by_type(&snapshot, "source-a", "CREATE", Some(timestamp(15)), None,)
            .unwrap(),
        1
    );
}

#[test]
fn timeline_aggregate_counts_cover_cross_day_ranges_and_deletes() {
    let directory = tempfile::tempdir().unwrap();
    let store = TimelineRecordStore::open(directory.path(), DatabaseConfig::default()).unwrap();
    let first = record("source-a", "first", "CREATE", "file-a", 86_400 + 10);
    let second = record("source-a", "second", "CREATE", "file-b", 2 * 86_400 + 10);
    let third = record("source-a", "third", "MODIFY", "file-c", 3 * 86_400 + 10);
    store
        .upsert_batch(
            &[first.clone(), second.clone(), third.clone()],
            PersistMode::SyncAll,
        )
        .unwrap();
    let snapshot = store.read_snapshot();
    assert_eq!(
        store
            .count_by_time(
                &snapshot,
                "source-a",
                Some(timestamp(86_400)),
                Some(timestamp(3 * 86_400 + 10)),
            )
            .unwrap(),
        3
    );
    assert_eq!(
        store
            .count_by_type(
                &snapshot,
                "source-a",
                "CREATE",
                Some(timestamp(86_400)),
                Some(timestamp(2 * 86_400 + 10)),
            )
            .unwrap(),
        2
    );
    store
        .delete("source-a", "second", PersistMode::SyncAll)
        .unwrap();
    let snapshot = store.read_snapshot();
    assert_eq!(
        store
            .count_by_time(&snapshot, "source-a", None, None)
            .unwrap(),
        2
    );
    assert_eq!(
        store
            .count_by_type(&snapshot, "source-a", "CREATE", None, None)
            .unwrap(),
        1
    );
}

#[test]
fn repeated_identical_upsert_keeps_timeline_revision_stable() {
    let directory = tempfile::tempdir().unwrap();
    let store = TimelineRecordStore::open(directory.path(), DatabaseConfig::default()).unwrap();
    let event = record("source-a", "same", "EVENT", "file", 10);
    store.upsert(&event, PersistMode::SyncData).unwrap();
    let first_revision = store.cursor_revision(&store.read_snapshot()).unwrap();
    store.upsert(&event, PersistMode::SyncData).unwrap();
    let second_revision = store.cursor_revision(&store.read_snapshot()).unwrap();
    assert_eq!(first_revision, second_revision);
}

#[test]
fn type_and_source_queries_are_keyset_paginated() {
    let directory = tempfile::tempdir().unwrap();
    let store = TimelineRecordStore::open(directory.path(), DatabaseConfig::default()).unwrap();
    for (id, seconds) in [("a", 30), ("b", 20), ("c", 10)] {
        store
            .upsert(
                &record("source-a", id, "FILE_MODIFIED", id, seconds),
                PersistMode::SyncData,
            )
            .unwrap();
    }
    let snapshot = store.read_snapshot();
    let first = store
        .list_by_type(
            &snapshot,
            "source-a",
            "FILE_MODIFIED",
            None,
            ScanDirection::Forward,
            2,
        )
        .unwrap();
    assert_eq!(
        first
            .records
            .iter()
            .map(|item| item.id.as_str())
            .collect::<Vec<_>>(),
        vec!["a", "b"]
    );
    let second = store
        .list_by_type(
            &snapshot,
            "source-a",
            "FILE_MODIFIED",
            first.next_cursor.as_deref(),
            ScanDirection::Forward,
            2,
        )
        .unwrap();
    assert_eq!(
        second
            .records
            .iter()
            .map(|item| item.id.as_str())
            .collect::<Vec<_>>(),
        vec!["c"]
    );
    assert!(second.next_cursor.is_none());
}

#[test]
fn time_indexes_return_newest_first_and_reverse_order() {
    let directory = tempfile::tempdir().unwrap();
    let store = TimelineRecordStore::open(directory.path(), DatabaseConfig::default()).unwrap();
    for (id, seconds) in [("old", 1), ("new", 3), ("middle", 2)] {
        store
            .upsert(
                &record("source-a", id, "EVENT", id, seconds),
                PersistMode::SyncData,
            )
            .unwrap();
    }
    let snapshot = store.read_snapshot();
    let newest = store
        .list_by_time(&snapshot, "source-a", None, ScanDirection::Forward, 10)
        .unwrap();
    assert_eq!(
        newest
            .records
            .iter()
            .map(|item| item.id.as_str())
            .collect::<Vec<_>>(),
        vec!["new", "middle", "old"]
    );
    let oldest = store
        .list_by_time(&snapshot, "source-a", None, ScanDirection::Reverse, 10)
        .unwrap();
    assert_eq!(
        oldest
            .records
            .iter()
            .map(|item| item.id.as_str())
            .collect::<Vec<_>>(),
        vec!["old", "middle", "new"]
    );
}

#[test]
fn indexes_are_isolated_by_source() {
    let directory = tempfile::tempdir().unwrap();
    let store = TimelineRecordStore::open(directory.path(), DatabaseConfig::default()).unwrap();
    store
        .upsert(
            &record("source-a", "same-id", "EVENT", "same-object", 2),
            PersistMode::SyncData,
        )
        .unwrap();
    store
        .upsert(
            &record("source-b", "same-id", "EVENT", "same-object", 1),
            PersistMode::SyncData,
        )
        .unwrap();
    let snapshot = store.read_snapshot();
    let source_a = store
        .list_by_source_object(
            &snapshot,
            "source-a",
            "same-object",
            None,
            ScanDirection::Forward,
            10,
        )
        .unwrap();
    assert_eq!(source_a.records.len(), 1);
    assert_eq!(source_a.records[0].data_source_id, "source-a");
    let source_b = store
        .list_by_source(&snapshot, "source-b", None, ScanDirection::Forward, 10)
        .unwrap();
    assert_eq!(source_b.records.len(), 1);
    assert_eq!(source_b.records[0].data_source_id, "source-b");
}

#[test]
fn timestamp_encoding_round_trips_and_orders_descending() {
    let earlier = encode_timestamp_desc(timestamp(10));
    let later = encode_timestamp_desc(timestamp(20));
    assert!(later < earlier);
    assert_eq!(decode_timestamp_desc(&earlier).unwrap(), timestamp(10));
    assert_eq!(decode_timestamp_desc(&later).unwrap(), timestamp(20));
}

#[test]
fn primary_record_scan_is_source_scoped_and_has_no_point_reads() {
    let root = tempfile::tempdir().unwrap();
    let store = TimelineRecordStore::open(root.path(), DatabaseConfig::default()).unwrap();
    store
        .upsert_batch(
            &[
                record("source", "b", "FILE_MODIFIED", "file-b", 30),
                record("source", "a", "FILE_CREATED", "file-a", 10),
                record("other", "foreign", "FILE_MODIFIED", "file-c", 20),
            ],
            PersistMode::SyncAll,
        )
        .unwrap();
    let snapshot = store.read_snapshot();
    persistence_fjall::instrumentation::enable();
    persistence_fjall::instrumentation::reset();
    let first = store.scan_by_source(&snapshot, "source", None, 1).unwrap();
    let next = store
        .scan_by_source(&snapshot, "source", first.next_cursor.as_deref(), 1)
        .unwrap();
    let counters = persistence_fjall::instrumentation::snapshot();
    persistence_fjall::instrumentation::disable();
    assert_eq!(first.records[0].id, "a");
    assert_eq!(next.records[0].id, "b");
    assert!(next.next_cursor.is_none());
    assert_eq!(counters.point_reads, 0);
    assert_eq!(counters.scan_calls, 2);
    assert!(store
        .scan_by_source(&snapshot, "other", first.next_cursor.as_deref(), 1)
        .is_err());
    assert!(store
        .scan_by_source(&snapshot, "missing", None, 1)
        .unwrap()
        .records
        .is_empty());
    let by_time = store
        .list_by_source(&snapshot, "source", None, ScanDirection::Forward, 2)
        .unwrap();
    assert_eq!(by_time.records[0].id, "b");
}

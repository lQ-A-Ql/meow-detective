use app_services::analysis::query_timeline_filtered_for_case;
use app_services::analysis::TimelineQuery;
use app_services::cases as case_service;
use chrono::{TimeZone, Utc};
use domain::{DataSource, DataSourceId, DataSourceKind, DataSourceProvenance};
use persistence_source::store::{PersistMode, TimelineRecord};
use persistence_source::{
    control::open_source_db,
    runtime::{open_source_for_build, open_source_read_write},
};
use persistence_sqlite::repositories::DataSourceRepo;
use std::collections::BTreeMap;

#[path = "support/fjall_projection.rs"]
mod projection_support;
#[path = "support/query_identity.rs"]
mod query_identity;
#[path = "support/timeline_projection.rs"]
mod timeline_projection;

fn event(id: &str, timestamp: chrono::DateTime<Utc>) -> TimelineRecord {
    TimelineRecord {
        id: id.to_owned(),
        data_source_id: "fjall-source".to_owned(),
        source_object_id: format!("file-{id}"),
        parent_kind: persistence_source::store::TimelineParentKind::File,
        event_type: "FILE_CREATED".to_owned(),
        timestamp,
        title: id.to_owned(),
        description: format!("created {id}"),
        parser_id: Some("test.fjall".to_owned()),
        parser_version: Some("1".to_owned()),
        confidence: Some(1.0),
        source_attribution: Some("fixture".to_owned()),
        attrs: BTreeMap::new(),
    }
}

fn source_event(source_id: &str, id: &str, timestamp: chrono::DateTime<Utc>) -> TimelineRecord {
    TimelineRecord {
        data_source_id: source_id.to_owned(),
        ..event(id, timestamp)
    }
}

fn publish_source(
    case: &source_kernel::source_db::ActiveCase,
    source_id: &str,
    records: &[TimelineRecord],
) {
    let source = DataSource {
        id: DataSourceId(source_id.to_owned()),
        name: source_id.to_owned(),
        kind: DataSourceKind::E01,
        source_path: case.case_root.join(format!("{source_id}.E01")),
        imported_at: Utc::now(),
        provenance: DataSourceProvenance::unknown(),
    };
    case.with_write(|connection| {
        let mut storage =
            persistence_source::control::source_storage(source_id, Some("linux"), None);
        storage.import_state = "ready".to_owned();
        DataSourceRepo::new(connection).insert_with_storage(&case.meta.id, &source, &storage)?;
        query_identity::register(connection, &case.meta.id, &source.id).map(|_| ())
    })
    .unwrap();
    let source_conn = open_source_db(&case.case_root, &source.id).unwrap();
    persistence_source::repositories::DataSourceRepo::new(&source_conn)
        .upsert_source_local_metadata(&case.meta.id, &source)
        .unwrap();
    let fjall = open_source_for_build(&source_conn, &source.id).unwrap();
    for record in records {
        fjall.timeline_upsert(record, PersistMode::Buffer).unwrap();
    }
    fjall.persist(PersistMode::SyncAll).unwrap();
    timeline_projection::mark_complete(fjall.source_store(), source_id, records.len() as u64);
    let receipt = projection_support::mark_source_projection_complete(&fjall, source_id);
    persistence_source::store::seal_source_generation_with_control(
        fjall.source_store(),
        source_id,
        "fixture",
        &hex::encode(receipt.batch_digest),
        &std::sync::atomic::AtomicBool::new(false),
        |_, _| {},
    )
    .unwrap();
    drop(fjall);
    drop(source_conn);
}

/// Walks the whole result with `next_cursor` and returns the row ids in page
/// order together with the reported total.
fn page_through(
    case: &source_kernel::source_db::ActiveCase,
    event_type: Option<&str>,
    page_size: u32,
) -> (Vec<String>, u64) {
    let mut ids = Vec::new();
    let mut cursor: Option<String> = None;
    let mut pages = 0;
    loop {
        let query = TimelineQuery {
            batch_id: None,
            offset: 0,
            limit: page_size,
            time_start: None,
            time_end: None,
            event_type,
            cursor: cursor.as_deref(),
        };
        let page = case
            .with_write(|connection| {
                query_timeline_filtered_for_case(connection, &case.case_root, &case.meta.id, query)
                    .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))
            })
            .unwrap();
        let total = page.total;
        ids.extend(page.items.into_iter().map(|item| item.id));
        let Some(next) = page.next_cursor else {
            return (ids, total);
        };
        cursor = Some(next);
        pages += 1;
        assert!(
            pages < 4_096,
            "timeline cursor pagination did not terminate"
        );
    }
}

fn assert_complete_in_order(ids: &[String], expected: &[String]) {
    assert_eq!(ids, expected);
    let unique = ids.iter().collect::<std::collections::BTreeSet<_>>();
    assert_eq!(
        unique.len(),
        ids.len(),
        "timeline pages must not repeat rows"
    );
}

#[test]
fn timeline_cursor_rejects_old_versions_and_missing_active_positions() {
    let temporary = tempfile::tempdir().unwrap();
    let case = case_service::create_case(temporary.path(), "cursor validation", None).unwrap();
    let when = Utc.with_ymd_and_hms(2026, 11, 13, 0, 0, 0).unwrap();
    let records = (0..3)
        .map(|id| source_event("source", &format!("e{id}"), when))
        .collect::<Vec<_>>();
    publish_source(&case, "source", &records);
    let first = case
        .with_write(|connection| {
            query_timeline_filtered_for_case(
                connection,
                &case.case_root,
                &case.meta.id,
                TimelineQuery::unfiltered(0, 1),
            )
            .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))
        })
        .unwrap();
    let encoded = first.next_cursor.unwrap();
    let original: serde_json::Value =
        infrastructure::paging::decode_opaque_cursor(&encoded).unwrap();
    for mutation in 0..3 {
        let mut changed = original.clone();
        match mutation {
            0 => changed["version"] = 3.into(),
            1 => changed["sources"][0]["after"] = serde_json::Value::Null,
            _ => changed["caseId"] = "".into(),
        }
        let cursor = infrastructure::paging::encode_opaque_cursor(&changed).unwrap();
        let connection = case.write_session().unwrap();
        let result = query_timeline_filtered_for_case(
            &*connection,
            &case.case_root,
            &case.meta.id,
            TimelineQuery {
                cursor: Some(&cursor),
                ..TimelineQuery::unfiltered(0, 1)
            },
        );
        assert!(matches!(
            result,
            Err(app_services::analysis::TimelineServiceError::InvalidInput(
                _
            ))
        ));
    }
}

#[test]
fn timeline_service_reads_fjall_projection_and_freezes_revision_cursor() {
    let temporary = tempfile::tempdir().unwrap();
    let case = case_service::create_case(temporary.path(), "Fjall timeline", None).unwrap();
    let source = DataSource {
        id: DataSourceId("fjall-source".to_owned()),
        name: "Fjall source".to_owned(),
        kind: DataSourceKind::E01,
        source_path: temporary.path().join("fjall-source.E01"),
        imported_at: Utc::now(),
        provenance: DataSourceProvenance::unknown(),
    };
    case.with_write(|connection| {
        let mut storage =
            persistence_source::control::source_storage(&source.id.0, Some("linux"), None);
        storage.import_state = "ready".to_owned();
        DataSourceRepo::new(connection).insert_with_storage(&case.meta.id, &source, &storage)?;
        query_identity::register(connection, &case.meta.id, &source.id).map(|_| ())
    })
    .unwrap();
    let source_conn = open_source_db(&case.case_root, &source.id).unwrap();
    persistence_source::repositories::DataSourceRepo::new(&source_conn)
        .upsert_source_local_metadata(&case.meta.id, &source)
        .unwrap();

    let fjall = open_source_for_build(&source_conn, &source.id).unwrap();
    let base = Utc.with_ymd_and_hms(2026, 11, 2, 0, 0, 0).unwrap();
    for (id, offset) in [("new", 2), ("old", 1), ("oldest", 0)] {
        fjall
            .timeline_upsert(
                &event(id, base + chrono::Duration::hours(offset)),
                PersistMode::Buffer,
            )
            .unwrap();
    }
    fjall.persist(PersistMode::SyncAll).unwrap();
    let (keyspace, key, marker) =
        persistence_source::runtime::partition_projection_marker(&source.id.0).unwrap();
    let receipt = fjall
        .write_envelope(keyspace, key, &marker, PersistMode::SyncAll)
        .unwrap();
    persistence_source::store::seal_source_generation_with_control(
        fjall.source_store(),
        &source.id.0,
        "fixture",
        &hex::encode(receipt.batch_digest),
        &std::sync::atomic::AtomicBool::new(false),
        |_, _| {},
    )
    .unwrap();
    drop(fjall);
    drop(source_conn);

    let incomplete = case
        .with_write(|connection| {
            query_timeline_filtered_for_case(
                connection,
                &case.case_root,
                &case.meta.id,
                TimelineQuery {
                    batch_id: None,
                    offset: 0,
                    limit: 2,
                    time_start: None,
                    time_end: None,
                    event_type: Some("FILE_CREATED"),
                    cursor: None,
                },
            )
            .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))
        })
        .expect_err("an incomplete source projection must fail closed");
    assert!(incomplete
        .to_string()
        .contains("source details are not ready"));

    let fjall = open_source_read_write(&case.case_root, &source.id.0).unwrap();
    projection_support::mark_source_projection_complete(&fjall, &source.id.0);
    timeline_projection::mark_complete(fjall.source_store(), &source.id.0, 3);
    drop(fjall);
    let source_conn = open_source_db(&case.case_root, &source.id).unwrap();
    let revision_before = persistence_source::repositories::TimelineRepo::new(&source_conn)
        .cursor_revision()
        .unwrap();

    let first = case
        .with_write(|connection| {
            query_timeline_filtered_for_case(
                connection,
                &case.case_root,
                &case.meta.id,
                TimelineQuery {
                    batch_id: None,
                    offset: 0,
                    limit: 2,
                    time_start: None,
                    time_end: None,
                    event_type: Some("FILE_CREATED"),
                    cursor: None,
                },
            )
            .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))
        })
        .unwrap();
    assert_eq!(first.total, 3);
    assert_eq!(
        first
            .items
            .iter()
            .map(|item| item.id.as_str())
            .collect::<Vec<_>>(),
        vec!["ds:fjall-source:new", "ds:fjall-source:old"]
    );
    let cursor = first.next_cursor.expect("remaining Fjall timeline row");

    let fjall = open_source_read_write(&case.case_root, &source.id.0).unwrap();
    fjall
        .timeline_upsert(
            &event("inserted", base + chrono::Duration::hours(3)),
            PersistMode::SyncAll,
        )
        .unwrap();
    drop(fjall);
    let revision_after = persistence_source::repositories::TimelineRepo::new(&source_conn)
        .cursor_revision()
        .unwrap();
    assert_ne!(
        revision_after, revision_before,
        "timeline mutation must advance the cursor revision"
    );

    let stale = case
        .with_write(|connection| {
            query_timeline_filtered_for_case(
                connection,
                &case.case_root,
                &case.meta.id,
                TimelineQuery {
                    batch_id: None,
                    offset: 0,
                    limit: 2,
                    time_start: None,
                    time_end: None,
                    event_type: Some("FILE_CREATED"),
                    cursor: Some(&cursor),
                },
            )
            .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))
        })
        .unwrap_err();
    assert!(stale.to_string().contains("timeline snapshot changed"));
}

#[test]
fn timeline_cursor_pages_concatenate_into_the_full_ordered_projection() {
    let temporary = tempfile::tempdir().unwrap();
    let case = case_service::create_case(temporary.path(), "Fjall multi page", None).unwrap();
    let base = Utc.with_ymd_and_hms(2026, 11, 2, 0, 0, 0).unwrap();
    let first = (0..40)
        .map(|index| {
            source_event(
                "page-source-a",
                &format!("a-{index:03}"),
                base + chrono::Duration::minutes(index * 3),
            )
        })
        .collect::<Vec<_>>();
    let second = (0..40)
        .map(|index| {
            source_event(
                "page-source-b",
                &format!("b-{index:03}"),
                base + chrono::Duration::minutes(index * 3 + 1),
            )
        })
        .collect::<Vec<_>>();
    publish_source(&case, "page-source-a", &first);
    publish_source(&case, "page-source-b", &second);

    for event_type in [None, Some("FILE_CREATED")] {
        let (expected, total) = page_through(&case, event_type, 512);
        assert_eq!(total, 80);
        assert_eq!(expected.len(), 80);
        for page_size in [1u32, 31, 50, 63, 256] {
            let (ids, paged_total) = page_through(&case, event_type, page_size);
            assert_eq!(paged_total, 80, "page size {page_size} reported total");
            assert_eq!(ids.len(), 80, "page size {page_size} missed rows");
            assert_complete_in_order(&ids, &expected);
        }
    }
}

#[test]
fn timeline_cursor_keeps_equal_timestamp_order_across_pages() {
    let temporary = tempfile::tempdir().unwrap();
    let case = case_service::create_case(temporary.path(), "Fjall tie pages", None).unwrap();
    let timestamp = Utc.with_ymd_and_hms(2026, 11, 2, 0, 0, 0).unwrap();
    for source_id in ["tie-source-a", "tie-source-b", "tie-source-c"] {
        let records = (0..12)
            .map(|index| source_event(source_id, &format!("event-{index:02}"), timestamp))
            .collect::<Vec<_>>();
        publish_source(&case, source_id, &records);
    }
    let expected = ["tie-source-a", "tie-source-b", "tie-source-c"]
        .into_iter()
        .flat_map(|source_id| (0..12).map(move |index| format!("ds:{source_id}:event-{index:02}")))
        .collect::<Vec<_>>();
    for (event_type, page_size) in [
        (None, 5u32),
        (None, 7),
        (None, 36),
        (Some("FILE_CREATED"), 7),
        (Some("FILE_CREATED"), 36),
    ] {
        let (ids, total) = page_through(&case, event_type, page_size);
        assert_eq!(total, 36, "page size {page_size} reported total");
        assert_complete_in_order(&ids, &expected);
    }
}

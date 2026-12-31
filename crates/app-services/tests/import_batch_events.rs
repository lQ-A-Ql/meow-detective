use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;

use app_services::analysis::{
    get_timeline_facets_for_case, query_timeline_filtered_for_case, TimelineQuery,
    TimelineServiceError,
};
use app_services::cases as case_service;
use chrono::{Duration, TimeZone, Utc};
use domain::timeline::query::TimelineFacetRequest;
use domain::{CaseId, DataSource, DataSourceId, DataSourceKind, DataSourceProvenance};
use persistence_source::store::{PersistMode, TimelineRecord};
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::{
    ImportBatchMemberRecord, ImportBatchRecord, ImportBatchRepo,
};
use source_reconstruction::import_batch::ImportBatchError;

#[path = "support/fjall_projection.rs"]
mod projection_support;
#[path = "support/query_identity.rs"]
mod query_identity;
#[path = "support/timeline_projection.rs"]
mod timeline_projection;

fn register_set(
    conn: &(impl persistence_sqlite::CaseWriteAccess + ?Sized),
    case_id: &CaseId,
    set: &str,
) {
    ImportBatchRepo::new(conn)
        .insert(&ImportBatchRecord {
            id: set.into(),
            case_id: case_id.0.clone(),
            name: set.into(),
            root_path: "evidence".into(),
            import_state: "ready".into(),
            member_count: 2,
            ready_count: 2,
            failed_count: 0,
            last_error: None,
        })
        .unwrap();
}

fn publish_source(
    case: &source_kernel::source_db::ActiveCase,
    conn: &(impl persistence_sqlite::CaseWriteAccess + ?Sized),
    set: &str,
    index: u32,
    records: &[TimelineRecord],
) {
    let source_id = format!("{set}-{index}");
    let source = DataSource {
        id: DataSourceId(source_id.clone()),
        name: source_id.clone(),
        kind: DataSourceKind::Raw,
        source_path: case.case_root.join(format!("{source_id}.raw")),
        imported_at: Utc::now(),
        provenance: DataSourceProvenance::unknown(),
    };
    let mut storage = persistence_source::control::source_storage(&source_id, Some("linux"), None);
    storage.import_state = "ready".into();
    DataSourceRepo::new(conn)
        .insert_with_storage(&case.meta.id, &source, &storage)
        .unwrap();
    query_identity::register(conn, &case.meta.id, &source.id).unwrap();
    ImportBatchRepo::new(conn)
        .insert_member(&ImportBatchMemberRecord {
            import_set_id: set.into(),
            member_index: index,
            source_path: source.source_path.display().to_string(),
            source_kind: "raw".into(),
            data_source_id: Some(source_id.clone()),
            import_state: "ready".into(),
            last_error: None,
        })
        .unwrap();
    let source_conn =
        persistence_source::SourceWriteSession::open_or_create(&case.case_root, &source.id)
            .unwrap();
    persistence_source::repositories::DataSourceRepo::new(&source_conn)
        .upsert_source_local_metadata(&case.meta.id, &source)
        .unwrap();
    let native =
        persistence_source::runtime::open_source_for_build(&source_conn, &source.id).unwrap();
    native
        .timeline_upsert_batch(records, PersistMode::SyncAll)
        .unwrap();
    timeline_projection::mark_complete(native.source_store(), &source_id, records.len() as u64);
    let receipt = projection_support::mark_source_projection_complete(&native, &source_id);
    persistence_source::store::seal_source_generation_with_control(
        native.source_store(),
        &source_id,
        "events-fixture",
        &hex::encode(receipt.batch_digest),
        &AtomicBool::new(false),
        |_, _| {},
    )
    .unwrap();
}

fn records(set: &str, source: u32, count: usize) -> Vec<TimelineRecord> {
    let start = Utc.with_ymd_and_hms(2026, 11, 27, 0, 0, 0).unwrap();
    (0..count)
        .map(|index| TimelineRecord {
            id: format!("event-{index:05}"),
            data_source_id: format!("{set}-{source}"),
            source_object_id: format!("object-{index}"),
            parent_kind: persistence_source::store::TimelineParentKind::File,
            event_type: "FILE_CREATED".into(),
            timestamp: start - Duration::microseconds(index as i64 * 2 + i64::from(source)),
            title: format!("event {index}"),
            description: "persisted event".into(),
            parser_id: Some("fixture.events".into()),
            parser_version: Some("1".into()),
            confidence: Some(1.0),
            source_attribution: None,
            attrs: BTreeMap::new(),
        })
        .collect()
}

#[test]
fn event_merge_reaches_beyond_two_thousand_records_and_keeps_batch_and_case_ownership() {
    let root = tempfile::tempdir().unwrap();
    let case = case_service::create_case(root.path(), "Event merge", None).unwrap();
    let conn = case.write_session().unwrap();
    register_set(&*conn, &case.meta.id, "set-a");
    register_set(&*conn, &case.meta.id, "set-ab");
    let mut expected = Vec::new();
    for index in 0..2 {
        let events = records("set-a", index, 2300);
        expected.extend(events.clone());
        publish_source(&case, &*conn, "set-a", index, &events);
        publish_source(&case, &*conn, "set-ab", index, &records("set-ab", index, 3));
    }
    expected.sort_by(|left, right| {
        right
            .timestamp
            .cmp(&left.timestamp)
            .then_with(|| left.id.cmp(&right.id))
            .then_with(|| left.data_source_id.cmp(&right.data_source_id))
    });
    let query = |id: &CaseId, batch_id: Option<&str>, offset, limit, cursor: Option<&str>| {
        query_timeline_filtered_for_case(
            &*conn,
            &case.case_root,
            id,
            TimelineQuery {
                batch_id,
                cursor,
                ..TimelineQuery::unfiltered(offset, limit)
            },
        )
    };
    let id = &case.meta.id;
    for (offset, limit) in [(0, 7), (2001, 201), (4200, 300), (4595, 10), (4600, 8)] {
        let actual = query(id, Some("set-a"), offset, limit, None).unwrap();
        assert_eq!(actual.total, 4600);
        let expected = expected
            .iter()
            .skip(offset as usize)
            .take(limit as usize)
            .map(|record| {
                persistence_source::control::encode_source_scoped_id(
                    &DataSourceId(record.data_source_id.clone()),
                    &record.id,
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(
            actual
                .items
                .iter()
                .map(|record| record.id.clone())
                .collect::<Vec<_>>(),
            expected
        );
    }
    assert_eq!(query(id, None, 0, 10, None).unwrap().total, 4606);
    let page = query(id, Some("set-ab"), 0, 2, None).unwrap();
    assert_eq!(page.total, 6);
    assert!(page.items.iter().all(|event| event.evidence_ref.is_some()));
    let cursor = page.next_cursor.as_deref().unwrap();
    assert_eq!(
        query(id, Some("set-ab"), 0, 5, Some(cursor))
            .unwrap()
            .items
            .len(),
        4
    );
    assert!(query(id, Some("set-a"), 0, 2, Some(cursor)).is_err());
    assert!(query(id, None, 0, 2, Some(cursor)).is_err());
    assert!(matches!(
        query(&CaseId("other-case".into()), Some("set-a"), 0, 10, None),
        Err(TimelineServiceError::Batch(ImportBatchError::InvalidBatch))
    ));
    let facets = || {
        get_timeline_facets_for_case(
            &*conn,
            &case.case_root,
            id,
            &TimelineFacetRequest {
                batch_id: Some("set-a".into()),
                ..TimelineFacetRequest::unfiltered(60)
            },
        )
    };
    let totals = facets().unwrap();
    assert_eq!(totals.total_events, 4600);
    assert_eq!(totals.data_sources.len(), 2);
    assert!(totals
        .data_sources
        .iter()
        .all(|row| matches!(row.value.as_str(), "set-a-0" | "set-a-1")));
    DataSourceRepo::new(&*conn)
        .update_import_state(
            &DataSourceId("set-a-0".into()),
            "failed",
            Some("injected source failure"),
        )
        .unwrap();
    assert!(matches!(
        query(id, Some("set-a"), 0, 10, None),
        Err(TimelineServiceError::Batch(ImportBatchError::Incomplete))
    ));
    assert!(facets().is_err());
    DataSourceRepo::new(&*conn)
        .update_import_state(&DataSourceId("set-a-0".into()), "ready", None)
        .unwrap();
    persistence_sqlite::test_fixtures::fail_import_set_member(&*conn, "set-a", 1).unwrap();
    assert!(matches!(
        query(id, Some("set-a"), 0, 10, None),
        Err(TimelineServiceError::Batch(ImportBatchError::Incomplete))
    ));
    assert!(facets().is_err());
}

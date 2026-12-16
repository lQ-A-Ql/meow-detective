use app_services::{case_service, timeline_service};
use chrono::{TimeZone, Utc};
use domain::{CaseId, DataSource, DataSourceId, DataSourceKind, DataSourceProvenance};
use persistence_source::repositories::timeline_repo::TimelineRepo;
use persistence_source::SourceWriteAccess;
use persistence_sqlite::repositories::datasource_repo::DataSourceRepo;
use persistence_sqlite::CaseWriteAccess;
use std::path::Path;
use timeline_service::{TimelineQuery, TimelineServiceError};

#[path = "support/query_identity.rs"]
mod query_identity;
#[path = "support/query_identity_change.rs"]
mod query_identity_change;
#[path = "support/timeline_projection.rs"]
mod timeline_projection;

fn register_source(
    conn: &(impl CaseWriteAccess + ?Sized),
    root: &Path,
    case: &CaseId,
    id: &str,
) -> persistence_source::SourceWriteSession {
    let source = DataSource {
        id: DataSourceId(id.into()),
        name: id.into(),
        kind: DataSourceKind::Raw,
        source_path: root.join(format!("{id}.raw")),
        imported_at: Utc::now(),
        provenance: DataSourceProvenance::unknown(),
    };
    let mut storage = persistence_source::control::source_storage(id, Some("windows"), None);
    storage.import_state = "ready".into();
    DataSourceRepo::new(conn)
        .insert_with_storage(case, &source, &storage)
        .unwrap();
    query_identity::register(conn, case, &source.id).unwrap();
    let database =
        persistence_source::SourceWriteSession::open_or_create(root, &source.id).unwrap();
    persistence_source::repositories::datasource_repo::DataSourceRepo::new(&database)
        .upsert_source_local_metadata(case, &source)
        .unwrap();
    database
}

fn event(id: String) -> domain::TimelineEvent {
    domain::TimelineEvent {
        id: domain::TimelineEventId(id.clone()),
        source_object_id: "file".into(),
        event_type: "FILE_MODIFIED".into(),
        timestamp: Utc.with_ymd_and_hms(2026, 10, 18, 0, 0, 0).unwrap(),
        title: id,
        description: String::new(),
        parser_id: Some("test.cursor".into()),
        parser_version: Some("1".into()),
        confidence: Some(1.0),
        source_attribution: None,
        attrs: Default::default(),
    }
}

#[test]
fn timeline_cursor_rejects_changed_source_revision_and_equal_revision_generation_replacement() {
    for replace_generation in [false, true] {
        let workspace = tempfile::tempdir().unwrap();
        let case = case_service::create_case(workspace.path(), "timeline-reference", None).unwrap();
        case.with_write(|connection| {
            let source = domain::DataSourceId("source".into());
            let database = register_source(connection, &case.case_root, &case.meta.id, &source.0);
            TimelineRepo::new(&database).insert_batch_with_case(
                &[event("first".into()), event("second".into())],
                &case.meta.id.0,
            )?;
            publish_source(&database, &source.0);
            let before = timeline_service::query_timeline_for_case(
                connection,
                &case.case_root,
                &case.meta.id,
                0,
                1,
            )
            .unwrap();
            let count = TimelineRepo::new(&database).count()?;
            if replace_generation {
                query_identity_change::clone_generation(
                    &database,
                    &source,
                    "source.fjall.build.replacement",
                )?;
            } else {
                query_identity_change::advance(connection, &case.meta.id, &source)?;
            }
            assert_eq!(TimelineRepo::new(&database).count()?, count);
            let mut request = TimelineQuery::unfiltered(0, 1);
            request.cursor = before.next_cursor.as_deref();
            let error = timeline_service::query_timeline_filtered_for_case(
                connection,
                &case.case_root,
                &case.meta.id,
                request,
            )
            .unwrap_err();
            assert!(error.to_string().contains("generation changed"));
            let after = timeline_service::query_timeline_for_case(
                connection,
                &case.case_root,
                &case.meta.id,
                0,
                1,
            )
            .unwrap();
            assert_eq!(before.total, after.total);
            assert_eq!(before.items[0].id, after.items[0].id);
            assert_ne!(before.items[0].evidence_ref, after.items[0].evidence_ref);
            let stale = timeline_service::get_timeline_event_by_id_for_case(
                connection,
                &case.case_root,
                &case.meta.id,
                before.items[0].evidence_ref.as_ref().unwrap(),
            )
            .unwrap_err();
            assert_eq!(
                transport::CommandError::from_typed_service_error(stale).code,
                "EVIDENCE_BINDING_CHANGED"
            );
            let current = timeline_service::get_timeline_event_by_id_for_case(
                connection,
                &case.case_root,
                &case.meta.id,
                after.items[0].evidence_ref.as_ref().unwrap(),
            )
            .unwrap()
            .unwrap();
            assert_eq!(current.evidence_ref, after.items[0].evidence_ref);
            assert_eq!(
                before.items[0].origin.as_ref().unwrap().record_revision,
                after.items[0].origin.as_ref().unwrap().record_revision
            );
            Ok::<_, persistence_sqlite::DbError>(())
        })
        .unwrap();
    }
}

#[test]
fn equal_timestamp_pages_cross_lookahead_boundaries() {
    let temp = tempfile::tempdir().unwrap();
    let active = case_service::create_case(temp.path(), "cursor-ties", None).unwrap();
    active
        .with_write(|conn| {
            for id in ["c", "a", "b"] {
                let db = register_source(conn, &active.case_root, &active.meta.id, id);
                let events = (0..80)
                    .rev()
                    .map(|n| event(format!("event-{n:03}")))
                    .collect::<Vec<_>>();
                TimelineRepo::new(&db).insert_batch_with_case(&events, &active.meta.id.0)?;
                publish_source(&db, id);
            }
            let mut cursor = None;
            let mut ids = Vec::new();
            for page in 0..240 {
                let mut query = TimelineQuery::unfiltered(0, [1, 31, 63, 7][page % 4]);
                query.cursor = cursor.as_deref();
                let result = timeline_service::query_timeline_filtered_for_case(
                    conn,
                    &active.case_root,
                    &active.meta.id,
                    query,
                )
                .unwrap();
                assert_eq!(result.total, 240);
                ids.extend(result.items.into_iter().map(|row| row.id));
                cursor = result.next_cursor;
                if cursor.is_none() {
                    break;
                }
            }
            let expected = ["a", "b", "c"]
                .into_iter()
                .flat_map(|id| (0..80).map(move |n| format!("ds:{id}:event-{n:03}")))
                .collect::<Vec<_>>();
            assert_eq!(ids, expected);
            assert!(cursor.is_none());
            Ok::<_, persistence_sqlite::DbError>(())
        })
        .unwrap();
}

#[test]
fn source_retirement_invalidates_existing_cursor_with_a_validation_error() {
    let temp = tempfile::tempdir().unwrap();
    let active = case_service::create_case(temp.path(), "cursor-retired-source", None).unwrap();
    active.with_write(|conn| {
        for id in ["a", "b"] {
            let db = register_source(conn, &active.case_root, &active.meta.id, id);
            TimelineRepo::new(&db).insert_batch_with_case(
                &[event("first".into()), event("last".into())], &active.meta.id.0,
            )?;
            publish_source(&db, id);
        }
        let first = timeline_service::query_timeline_for_case(
            conn, &active.case_root, &active.meta.id, 0, 1,
        ).unwrap();
        let cursor = first.next_cursor.unwrap();
        DataSourceRepo::new(conn).update_import_state(&DataSourceId("b".into()), "failed", None)?;
        let mut query = TimelineQuery::unfiltered(0, 20);
        query.cursor = Some(&cursor);
        let error = timeline_service::query_timeline_filtered_for_case(
            conn, &active.case_root, &active.meta.id, query,
        ).unwrap_err();
        assert!(matches!(error, TimelineServiceError::InvalidInput(ref message) if message.contains("data source set changed")));
        let fresh = timeline_service::query_timeline_for_case(
            conn, &active.case_root, &active.meta.id, 0, 20,
        ).unwrap();
        assert_eq!(fresh.total, 2);
        assert!(fresh.items.iter().all(|row| row.id.starts_with("ds:a:")));
        Ok::<_, persistence_sqlite::DbError>(())
    }).unwrap();
}

#[test]
fn insertion_at_any_timestamp_invalidates_cursor() {
    for inserted_day in [5, 25, 30, 31] {
        let temp = tempfile::tempdir().unwrap();
        let active = case_service::create_case(temp.path(), "cursor-insert", None).unwrap();
        active
            .with_write(|conn| {
                let db = register_source(conn, &active.case_root, &active.meta.id, "a");
                let events = [30, 20, 10].map(|day| {
                    let mut record = event(format!("event-{day}"));
                    record.timestamp = Utc.with_ymd_and_hms(2026, 10, day, 0, 0, 0).unwrap();
                    record
                });
                TimelineRepo::new(&db).insert_batch_with_case(&events, &active.meta.id.0)?;
                publish_source(&db, "a");
                let first = timeline_service::query_timeline_for_case(
                    conn, &active.case_root, &active.meta.id, 0, 1,
                )
                .unwrap();
                assert_eq!(first.total, 3);
                let mut inserted = event(format!("inserted-{inserted_day}"));
                inserted.timestamp = Utc
                    .with_ymd_and_hms(2026, 10, inserted_day, 0, 0, 0)
                    .unwrap();
                TimelineRepo::new(&db).insert_batch_with_case(&[inserted], &active.meta.id.0)?;
                let mut query = TimelineQuery::unfiltered(0, 2);
                query.cursor = first.next_cursor.as_deref();
                let error = timeline_service::query_timeline_filtered_for_case(
                    conn, &active.case_root, &active.meta.id, query,
                )
                .unwrap_err();
                assert!(matches!(error, TimelineServiceError::InvalidInput(ref message) if message.contains("snapshot changed")));
                let fresh = timeline_service::query_timeline_for_case(
                    conn, &active.case_root, &active.meta.id, 0, 20,
                )
                .unwrap();
                assert_eq!(fresh.total, 4);
                assert_eq!(fresh.items.len(), 4);
                Ok::<_, persistence_sqlite::DbError>(())
            })
            .unwrap();
    }
}

fn publish_source(conn: &(impl SourceWriteAccess + ?Sized), source_id: &str) {
    let store = persistence_source::runtime::open_store_for_write(conn)
        .unwrap()
        .unwrap();
    timeline_projection::mark_complete(&store, source_id, TimelineRepo::new(conn).count().unwrap());
    persistence_source::store::replace_source_generation(
        &store,
        source_id,
        "fixture",
        &"a".repeat(64),
    )
    .unwrap();
    let key = persistence_source::store::test_fixtures::encode_key(
        "projection",
        &[persistence_source::store::test_fixtures::KeyPart::Text(
            source_id.to_string(),
        )],
    )
    .unwrap();
    let marker = persistence_source::store::test_fixtures::VersionedEnvelope::new(
        "source_projection_complete",
        1,
        format!("projection:{source_id}"),
        source_id,
        1,
        source_id.as_bytes().to_vec(),
    );
    store
        .write_envelope(
            persistence_source::store::test_fixtures::KeyspaceName::Meta,
            key,
            &marker,
            persistence_source::store::PersistMode::SyncAll,
        )
        .unwrap();
}

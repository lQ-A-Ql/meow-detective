use app_services::analysis::get_timeline_event_by_id_for_case;
use app_services::analysis::get_timeline_facets_for_case;
use app_services::analysis::query_timeline;
use app_services::analysis::query_timeline_filtered_for_case;
use app_services::analysis::query_timeline_for_case;
use app_services::analysis::TimelineQuery;
use app_services::analysis::TimelineServiceError;
use chrono::{TimeZone, Utc};
use domain::{
    DataSource, DataSourceId, DataSourceKind, DataSourceProvenance, EntryType, FileEntry,
    FileEntryId,
};
use persistence_source::repositories::FileRepo;
use persistence_source::repositories::TimelineRepo;
use persistence_sqlite::repositories::DataSourceRepo;
use structure_runtime::runs::materialize_file_activity;
#[path = "support/query_identity.rs"]
mod query_identity;
#[path = "support/source_generation.rs"]
mod source_generation;

fn timeline_database() -> (tempfile::TempDir, persistence_source::SourceWriteSession) {
    let root = tempfile::TempDir::new().unwrap();
    let source = DataSource {
        id: DataSourceId("ds-1".to_string()),
        name: "source".to_string(),
        kind: DataSourceKind::LogicalDirectory,
        source_path: root.path().join("evidence"),
        imported_at: Utc::now(),
        provenance: DataSourceProvenance::unknown(),
    };
    let db_path = root.path().join("sources/ds-1/source.db");
    std::fs::create_dir_all(db_path.parent().unwrap()).unwrap();
    let conn =
        persistence_source::SourceWriteSession::open_at_path(&db_path, &source.id.0).unwrap();
    persistence_source::repositories::DataSourceRepo::new(&conn)
        .upsert_source_local_metadata(&domain::CaseId("case-1".to_string()), &source)
        .unwrap();
    (root, conn)
}

fn in_memory_case_db_with_source() -> persistence_sqlite::CaseWriteSession {
    let conn = persistence_sqlite::CaseWriteSession::open_in_memory().unwrap();
    conn.run_migrations().unwrap();
    let case_id = domain::CaseId("case-1".to_string());
    let case = domain::CaseMeta {
        id: case_id.clone(),
        name: "case".to_string(),
        number: None,
        examiner: None,
        notes: None,
        created_at: Utc::now(),
        updated_at: Utc::now(),
    };
    persistence_sqlite::repositories::CaseRepo::new(&conn)
        .create(&case)
        .unwrap();
    let source = domain::DataSource {
        id: DataSourceId("ds-1".to_string()),
        name: "source".to_string(),
        kind: domain::DataSourceKind::LogicalDirectory,
        source_path: std::path::PathBuf::from("D:/source"),
        imported_at: Utc::now(),
        provenance: domain::DataSourceProvenance::unknown(),
    };
    persistence_sqlite::repositories::DataSourceRepo::new(&conn)
        .insert_with_storage(
            &case_id,
            &source,
            &persistence_source::control::source_storage(&source.id.0, None, None),
        )
        .unwrap();
    persistence_sqlite::test_fixtures::mark_timeline_sources_ready_linux(&conn).unwrap();
    query_identity::register(&conn, &case_id, &source.id).unwrap();
    conn
}

fn make_file(name: &str, path: &str, created: bool, modified: bool) -> FileEntry {
    FileEntry {
        id: FileEntryId(uuid::Uuid::new_v4().to_string()),
        parent_id: None,
        data_source_id: DataSourceId("ds-1".to_string()),
        path: path.to_string(),
        name: name.to_string(),
        entry_type: EntryType::File,
        size: Some(1024),
        ext: Some("txt".to_string()),
        deleted: false,
        hidden: false,
        system: false,
        encrypted: false,
        read_only: false,
        archive: false,
        unix_mode: None,
        created_at: created.then(|| Utc.with_ymd_and_hms(2024, 6, 15, 10, 0, 0).unwrap()),
        modified_at: modified.then(|| Utc.with_ymd_and_hms(2024, 6, 15, 12, 0, 0).unwrap()),
        accessed_at: Some(Utc.with_ymd_and_hms(2024, 6, 15, 14, 0, 0).unwrap()),
        changed_at: None,
        hash_sha256: None,
    }
}

fn register_ready_source(
    case_conn: &(impl persistence_sqlite::CaseWriteAccess + ?Sized),
    case_root: &std::path::Path,
    case_id: &domain::CaseId,
    source_id: &str,
) -> persistence_sqlite::DbResult<persistence_source::SourceWriteSession> {
    let source = DataSource {
        id: DataSourceId(source_id.to_string()),
        name: source_id.to_string(),
        kind: DataSourceKind::E01,
        source_path: case_root.join(format!("{source_id}.E01")),
        imported_at: Utc::now(),
        provenance: DataSourceProvenance::unknown(),
    };
    let mut storage = persistence_source::control::source_storage(source_id, Some("linux"), None);
    storage.import_state = "ready".to_string();
    DataSourceRepo::new(case_conn).insert_with_storage(case_id, &source, &storage)?;
    query_identity::register(case_conn, case_id, &source.id)?;
    let source_conn =
        persistence_source::SourceWriteSession::open_or_create(case_root, &source.id)?;
    persistence_source::repositories::DataSourceRepo::new(&source_conn)
        .upsert_source_local_metadata(case_id, &source)?;
    mark_source_projection_complete(&source_conn, source_id)?;
    Ok(source_conn)
}

fn mark_source_projection_complete(
    connection: &(impl persistence_source::SourceWriteAccess + ?Sized),
    source_id: &str,
) -> persistence_sqlite::DbResult<()> {
    let source =
        persistence_source::runtime::open_store_for_write(connection)?.ok_or_else(|| {
            persistence_sqlite::DbError::System("source fixture has no builder".into())
        })?;
    let (timeline_key, timeline_marker) =
        persistence_source::test_fixtures::timeline_projection_marker_envelope(
            source_id,
            &persistence_source::store::TimelineProjectionStatePayload::new(
                persistence_source::store::TimelineProjectionState::Complete,
                "test-timeline",
                0,
                0,
                0,
                None,
            ),
        )
        .unwrap();
    source
        .write_envelope(
            persistence_source::test_fixtures::KeyspaceName::Meta,
            timeline_key,
            &timeline_marker,
            persistence_source::store::PersistMode::SyncAll,
        )
        .unwrap();
    let key = persistence_source::test_fixtures::encode_key(
        "projection",
        &[persistence_source::test_fixtures::KeyPart::Text(
            source_id.to_string(),
        )],
    )
    .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
    let marker = persistence_source::test_fixtures::VersionedEnvelope::new(
        "source_projection_complete",
        1,
        format!("projection:{source_id}"),
        source_id,
        1,
        source_id.as_bytes().to_vec(),
    );
    let receipt = source
        .write_envelope(
            persistence_source::test_fixtures::KeyspaceName::Meta,
            key,
            &marker,
            persistence_source::store::PersistMode::SyncAll,
        )
        .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
    persistence_source::store::seal_source_generation_with_control(
        &source,
        source_id,
        "timeline-service-fixture",
        &hex::encode(receipt.batch_digest),
        &std::sync::atomic::AtomicBool::new(false),
        |_, _| {},
    )
    .map(|_| ())
    .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))
}

fn timeline_event(id: &str, timestamp: chrono::DateTime<Utc>) -> domain::TimelineEvent {
    domain::TimelineEvent {
        id: domain::TimelineEventId(id.to_string()),
        source_object_id: format!("file-{id}"),
        event_type: "FILE_CREATED".to_string(),
        timestamp,
        title: id.to_string(),
        description: id.to_string(),
        parser_id: Some("test.timeline".to_string()),
        parser_version: None,
        confidence: Some(1.0),
        source_attribution: None,
        attrs: Default::default(),
    }
}

#[test]
fn timeline_file_activity_projection_inserts_expected_events_and_handles_empty_input() {
    let (_root, mut conn) = timeline_database();
    let files = vec![
        make_file("a.txt", "/a.txt", true, true),
        make_file("b.txt", "/b.txt", true, false),
    ];
    FileRepo::new(&conn).insert_batch(&files).unwrap();
    source_generation::seal(&conn, &DataSourceId("ds-1".into()));
    assert_eq!(
        materialize_file_activity(
            &mut conn,
            domain::DataSourcePlatform::Unknown,
            &std::sync::atomic::AtomicBool::new(false)
        )
        .unwrap()
        .inserted_count,
        5
    );
    assert_eq!(TimelineRepo::new(&conn).count().unwrap(), 5);
    let mut event_types = TimelineRepo::new(&conn)
        .query_filtered(0, 100, None, None, None)
        .unwrap()
        .into_iter()
        .map(|event| event.event_type)
        .collect::<Vec<_>>();
    event_types.sort();
    assert_eq!(
        event_types,
        vec![
            "FILE_ACCESSED",
            "FILE_ACCESSED",
            "FILE_CREATED",
            "FILE_CREATED",
            "FILE_MODIFIED",
        ]
    );
    assert!(
        materialize_file_activity(
            &mut conn,
            domain::DataSourcePlatform::Unknown,
            &std::sync::atomic::AtomicBool::new(false)
        )
        .unwrap()
        .already_projected
    );
    let (_empty_root, mut empty) = timeline_database();
    persistence_source::runtime::open_store_for_write(&empty)
        .unwrap()
        .unwrap();
    source_generation::seal(&empty, &DataSourceId("ds-1".into()));
    assert_eq!(
        materialize_file_activity(
            &mut empty,
            domain::DataSourcePlatform::Unknown,
            &std::sync::atomic::AtomicBool::new(false)
        )
        .unwrap()
        .inserted_count,
        0
    );
}

#[test]
fn timeline_source_database_query_wraps_event_and_source_object_ids() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::create_dir_all(tmp.path().join("artifacts/objects")).unwrap();
    let case_conn = in_memory_case_db_with_source();
    let source_id = DataSourceId("ds-1".to_string());
    let source_conn =
        persistence_source::SourceWriteSession::open_or_create(tmp.path(), &source_id).unwrap();
    let event = domain::TimelineEvent {
        id: domain::TimelineEventId("event-1".to_string()),
        source_object_id: "file-1".to_string(),
        event_type: "FILE_CREATED".to_string(),
        timestamp: Utc.with_ymd_and_hms(2026, 1, 1, 12, 0, 0).unwrap(),
        title: "created".to_string(),
        description: "created file".to_string(),
        parser_id: Some("test.parser".to_string()),
        parser_version: None,
        confidence: Some(1.0),
        source_attribution: None,
        attrs: Default::default(),
    };
    TimelineRepo::new(&source_conn)
        .insert_batch_with_case(&[event], "case-1")
        .unwrap();
    mark_source_projection_complete(&source_conn, "ds-1").unwrap();

    let case_id = domain::CaseId("case-1".to_string());
    let page = query_timeline_for_case(&case_conn, tmp.path(), &case_id, 0, 10).unwrap();
    assert_eq!(page.total, 1);
    assert_eq!(page.items[0].id, "ds:ds-1:event-1");
    assert_eq!(page.items[0].source_object_id, "ds:ds-1:file-1");

    let event = get_timeline_event_by_id_for_case(
        &case_conn,
        tmp.path(),
        &case_id,
        page.items[0].evidence_ref.as_ref().unwrap(),
    )
    .unwrap()
    .unwrap();
    assert_eq!(event.event_type, "FILE_CREATED");
}

#[test]
fn timeline_facets_aggregate_ready_source_databases_with_epoch_filters() {
    let temp = tempfile::TempDir::new().unwrap();
    let active =
        app_services::cases::create_case(temp.path(), "timeline-facets", Some("tester")).unwrap();
    active
        .with_write(|case_conn| {
            let source_a =
                register_ready_source(case_conn, &active.case_root, &active.meta.id, "source-a")?;
            let source_b =
                register_ready_source(case_conn, &active.case_root, &active.meta.id, "source-b")?;
            let first = Utc.with_ymd_and_hms(2026, 2, 3, 4, 5, 6).unwrap();
            let second = first + chrono::Duration::hours(2);
            TimelineRepo::new(&source_a).insert_batch_with_case(
                &[timeline_event("a-1", first), timeline_event("a-2", second)],
                &active.meta.id.0,
            )?;
            let mut other = timeline_event("b-1", first + chrono::Duration::hours(1));
            other.event_type = "REGISTRY_HIVE_LAST_WRITE".to_string();
            TimelineRepo::new(&source_b).insert_batch_with_case(&[other], &active.meta.id.0)?;
            drop(source_a);
            drop(source_b);

            let facets = get_timeline_facets_for_case(
                case_conn,
                &active.case_root,
                &active.meta.id,
                &domain::timeline::query::TimelineFacetRequest::unfiltered(20),
            )
            .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
            assert_eq!(facets.total_events, 3);
            assert_eq!(
                facets.start_ts.as_deref(),
                Some("2026-02-03T04:05:06+00:00")
            );
            assert_eq!(facets.end_ts.as_deref(), Some("2026-02-03T06:05:06+00:00"));
            assert_eq!(facets.data_sources.len(), 2);
            assert_eq!(facets.event_types.len(), 2);
            assert_eq!(
                facets
                    .histogram
                    .iter()
                    .map(|bucket| bucket.count)
                    .sum::<u64>(),
                3
            );
            for adjacent in facets.histogram.windows(2) {
                let previous_end = chrono::DateTime::parse_from_rfc3339(&adjacent[0].end_ts)
                    .unwrap()
                    .timestamp();
                let next_start = chrono::DateTime::parse_from_rfc3339(&adjacent[1].start_ts)
                    .unwrap()
                    .timestamp();
                assert_eq!(previous_end + 1, next_start);
            }

            let filtered = get_timeline_facets_for_case(
                case_conn,
                &active.case_root,
                &active.meta.id,
                &domain::timeline::query::TimelineFacetRequest {
                    time_start: Some("2026-02-03T05:00:00Z".into()),
                    event_type: Some("FILE_CREATED".into()),
                    ..domain::timeline::query::TimelineFacetRequest::unfiltered(20)
                },
            )
            .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
            assert_eq!(filtered.total_events, 1);
            assert_eq!(filtered.data_sources[0].value, "source-a");
            assert_eq!(
                filtered
                    .event_types
                    .iter()
                    .map(|facet| facet.value.as_str())
                    .collect::<Vec<_>>(),
                vec!["FILE_CREATED", "REGISTRY_HIVE_LAST_WRITE"]
            );
            Ok::<_, persistence_sqlite::DbError>(())
        })
        .unwrap();
}

#[test]
fn timeline_facets_limit_buckets_to_short_epoch_ranges() {
    let temp = tempfile::TempDir::new().unwrap();
    let active =
        app_services::cases::create_case(temp.path(), "timeline-short-facets", Some("tester"))
            .unwrap();
    active
        .with_write(|case_conn| {
            let source =
                register_ready_source(case_conn, &active.case_root, &active.meta.id, "source-a")?;
            let first = Utc.with_ymd_and_hms(2026, 2, 3, 4, 5, 6).unwrap();
            TimelineRepo::new(&source).insert_batch_with_case(
                &[
                    timeline_event("a-1", first),
                    timeline_event("a-2", first + chrono::Duration::seconds(1)),
                ],
                &active.meta.id.0,
            )?;
            drop(source);

            let facets = get_timeline_facets_for_case(
                case_conn,
                &active.case_root,
                &active.meta.id,
                &domain::timeline::query::TimelineFacetRequest::unfiltered(20),
            )
            .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;

            assert_eq!(facets.histogram.len(), 2);
            assert_eq!(
                facets
                    .histogram
                    .iter()
                    .map(|bucket| bucket.count)
                    .sum::<u64>(),
                2
            );
            assert_eq!(facets.histogram[0].start_ts, facets.histogram[0].end_ts);
            assert_eq!(facets.histogram[1].start_ts, facets.histogram[1].end_ts);
            assert_ne!(facets.histogram[0].start_ts, facets.histogram[1].start_ts);
            Ok::<_, persistence_sqlite::DbError>(())
        })
        .unwrap();
}

#[test]
fn timeline_source_database_query_rejects_a_file_reference_before_opening_storage() {
    let tmp = tempfile::TempDir::new().unwrap();
    let case_conn = in_memory_case_db_with_source();
    let error = get_timeline_event_by_id_for_case(
        &case_conn,
        tmp.path(),
        &domain::CaseId("case-1".to_string()),
        &domain::evidence_lineage::EvidenceRef::file(
            domain::evidence_lineage::GenerationRef::new(
                domain::structure::SourceRevisionRef {
                    case_id: "case-1".into(),
                    source_id: "ds-1".into(),
                    revision: 1,
                },
                "generation",
            )
            .unwrap(),
            domain::FileEntryId("file-1".into()),
        )
        .unwrap(),
    )
    .unwrap_err();
    assert!(matches!(error, TimelineServiceError::InvalidInput(_)));
    assert!(error
        .to_string()
        .contains("eventRef must identify a timeline event"));
}

#[test]
fn timeline_case_pagination_is_stable_across_source_identity_ties() {
    let temp = tempfile::TempDir::new().unwrap();
    let active =
        app_services::cases::create_case(temp.path(), "timeline-order", Some("tester")).unwrap();
    active
        .with_write(|case_conn| {
            let source_b =
                register_ready_source(case_conn, &active.case_root, &active.meta.id, "source-b")?;
            let source_a =
                register_ready_source(case_conn, &active.case_root, &active.meta.id, "source-a")?;
            let timestamp = Utc.with_ymd_and_hms(2026, 2, 3, 4, 5, 6).unwrap();
            TimelineRepo::new(&source_b).insert_batch_with_case(
                &[timeline_event("event-0", timestamp)],
                &active.meta.id.0,
            )?;
            TimelineRepo::new(&source_a).insert_batch_with_case(
                &[
                    timeline_event("event-2", timestamp),
                    timeline_event("event-1", timestamp),
                ],
                &active.meta.id.0,
            )?;

            let page = query_timeline_for_case(case_conn, &active.case_root, &active.meta.id, 1, 1)
                .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
            assert_eq!(page.total, 3);
            assert_eq!(page.items.len(), 1);
            assert_eq!(page.items[0].id, "ds:source-a:event-2");
            assert_eq!(page.items[0].source_object_id, "ds:source-a:file-event-2");
            Ok::<_, persistence_sqlite::DbError>(())
        })
        .unwrap();
}

#[test]
fn timeline_cursor_keeps_snapshot_order_and_rejects_later_source_writes() {
    let temp = tempfile::TempDir::new().unwrap();
    let active =
        app_services::cases::create_case(temp.path(), "timeline-cursor", Some("tester")).unwrap();
    active
        .with_write(|case_conn| {
            let source_a =
                register_ready_source(case_conn, &active.case_root, &active.meta.id, "source-a")?;
            let source_b =
                register_ready_source(case_conn, &active.case_root, &active.meta.id, "source-b")?;
            let timestamp = Utc.with_ymd_and_hms(2026, 2, 3, 4, 5, 6).unwrap();
            TimelineRepo::new(&source_a).insert_batch_with_case(
                &[
                    timeline_event("same-a", timestamp),
                    timeline_event("same-b", timestamp),
                    timeline_event("old", timestamp - chrono::Duration::days(1)),
                ],
                &active.meta.id.0,
            )?;
            TimelineRepo::new(&source_b).insert_batch_with_case(
                &[timeline_event("same-a", timestamp)],
                &active.meta.id.0,
            )?;
            drop(source_a);
            drop(source_b);

            let first = query_timeline_filtered_for_case(
                case_conn,
                &active.case_root,
                &active.meta.id,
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
            .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
            assert_eq!(first.total, 4);
            assert_eq!(
                first
                    .items
                    .iter()
                    .map(|event| event.id.as_str())
                    .collect::<Vec<_>>(),
                vec!["ds:source-a:same-a", "ds:source-a:same-b"]
            );
            let cursor = first
                .next_cursor
                .expect("cursor for remaining snapshot rows");

            let second = query_timeline_filtered_for_case(
                case_conn,
                &active.case_root,
                &active.meta.id,
                TimelineQuery {
                    batch_id: None,
                    offset: 0,
                    limit: 10,
                    time_start: None,
                    time_end: None,
                    event_type: Some("FILE_CREATED"),
                    cursor: Some(&cursor),
                },
            )
            .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
            assert_eq!(second.total, 4);
            assert_eq!(
                second
                    .items
                    .iter()
                    .map(|event| event.id.as_str())
                    .collect::<Vec<_>>(),
                vec!["ds:source-b:same-a", "ds:source-a:old"]
            );
            assert!(second.next_cursor.is_none());

            let source_b = persistence_source::SourceWriteSession::open_or_create(
                &active.case_root,
                &DataSourceId("source-b".to_string()),
            )?;
            TimelineRepo::new(&source_b).insert_batch_with_case(
                &[timeline_event(
                    "inserted-later",
                    timestamp + chrono::Duration::days(1),
                )],
                &active.meta.id.0,
            )?;
            drop(source_b);
            let changed = query_timeline_filtered_for_case(
                case_conn,
                &active.case_root,
                &active.meta.id,
                TimelineQuery {
                    batch_id: None,
                    offset: 0,
                    limit: 10,
                    time_start: None,
                    time_end: None,
                    event_type: Some("FILE_CREATED"),
                    cursor: Some(&cursor),
                },
            )
            .unwrap_err();
            assert!(matches!(changed, TimelineServiceError::InvalidInput(_)));
            let refreshed = query_timeline_filtered_for_case(
                case_conn,
                &active.case_root,
                &active.meta.id,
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
            .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
            assert_eq!(refreshed.total, 5);
            assert_eq!(refreshed.items[0].id, "ds:source-b:inserted-later");
            let cursor = refreshed.next_cursor.unwrap();

            let wrong_filter = query_timeline_filtered_for_case(
                case_conn,
                &active.case_root,
                &active.meta.id,
                TimelineQuery {
                    batch_id: None,
                    offset: 0,
                    limit: 10,
                    time_start: None,
                    time_end: None,
                    event_type: Some("FILE_MODIFIED"),
                    cursor: Some(&cursor),
                },
            )
            .unwrap_err();
            assert!(matches!(
                wrong_filter,
                TimelineServiceError::InvalidInput(_)
            ));

            let mut tampered = cursor.clone().into_bytes();
            let payload_index = tampered.iter().position(|byte| *byte == b'.').unwrap() + 1;
            tampered[payload_index] = if tampered[payload_index] == b'A' {
                b'B'
            } else {
                b'A'
            };
            let tampered = String::from_utf8(tampered).unwrap();
            let error = query_timeline_filtered_for_case(
                case_conn,
                &active.case_root,
                &active.meta.id,
                TimelineQuery {
                    batch_id: None,
                    offset: 0,
                    limit: 10,
                    time_start: None,
                    time_end: None,
                    event_type: Some("FILE_CREATED"),
                    cursor: Some(&tampered),
                },
            )
            .unwrap_err();
            assert!(matches!(error, TimelineServiceError::InvalidInput(_)));

            drop(register_ready_source(
                case_conn,
                &active.case_root,
                &active.meta.id,
                "source-c",
            )?);
            let stale = query_timeline_filtered_for_case(
                case_conn,
                &active.case_root,
                &active.meta.id,
                TimelineQuery {
                    batch_id: None,
                    offset: 0,
                    limit: 1,
                    time_start: None,
                    time_end: None,
                    event_type: Some("FILE_CREATED"),
                    cursor: Some(&cursor),
                },
            )
            .unwrap_err();
            assert!(matches!(stale, TimelineServiceError::InvalidInput(_)));
            Ok::<_, persistence_sqlite::DbError>(())
        })
        .unwrap();
}

#[test]
fn timeline_cursor_rejects_offset_and_deleted_unconsumed_rows() {
    let temp = tempfile::TempDir::new().unwrap();
    let active =
        app_services::cases::create_case(temp.path(), "timeline-stale-cursor", Some("tester"))
            .unwrap();
    active
        .with_write(|case_conn| {
            let source =
                register_ready_source(case_conn, &active.case_root, &active.meta.id, "source-a")?;
            let timestamp = Utc.with_ymd_and_hms(2026, 2, 3, 4, 5, 6).unwrap();
            TimelineRepo::new(&source).insert_batch_with_case(
                &[
                    timeline_event("newest", timestamp),
                    timeline_event("middle", timestamp - chrono::Duration::hours(1)),
                    timeline_event("oldest", timestamp - chrono::Duration::hours(2)),
                ],
                &active.meta.id.0,
            )?;
            drop(source);

            let first = query_timeline_filtered_for_case(
                case_conn,
                &active.case_root,
                &active.meta.id,
                TimelineQuery {
                    batch_id: None,
                    offset: 0,
                    limit: 1,
                    time_start: None,
                    time_end: None,
                    event_type: Some("FILE_CREATED"),
                    cursor: None,
                },
            )
            .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
            let cursor = first.next_cursor.expect("cursor for remaining rows");

            let offset_error = query_timeline_filtered_for_case(
                case_conn,
                &active.case_root,
                &active.meta.id,
                TimelineQuery {
                    batch_id: None,
                    offset: 1,
                    limit: 1,
                    time_start: None,
                    time_end: None,
                    event_type: Some("FILE_CREATED"),
                    cursor: Some(&cursor),
                },
            )
            .unwrap_err();
            assert!(matches!(
                offset_error,
                TimelineServiceError::InvalidInput(_)
            ));

            let source =
                persistence_source::runtime::open_source_read_write(&active.case_root, "source-a")
                    .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
            source
                .timeline_delete(
                    "source-a",
                    "oldest",
                    persistence_source::store::PersistMode::SyncAll,
                )
                .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
            drop(source);

            let stale = query_timeline_filtered_for_case(
                case_conn,
                &active.case_root,
                &active.meta.id,
                TimelineQuery {
                    batch_id: None,
                    offset: 0,
                    limit: 1,
                    time_start: None,
                    time_end: None,
                    event_type: Some("FILE_CREATED"),
                    cursor: Some(&cursor),
                },
            )
            .unwrap_err();
            match stale {
                TimelineServiceError::InvalidInput(message) => {
                    assert!(message.contains("timeline snapshot changed"));
                }
                other => panic!("expected stale cursor validation error, got {other}"),
            }
            Ok::<_, persistence_sqlite::DbError>(())
        })
        .unwrap();
}

#[test]
fn timeline_cursor_rejects_equal_count_replacement() {
    let temp = tempfile::TempDir::new().unwrap();
    let active = app_services::cases::create_case(
        temp.path(),
        "timeline-equal-count-replacement",
        Some("tester"),
    )
    .unwrap();
    active
        .with_write(|case_conn| {
            let source =
                register_ready_source(case_conn, &active.case_root, &active.meta.id, "source-a")?;
            let timestamp = Utc.with_ymd_and_hms(2026, 2, 3, 4, 5, 6).unwrap();
            let mut originals = vec![
                timeline_event("newest", timestamp),
                timeline_event("middle", timestamp - chrono::Duration::hours(1)),
                timeline_event("oldest", timestamp - chrono::Duration::hours(2)),
            ];
            for event in &mut originals {
                event.source_object_id = "shared-source".to_string();
            }
            TimelineRepo::new(&source).insert_batch_with_case(&originals, &active.meta.id.0)?;
            drop(source);

            let first = query_timeline_filtered_for_case(
                case_conn,
                &active.case_root,
                &active.meta.id,
                TimelineQuery {
                    batch_id: None,
                    offset: 0,
                    limit: 1,
                    time_start: None,
                    time_end: None,
                    event_type: Some("FILE_CREATED"),
                    cursor: None,
                },
            )
            .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
            let cursor = first.next_cursor.expect("cursor for remaining rows");

            let mut replacements = vec![
                timeline_event("replacement-newest", timestamp),
                timeline_event("replacement-middle", timestamp - chrono::Duration::hours(1)),
                timeline_event("replacement-oldest", timestamp - chrono::Duration::hours(2)),
            ];
            for event in &mut replacements {
                event.source_object_id = "shared-source".to_string();
            }
            let source =
                persistence_source::runtime::open_source_read_write(&active.case_root, "source-a")
                    .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
            for event in ["newest", "middle", "oldest"] {
                source
                    .timeline_delete(
                        "source-a",
                        event,
                        persistence_source::store::PersistMode::Buffer,
                    )
                    .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
            }
            for event in &replacements {
                let record = persistence_source::repositories::timeline_record(event, "source-a");
                source
                    .timeline_upsert(&record, persistence_source::store::PersistMode::Buffer)
                    .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
            }
            source
                .persist(persistence_source::store::PersistMode::SyncAll)
                .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;

            let stale = query_timeline_filtered_for_case(
                case_conn,
                &active.case_root,
                &active.meta.id,
                TimelineQuery {
                    batch_id: None,
                    offset: 0,
                    limit: 1,
                    time_start: None,
                    time_end: None,
                    event_type: Some("FILE_CREATED"),
                    cursor: Some(&cursor),
                },
            )
            .unwrap_err();
            match stale {
                TimelineServiceError::InvalidInput(message) => {
                    assert!(message.contains("timeline snapshot changed"));
                }
                other => panic!("expected stale cursor validation error, got {other}"),
            }
            Ok::<_, persistence_sqlite::DbError>(())
        })
        .unwrap();
}

#[test]
fn timeline_case_deep_page_refills_sources_in_bounded_batches() {
    let temp = tempfile::TempDir::new().unwrap();
    let active =
        app_services::cases::create_case(temp.path(), "timeline-deep", Some("tester")).unwrap();
    active
        .with_write(|case_conn| {
            let first =
                register_ready_source(case_conn, &active.case_root, &active.meta.id, "source-a")?;
            let second =
                register_ready_source(case_conn, &active.case_root, &active.meta.id, "source-b")?;
            let first_base = Utc.with_ymd_and_hms(2026, 6, 1, 0, 0, 0).unwrap();
            let second_base = Utc.with_ymd_and_hms(2026, 6, 2, 0, 0, 0).unwrap();
            let first_events = (0..300)
                .map(|index| {
                    timeline_event(
                        &format!("first-{index:03}"),
                        first_base + chrono::Duration::seconds(index),
                    )
                })
                .collect::<Vec<_>>();
            let second_events = (0..300)
                .map(|index| {
                    timeline_event(
                        &format!("second-{index:03}"),
                        second_base + chrono::Duration::seconds(index),
                    )
                })
                .collect::<Vec<_>>();
            TimelineRepo::new(&first).insert_batch_with_case(&first_events, &active.meta.id.0)?;
            TimelineRepo::new(&second).insert_batch_with_case(&second_events, &active.meta.id.0)?;

            let page =
                query_timeline_for_case(case_conn, &active.case_root, &active.meta.id, 520, 40)
                    .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;

            assert_eq!(page.total, 600);
            assert_eq!(page.items.len(), 40);
            assert!(page
                .items
                .iter()
                .all(|event| event.id.starts_with("ds:source-a:first-")));
            assert_eq!(page.items.first().unwrap().id, "ds:source-a:first-079");
            assert_eq!(page.items.last().unwrap().id, "ds:source-a:first-040");
            Ok::<_, persistence_sqlite::DbError>(())
        })
        .unwrap();
}

#[test]
fn timeline_file_activity_materialization_is_idempotent() {
    let (_root, mut conn) = timeline_database();
    FileRepo::new(&conn)
        .insert_batch(&[FileEntry {
            id: FileEntryId("file-1".to_string()),
            parent_id: None,
            data_source_id: DataSourceId("ds-1".to_string()),
            path: "/file.txt".to_string(),
            name: "file.txt".to_string(),
            entry_type: EntryType::File,
            size: Some(1),
            ext: Some("txt".to_string()),
            deleted: false,
            hidden: false,
            system: false,
            encrypted: false,
            read_only: false,
            archive: false,
            unix_mode: None,
            created_at: Some(Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap()),
            modified_at: Some(Utc.with_ymd_and_hms(2026, 1, 2, 0, 0, 0).unwrap()),
            accessed_at: Some(Utc.with_ymd_and_hms(2026, 1, 3, 0, 0, 0).unwrap()),
            changed_at: None,
            hash_sha256: None,
        }])
        .unwrap();
    source_generation::seal(&conn, &DataSourceId("ds-1".into()));
    let first = materialize_file_activity(
        &mut conn,
        domain::DataSourcePlatform::Unknown,
        &std::sync::atomic::AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(first.inserted_count, 3);
    assert!(!first.already_projected);
    let second = materialize_file_activity(
        &mut conn,
        domain::DataSourcePlatform::Unknown,
        &std::sync::atomic::AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(second.inserted_count, 0);
    assert!(second.already_projected);

    let page = query_timeline(&conn, 0, 100).unwrap();
    assert_eq!(page.total, 3);
    assert_eq!(
        page.items
            .iter()
            .map(|event| event.event_type.as_str())
            .collect::<Vec<_>>(),
        vec!["FILE_ACCESSED", "FILE_MODIFIED", "FILE_CREATED"]
    );
}

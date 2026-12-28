use app_services::analysis as artifact_service;
use app_services::analysis as correlation;
use app_services::analysis as timeline_service;
use app_services::analysis::get_case_overview_snapshot_for_case_read_only;
use app_services::graph as graph_service;
use app_services::investigation::ReportError;
use app_services::search as search_service;
use domain::error::{ErrorCategory, ServiceErrorCategory};
use domain::{
    Artifact, ArtifactId, DataSource, DataSourceId, DataSourceKind, DataSourceProvenance,
    EntryType, FileEntry, FileEntryId, TimelineEvent, TimelineEventId,
};
use persistence_source::repositories::ArtifactRepo;
use persistence_source::repositories::FileRepo;
use persistence_source::repositories::TimelineRepo;
use persistence_source::store::CatalogEntryType;
use persistence_source::store::FileEntryRecord;
use persistence_source::store::PersistMode;
use persistence_source::store::TimelineRecord;
use persistence_source::test_fixtures::VersionedEnvelope;
use persistence_sqlite::repositories::DataSourceRepo;
use source_kernel::source_db;

#[path = "support/query_identity.rs"]
mod query_identity;
#[path = "../../persistence-source/tests/support/catalog_successor.rs"]
mod successor;
#[path = "support/timeline_projection.rs"]
mod timeline_projection;

#[test]
fn case_aggregators_ignore_sources_until_import_is_ready() {
    let temp = tempfile::TempDir::new().expect("create case parent");
    let active = app_services::cases::create_case(
        temp.path(),
        "ready-source-aggregation",
        Some("stage2-review"),
    )
    .expect("create case");

    active
        .with_write(|case_conn| -> persistence_sqlite::DbResult<_> {
            register_source(case_conn, &active, "ready", "windows", "ready", true)?;
            register_source(case_conn, &active, "pending", "windows", "pending", false)?;
            register_source(
                case_conn,
                &active,
                "importing",
                "windows",
                "importing",
                false,
            )?;
            register_source(case_conn, &active, "failed", "windows", "failed", false)?;

            let connections = source_db::open_ready_source_connections(
                case_conn,
                &active.case_root,
                &active.meta.id,
            )
            .map_err(service_error)?;
            assert_eq!(connections.len(), 1);
            assert_eq!(connections[0].0, DataSourceId("ready".to_string()));
            drop(connections);

            let artifacts = artifact_service::get_artifact_rows_for_case(
                case_conn,
                &active.case_root,
                &active.meta.id,
                None,
            )
            .map_err(service_error)?;
            assert!(artifacts.is_empty());

            let timeline = timeline_service::query_timeline_for_case(
                case_conn,
                &active.case_root,
                &active.meta.id,
                0,
                10,
            )
            .map_err(service_error)?;
            assert_eq!(timeline.total, 0);

            let graph = graph_service::get_graph_snapshot_for_case_read_only(
                case_conn,
                &active.case_root,
                &active.meta.id.0,
            )
            .map_err(service_error)?;
            assert_eq!(graph.total_nodes, 0);

            let correlation = correlation::get_correlation_snapshot_read_only_for_case(
                case_conn,
                &active.case_root,
                &active.meta.id,
            )
            .map_err(service_error)?;
            assert_eq!(correlation.lead_count, 0);

            let metrics = app_services::cases::get_case_metrics_for_case(
                case_conn,
                &active.case_root,
                &active.meta.id,
            )
            .map_err(service_error)?;
            assert_eq!(metrics.data_source_count, 4);
            assert_eq!(metrics.indexed_file_count, 0);

            let roots = evidence_access::file_service::get_file_tree_for_case(
                case_conn,
                &active.case_root,
                &active.meta.id,
                false,
            )
            .map_err(service_error)?;
            assert!(roots.is_empty());

            let recent = evidence_access::file_service::get_recent_objects_for_case(
                case_conn,
                &active.case_root,
                &active.meta.id,
            )
            .map_err(service_error)?;
            assert!(recent.is_empty());

            let search = app_services::search::search_files_for_case(
                case_conn,
                &active.case_root,
                &active.meta.id,
                &domain::file_search::SearchFilesRequest {
                    query: "fixture".to_string(),
                    match_path: false,
                    entry_type: Default::default(),
                    extensions: Vec::new(),
                    data_source_ids: Vec::new(),
                    sort_key: Default::default(),
                    sort_direction: Default::default(),
                    offset: 0,
                    limit: 10,
                    cursor: None,
                },
            )
            .map_err(service_error)?;
            assert_eq!(search.total, 0);
            Ok(())
        })
        .expect("aggregate only ready sources");
}

#[test]
fn native_case_queries_reject_a_derived_catalog_without_its_publication() {
    let root = tempfile::tempdir().unwrap();
    let active = app_services::cases::create_case(root.path(), "catalog-check", None).unwrap();
    active
        .with_write(|connection| -> persistence_sqlite::DbResult<_> {
            let case = &active.meta.id;
            let source = DataSource {
                id: DataSourceId("pool".into()),
                name: "pool".into(),
                kind: DataSourceKind::BtrfsPool,
                source_path: active.case_root.join("pool"),
                imported_at: chrono::Utc::now(),
                provenance: DataSourceProvenance::unknown(),
            };
            let mut storage =
                persistence_source::control::source_storage(&source.id.0, Some("linux"), None);
            storage.import_state = "ready".into();
            DataSourceRepo::new(connection).insert_with_storage(case, &source, &storage)?;
            let db = persistence_source::SourceWriteSession::open_or_create(
                &active.case_root,
                &source.id,
            )?;
            persistence_source::repositories::DataSourceRepo::new(&db)
                .upsert_source_local_metadata(case, &source)?;
            publish_source(&db, &source.id);
            drop(db);
            let expected =
                persistence_source::publication::StructurePublicationError::InvalidPublication
                    .to_string();
            let errors = [
                timeline_service::query_timeline_for_case(
                    connection,
                    &active.case_root,
                    case,
                    0,
                    10,
                )
                .unwrap_err()
                .to_string(),
                timeline_service::get_timeline_facets_for_case(
                    connection,
                    &active.case_root,
                    case,
                    None,
                    None,
                    None,
                    10,
                )
                .unwrap_err()
                .to_string(),
                artifact_service::get_artifact_family_counts_for_case(
                    connection,
                    &active.case_root,
                    case,
                )
                .unwrap_err()
                .to_string(),
            ];
            for error in errors {
                assert!(error.contains(&expected), "{error}");
            }
            Ok(())
        })
        .unwrap();
}

#[test]
fn ready_source_router_rejects_unsupported_platform_before_database_open() {
    let temp = tempfile::TempDir::new().expect("create case parent");
    let active = app_services::cases::create_case(
        temp.path(),
        "unsupported-ready-source",
        Some("stage2-review"),
    )
    .expect("create case");

    active
        .with_write(|case_conn| -> persistence_sqlite::DbResult<_> {
            register_source(case_conn, &active, "retired", "macos", "ready", false)?;
            let error = source_db::open_ready_source_connections(
                case_conn,
                &active.case_root,
                &active.meta.id,
            )
            .expect_err("unsupported ready platform must fail before opening its source DB");
            let message = error.to_string();
            assert!(message.contains("platform is unsupported"));
            assert!(!message.contains("source DB is missing"));
            Ok(())
        })
        .expect("reject unsupported platform");
}

#[test]
fn scoped_reads_reject_importing_source_even_when_source_database_contains_rows() {
    let temp = tempfile::TempDir::new().expect("create case parent");
    let active =
        app_services::cases::create_case(temp.path(), "scoped-readiness", Some("stage2-review"))
            .expect("create case");

    active
        .with_write(|case_conn| -> persistence_sqlite::DbResult<_> {
            register_source(case_conn, &active, "importing", "linux", "importing", true)?;
            let source_id = DataSourceId("importing".to_string());
            let source_conn = persistence_source::SourceWriteSession::open_registered(
                case_conn,
                &active.case_root,
                &source_id,
            )?;
            FileRepo::new(&source_conn).insert_batch(&[FileEntry {
                id: FileEntryId("file-1".to_string()),
                parent_id: None,
                data_source_id: source_id.clone(),
                path: "/fixture.txt".to_string(),
                name: "fixture.txt".to_string(),
                entry_type: EntryType::File,
                size: Some(7),
                ext: Some("txt".to_string()),
                deleted: false,
                hidden: false,
                system: false,
                encrypted: false,
                read_only: false,
                archive: false,
                unix_mode: None,
                created_at: None,
                modified_at: None,
                accessed_at: None,
                changed_at: None,
                hash_sha256: None,
            }])?;
            ArtifactRepo::new(&source_conn).insert_batch(
                &[Artifact {
                    id: ArtifactId("artifact-1".to_string()),
                    family: "LinuxShellHistory".to_string(),
                    title: "fixture".to_string(),
                    summary: "fixture".to_string(),
                    source_object_id: Some(domain::FileEntryId("file-1".to_string())),
                    extractor_id: Some("fixture".to_string()),
                    extractor_version: Some("1".to_string()),
                    confidence: Some(1.0),
                    source_attribution: Some("fixture".to_string()),
                    created_at: chrono::Utc::now(),
                    attrs: Default::default(),
                }],
                &active.meta.id.0,
                &source_id.0,
            )?;
            TimelineRepo::new(&source_conn).insert_batch_with_case(
                &[TimelineEvent {
                    id: TimelineEventId("event-1".to_string()),
                    source_object_id: "file-1".to_string(),
                    event_type: "LinuxShellHistory".to_string(),
                    timestamp: chrono::Utc::now(),
                    title: "fixture".to_string(),
                    description: "fixture".to_string(),
                    parser_id: Some("fixture".to_string()),
                    parser_version: Some("1".to_string()),
                    confidence: Some(1.0),
                    source_attribution: Some("fixture".to_string()),
                    attrs: Default::default(),
                }],
                &active.meta.id.0,
            )?;

            let file_ref = domain::evidence_lineage::EvidenceRef::file(
                domain::evidence_lineage::GenerationRef::new(
                    persistence_sqlite::repositories::SourceRevisionRepo::new(case_conn)
                        .current(&active.meta.id.0, &source_id.0)?
                        .0,
                    "unavailable-projection",
                )
                .unwrap(),
                domain::FileEntryId("file-1".into()),
            )
            .unwrap();
            let file_error = app_services::evidence::EvidenceService::new(
                std::sync::Arc::new(
                    evidence_access::file_service::PreviewRuntimeRegistry::default(),
                ),
                std::sync::Arc::new(
                    evidence_access::bitlocker_runtime::BitLockerUnlockRegistry::default(),
                ),
            )
            .open(
                case_conn,
                &active.case_root,
                &active.meta.id,
                &file_ref,
                None,
            )
            .expect_err("file preview must reject importing source");
            let artifact_error = artifact_service::get_artifact_row_by_id_for_case(
                case_conn,
                &active.case_root,
                &active.meta.id,
                &domain::evidence_lineage::EvidenceRef::artifact(
                    domain::evidence_lineage::GenerationRef::new(
                        persistence_sqlite::repositories::SourceRevisionRepo::new(case_conn)
                            .current(&active.meta.id.0, &source_id.0)?
                            .0,
                        "unavailable-projection",
                    )
                    .unwrap(),
                    domain::ArtifactId("artifact-1".into()),
                )
                .unwrap(),
            )
            .expect_err("artifact detail must reject importing source");
            let timeline_error = timeline_service::get_timeline_event_by_id_for_case(
                case_conn,
                &active.case_root,
                &active.meta.id,
                &domain::evidence_lineage::EvidenceRef::timeline(
                    domain::evidence_lineage::GenerationRef::new(
                        persistence_sqlite::repositories::SourceRevisionRepo::new(case_conn)
                            .current(&active.meta.id.0, &source_id.0)?
                            .0,
                        "unavailable-projection",
                    )
                    .unwrap(),
                    domain::TimelineEventId("event-1".into()),
                )
                .unwrap(),
            )
            .expect_err("timeline detail must reject importing source");

            for message in [
                file_error.to_string(),
                artifact_error.to_string(),
                timeline_error.to_string(),
            ] {
                assert!(message.contains("not ready"), "{message}");
            }
            assert!(matches!(file_error.category(), ErrorCategory::Validation));
            assert!(matches!(
                artifact_error.category(),
                ErrorCategory::Validation
            ));
            assert!(matches!(
                timeline_error.category(),
                ErrorCategory::Validation
            ));
            Ok(())
        })
        .expect("validate scoped ready-source boundary");
}

#[test]
fn ready_source_errors_keep_public_service_categories() {
    let temp = tempfile::TempDir::new().expect("create case parent");
    let active = app_services::cases::create_case(
        temp.path(),
        "ready-source-error-categories",
        Some("stage2-review"),
    )
    .expect("create case");

    active
        .with_write(|case_conn| -> persistence_sqlite::DbResult<_> {
            register_source(case_conn, &active, "unsupported", "macos", "ready", true)?;
            let source_id = DataSourceId("unsupported".to_string());
            let ready_error = unsupported_ready_source_error(case_conn, &active, &source_id);

            let graph_error = graph_service::GraphServiceError::from(ready_error);
            assert!(matches!(graph_error.category(), ErrorCategory::Unsupported));

            let ready_error = unsupported_ready_source_error(case_conn, &active, &source_id);
            let file_error = evidence_access::file_service::FileServiceError::from(ready_error);
            assert!(matches!(file_error.category(), ErrorCategory::Unsupported));

            let ready_error = unsupported_ready_source_error(case_conn, &active, &source_id);
            let search_error = search_service::SearchError::from(ready_error);
            assert!(matches!(
                search_error.category(),
                ErrorCategory::Unsupported
            ));

            let overview_error = app_services::analysis::CaseOverviewError::from(
                artifact_service::ArtifactServiceError::from(unsupported_ready_source_error(
                    case_conn, &active, &source_id,
                )),
            );
            assert!(matches!(
                overview_error.category(),
                ErrorCategory::Unsupported
            ));

            let report_error = ReportError::from(unsupported_ready_source_error(
                case_conn, &active, &source_id,
            ));
            assert!(matches!(
                report_error.category(),
                ErrorCategory::Unsupported
            ));

            let importing_error = source_db::ReadySourceError::NotReady {
                data_source_id: "importing".to_string(),
                state: "importing".to_string(),
            };
            let report_error = ReportError::from(importing_error);
            assert!(matches!(report_error.category(), ErrorCategory::Validation));
            Ok(())
        })
        .expect("preserve ready-source error categories");
}

#[test]
fn case_overview_aggregates_ready_source_facts() {
    let temp = tempfile::TempDir::new().expect("create case parent");
    let active = app_services::cases::create_case(
        temp.path(),
        "case-overview-aggregation",
        Some("overview-test"),
    )
    .expect("create case");

    active
        .with_write(|case_conn| -> persistence_sqlite::DbResult<_> {
            register_source(case_conn, &active, "linux-ready", "linux", "ready", true)?;
            let source_id = DataSourceId("linux-ready".to_string());
            let source_conn = persistence_source::SourceWriteSession::open_registered(
                case_conn,
                &active.case_root,
                &source_id,
            )?;
            ArtifactRepo::new(&source_conn).insert_batch(
                &[
                    Artifact {
                        id: ArtifactId("journal-1".to_string()),
                        family: "LinuxJournal".to_string(),
                        title: "journal".to_string(),
                        summary: "journal fixture".to_string(),
                        source_object_id: None,
                        extractor_id: Some("fixture".to_string()),
                        extractor_version: Some("1".to_string()),
                        confidence: Some(1.0),
                        source_attribution: Some("fixture".to_string()),
                        created_at: chrono::Utc::now(),
                        attrs: Default::default(),
                    },
                    Artifact {
                        id: ArtifactId("unknown-1".to_string()),
                        family: "FixtureUnknown".to_string(),
                        title: "unknown".to_string(),
                        summary: "classification fixture".to_string(),
                        source_object_id: None,
                        extractor_id: Some("fixture".to_string()),
                        extractor_version: Some("1".to_string()),
                        confidence: Some(1.0),
                        source_attribution: Some("fixture".to_string()),
                        created_at: chrono::Utc::now(),
                        attrs: Default::default(),
                    },
                ],
                &active.meta.id.0,
                &source_id.0,
            )?;
            TimelineRepo::new(&source_conn).insert_batch_with_case(
                &[TimelineEvent {
                    id: TimelineEventId("event-1".to_string()),
                    source_object_id: "journal-1".to_string(),
                    event_type: "LinuxJournal".to_string(),
                    timestamp: chrono::Utc::now(),
                    title: "journal event".to_string(),
                    description: "fixture".to_string(),
                    parser_id: Some("fixture".to_string()),
                    parser_version: Some("1".to_string()),
                    confidence: Some(1.0),
                    source_attribution: Some("fixture".to_string()),
                    attrs: Default::default(),
                }],
                &active.meta.id.0,
            )?;
            publish_source(&source_conn, &source_id);

            let overview = get_case_overview_snapshot_for_case_read_only(
                case_conn,
                &active.case_root,
                &active.meta.id.0,
            )
            .map_err(service_error)?;

            assert_eq!(overview.data_sources.len(), 1);
            assert_eq!(overview.timeline_event_count, 1);
            assert_eq!(overview.artifact_family_counts.len(), 2);
            assert_eq!(overview.platform_coverage.linux_artifact_families, 1);
            assert_eq!(overview.platform_coverage.unknown_artifact_families, 1);
            assert_eq!(overview.platform_coverage.total_families, 2);
            assert_eq!(overview.batch_status.total_jobs, 0);
            Ok(())
        })
        .expect("build case overview");
}

#[test]
fn case_metrics_and_search_coverage_use_published_fjall_counts() {
    let temp = tempfile::TempDir::new().expect("create case parent");
    let active = app_services::cases::create_case(
        temp.path(),
        "fjall-timeline-metrics",
        Some("timeline-count-test"),
    )
    .expect("create case");

    active
        .with_write(|case_conn| -> persistence_sqlite::DbResult<_> {
            register_source(case_conn, &active, "ready", "windows", "ready", true)?;
            let source_id = DataSourceId("ready".to_string());
            let source_conn = persistence_source::SourceWriteSession::open_registered(
                case_conn,
                &active.case_root,
                &source_id,
            )?;

            successor::publish(&source_conn, |target| {
                persistence_source::store::CatalogRecordStore::from_source_store(target.clone())
                    .upsert_batch(
                        &[
                            catalog_record("fjall-file-1"),
                            catalog_record("fjall-file-2"),
                        ],
                        PersistMode::Buffer,
                    )
                    .unwrap();
            });
            let fjall = persistence_source::runtime::open_source_read_write(
                &active.case_root,
                &source_id.0,
            )
            .map_err(service_error)?;
            fjall
                .timeline_upsert_batch(
                    &[
                        timeline_record("fjall-event-1"),
                        timeline_record("fjall-event-2"),
                    ],
                    PersistMode::Buffer,
                )
                .map_err(service_error)?;
            fjall
                .timeline_rebuild_count_indexes_with_control(
                    &source_id.0,
                    PersistMode::Buffer,
                    &std::sync::atomic::AtomicBool::new(false),
                    |_| {},
                )
                .map_err(service_error)?;
            fjall.persist(PersistMode::SyncAll).map_err(service_error)?;
            drop(fjall);
            publish_source(&source_conn, &source_id);

            let metrics = app_services::cases::get_case_metrics_for_case(
                case_conn,
                &active.case_root,
                &active.meta.id,
            )
            .map_err(service_error)?;
            assert_eq!(metrics.timeline_event_count, 2);

            let search = app_services::search::search_files_for_case(
                case_conn,
                &active.case_root,
                &active.meta.id,
                &domain::file_search::SearchFilesRequest {
                    query: "fixture".to_string(),
                    match_path: false,
                    entry_type: Default::default(),
                    extensions: Vec::new(),
                    data_source_ids: Vec::new(),
                    sort_key: Default::default(),
                    sort_direction: Default::default(),
                    offset: 0,
                    limit: 10,
                    cursor: None,
                },
            )
            .map_err(service_error)?;
            assert_eq!(search.coverage.expected_entry_count, 2);
            Ok(())
        })
        .expect("read published Fjall aggregate counts");
}

fn timeline_record(id: &str) -> TimelineRecord {
    TimelineRecord {
        parent_kind: persistence_source::store::TimelineParentKind::File,
        id: id.to_string(),
        data_source_id: "ready".to_string(),
        source_object_id: "file-1".to_string(),
        event_type: "Fixture".to_string(),
        timestamp: chrono::Utc::now(),
        title: id.to_string(),
        description: "fixture".to_string(),
        parser_id: Some("fixture".to_string()),
        parser_version: Some("1".to_string()),
        confidence: Some(1.0),
        source_attribution: Some("fixture".to_string()),
        attrs: Default::default(),
    }
}

fn catalog_record(id: &str) -> FileEntryRecord {
    FileEntryRecord {
        id: id.to_string(),
        parent_id: None,
        data_source_id: "ready".to_string(),
        path: format!("/{id}.txt"),
        name: format!("{id}.txt"),
        entry_type: CatalogEntryType::File,
        size: Some(1),
        ext: Some("txt".to_string()),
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

fn unsupported_ready_source_error(
    case_conn: &(impl persistence_sqlite::CaseWriteAccess + ?Sized),
    active: &source_kernel::source_db::ActiveCase,
    source_id: &DataSourceId,
) -> source_db::ReadySourceError {
    match source_db::open_ready_source_by_id(
        case_conn,
        &active.case_root,
        &active.meta.id,
        source_id,
    ) {
        Ok(_) => panic!("unsupported source must fail closed"),
        Err(error) => error,
    }
}

fn register_source(
    case_conn: &(impl persistence_sqlite::CaseWriteAccess + ?Sized),
    active: &source_kernel::source_db::ActiveCase,
    id: &str,
    platform: &str,
    import_state: &str,
    create_database: bool,
) -> persistence_sqlite::DbResult<()> {
    let source = DataSource {
        id: DataSourceId(id.to_string()),
        name: id.to_string(),
        kind: DataSourceKind::LogicalDirectory,
        source_path: active.case_root.join(format!("{id}-evidence")),
        imported_at: chrono::Utc::now(),
        provenance: DataSourceProvenance::unknown(),
    };
    std::fs::create_dir_all(&source.source_path)?;
    let mut storage = persistence_source::control::source_storage(id, Some(platform), None);
    storage.import_state = import_state.to_string();
    DataSourceRepo::new(case_conn).insert_with_storage(&active.meta.id, &source, &storage)?;
    query_identity::register(case_conn, &active.meta.id, &source.id)?;

    if create_database {
        let source_conn =
            persistence_source::SourceWriteSession::open_or_create(&active.case_root, &source.id)?;
        persistence_source::repositories::DataSourceRepo::new(&source_conn)
            .upsert_source_local_metadata(&active.meta.id, &source)?;
        if import_state == "ready" {
            publish_source(&source_conn, &source.id);
        }
    }
    Ok(())
}

fn service_error(error: impl std::fmt::Display) -> persistence_sqlite::DbError {
    persistence_sqlite::DbError::System(error.to_string())
}

fn publish_source(
    conn: &(impl persistence_source::SourceWriteAccess + ?Sized),
    source_id: &DataSourceId,
) {
    let store = persistence_source::runtime::open_store_for_write(conn)
        .expect("open source store")
        .expect("configured source store");
    timeline_projection::mark_complete(
        &store,
        &source_id.0,
        TimelineRepo::new(conn).count().unwrap(),
    );
    persistence_source::store::replace_source_generation(
        &store,
        &source_id.0,
        "fixture",
        &"a".repeat(64),
    )
    .expect("publish source generation");
    let key = persistence_source::test_fixtures::encode_key(
        "projection",
        &[persistence_source::test_fixtures::KeyPart::Text(
            source_id.0.clone(),
        )],
    )
    .expect("encode projection key");
    let marker = VersionedEnvelope::new(
        "source_projection_complete",
        1,
        format!("projection:{}", source_id.0),
        &source_id.0,
        1,
        source_id.0.as_bytes().to_vec(),
    );
    store
        .write_envelope(
            persistence_source::test_fixtures::KeyspaceName::Meta,
            key,
            &marker,
            PersistMode::SyncAll,
        )
        .expect("mark source projection complete");
}

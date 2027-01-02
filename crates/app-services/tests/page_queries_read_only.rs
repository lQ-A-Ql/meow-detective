//! Query entry points must preserve source files even when no WAL exists yet.
use analysis_core::analysis_service as analysis;
use app_services::analysis as correlation;
use app_services::analysis as timeline_service;
use app_services::cases as case_projection_service;
use app_services::cases as case_service;
use app_services::graph as graph_service;
use app_services::graph as infrastructure_graph_service;
use domain::{
    DataSource, DataSourceId, DataSourceKind, DataSourceProvenance, EntryType, FileEntry,
    FileEntryId,
};
use persistence_source::control as source_db;
use persistence_source::repositories::FileRepo;
use persistence_source::repositories::GraphRepo;
use persistence_source::repositories::TimelineRepo;
use persistence_source::{SourceReadAccess, SourceReadSession, SourceWriteAccess};
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::{CaseReadAccess, CaseReadSession, CaseWriteAccess};
use std::path::Path;
use std::sync::atomic::AtomicBool;

#[path = "support/query_identity.rs"]
mod query_identity;
#[path = "support/timeline_projection.rs"]
mod timeline_projection;

use testing::fixtures::workspace;

fn source(
    case: &(impl CaseWriteAccess + ?Sized),
    root: &Path,
    case_id: &domain::CaseId,
    id: &str,
    platform: &str,
) -> DataSourceId {
    let evidence = root.join(format!("evidence-{id}"));
    std::fs::create_dir_all(&evidence).unwrap();
    std::fs::write(evidence.join("one.txt"), b"bounded query bytes").unwrap();
    let source = DataSource {
        id: DataSourceId(id.into()),
        name: id.into(),
        kind: DataSourceKind::LogicalDirectory,
        source_path: evidence,
        imported_at: chrono::Utc::now(),
        provenance: DataSourceProvenance::unknown(),
    };
    let mut storage = persistence_source::control::source_storage(id, Some(platform), None);
    storage.import_state = "ready".into();
    DataSourceRepo::new(case)
        .insert_with_storage(case_id, &source, &storage)
        .unwrap();
    query_identity::register(case, case_id, &source.id).unwrap();
    let db = persistence_source::SourceWriteSession::open_or_create(root, &source.id).unwrap();
    persistence_source::repositories::DataSourceRepo::new(&db)
        .upsert_source_local_metadata(case_id, &source)
        .unwrap();
    FileRepo::new(&db)
        .insert_batch(&[FileEntry {
            id: FileEntryId("file".into()),
            parent_id: None,
            data_source_id: source.id.clone(),
            path: "one.txt".into(),
            name: "one.txt".into(),
            entry_type: EntryType::File,
            size: Some(19),
            ext: Some("txt".into()),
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
        }])
        .unwrap();
    let event = domain::TimelineEvent {
        id: domain::TimelineEventId("event".into()),
        source_object_id: "file".into(),
        event_type: "FILE_MODIFIED".into(),
        timestamp: chrono::Utc::now(),
        title: "fixture".into(),
        description: String::new(),
        parser_id: Some("fixture".into()),
        parser_version: Some("1".into()),
        confidence: Some(1.0),
        source_attribution: None,
        attrs: Default::default(),
    };
    TimelineRepo::new(&db)
        .insert_batch_with_case(&[event], &case_id.0)
        .unwrap();
    publish_source_generation(&db, &source.id);
    persistence_source::test_fixtures::use_delete_journal(&db).unwrap();
    source.id
}

fn publish_source_generation(conn: &(impl SourceWriteAccess + ?Sized), source_id: &DataSourceId) {
    let store = persistence_source::runtime::open_store_for_write(conn)
        .unwrap()
        .unwrap();
    timeline_projection::mark_complete(
        &store,
        &source_id.0,
        TimelineRepo::new(conn).count().unwrap(),
    );
    persistence_source::store::seal_source_generation_with_control(
        &store,
        &source_id.0,
        "fixture",
        &"a".repeat(64),
        &std::sync::atomic::AtomicBool::new(false),
        |_, _| {},
    )
    .unwrap();
    let key = persistence_source::test_fixtures::encode_key(
        "projection",
        &[persistence_source::test_fixtures::KeyPart::Text(
            source_id.0.clone(),
        )],
    )
    .unwrap();
    let marker = persistence_source::test_fixtures::VersionedEnvelope::new(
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
            persistence_source::store::PersistMode::SyncAll,
        )
        .unwrap();
}

fn assert_source_unchanged(root: &Path, id: &DataSourceId, read: impl FnOnce()) {
    let path = source_db::source_db_path(root, id);
    let observer = SourceReadSession::open_at_path(&path).unwrap();
    let before = std::fs::read(&path).unwrap();
    let version = observer.data_version().unwrap();
    read();
    assert_eq!(observer.data_version().unwrap(), version);
    assert_eq!(
        persistence_source::test_fixtures::journal_mode(&observer).unwrap(),
        "delete"
    );
    assert_eq!(std::fs::read(&path).unwrap(), before);
    assert!(!std::path::PathBuf::from(format!("{}-wal", path.display())).exists());
    assert!(!std::path::PathBuf::from(format!("{}-shm", path.display())).exists());
}

#[test]
fn windows_analysis_queries_preserve_source_database_and_evidence() {
    let temp = workspace();
    let active = case_service::create_case(temp.path(), "read", None).unwrap();
    let id = active
        .with_write(|db| {
            Ok::<_, persistence_sqlite::DbError>(source(
                db,
                &active.case_root,
                &active.meta.id,
                "windows",
                "windows",
            ))
        })
        .unwrap();
    let case = CaseReadSession::open(&active.db_path()).unwrap();
    let runtime = analysis::AnalysisSourceReadRuntime::default();
    assert_source_unchanged(&active.case_root, &id, || {
        let (root, key) = (&active.case_root, &active.meta.id);
        let receipt = retired_receipt(&case, key, &id);
        app_services::analysis::get_file_classification_board(&case, root, key, &id, 10, &runtime)
            .unwrap();
        assert!(app_services::analysis::get_source_evidence_summary(
            &case, root, key, &id, &receipt
        )
        .is_err());
        assert!(app_services::analysis::get_source_system_info(
            &case, root, key, &id, &receipt, &runtime
        )
        .is_err());
        let request = domain::report::ExportReportRequest {
            case_id: key.0.clone(),
            format: domain::report::ReportFormat::Json,
            scope: Default::default(),
            data_source_id: Some(id.0.clone()),
            analysis_receipts: Vec::new(),
        };
        let report = app_services::investigation::read_report_document_for_case(
            &app_services::investigation::ReportReadContext {
                connection: case.read(),
                case: &active.meta,
                case_root: root,
                request: &request,
                cancel: &std::sync::atomic::AtomicBool::new(false),
            },
        );
        assert!(matches!(
            report,
            Err(app_services::investigation::ReportError::AnalysisUnavailable)
        ));
        for result in [
            analysis::get_source_registry_summary(&case, root, key, &id, &receipt, 0, 10)
                .map(|_| ()),
            analysis::get_source_registry_structured_summary(&case, root, key, &id, &receipt)
                .map(|_| ()),
            analysis::get_source_browser_summary(&case, root, key, &id, &receipt, 0, 10)
                .map(|_| ()),
            analysis::get_source_email_summary(&case, root, key, &id, &receipt, 0, 10).map(|_| ()),
            analysis::get_source_evtx_summary(&case, root, key, &id, &receipt, None, 0, 10)
                .map(|_| ()),
        ] {
            assert!(result.is_err());
        }
    });
    assert_eq!(
        std::fs::read(active.case_root.join("evidence-windows/one.txt")).unwrap(),
        b"bounded query bytes"
    );
}

#[test]
fn linux_and_android_summary_queries_do_not_open_writers() {
    let temp = workspace();
    let active = case_service::create_case(temp.path(), "read-platforms", None).unwrap();
    let ids = active
        .with_write(|db| {
            Ok::<_, persistence_sqlite::DbError>([
                source(db, &active.case_root, &active.meta.id, "linux", "linux"),
                source(db, &active.case_root, &active.meta.id, "android", "android"),
            ])
        })
        .unwrap();
    let case = CaseReadSession::open(&active.db_path()).unwrap();
    assert_source_unchanged(&active.case_root, &ids[0], || {
        let receipt = retired_receipt(&case, &active.meta.id, &ids[0]);
        assert!(analysis::get_source_linux_summary(
            &case,
            &active.case_root,
            &active.meta.id,
            &ids[0],
            &receipt,
            0,
            10,
        )
        .is_err());
    });
    assert_source_unchanged(&active.case_root, &ids[1], || {
        let receipt = retired_receipt(&case, &active.meta.id, &ids[1]);
        assert!(app_services::analysis::get_source_android_device_info(
            &case,
            &active.case_root,
            &active.meta.id,
            &ids[1],
            &receipt,
        )
        .is_err());
        assert!(app_services::analysis::get_source_android_package_summary(
            &case,
            &active.case_root,
            &active.meta.id,
            &ids[1],
            &receipt,
            0,
            10,
            &analysis::AnalysisSourceReadRuntime::default(),
        )
        .is_err());
    });
}

fn retired_receipt(
    connection: &(impl CaseReadAccess + ?Sized),
    case_id: &domain::CaseId,
    source_id: &DataSourceId,
) -> domain::evidence_lineage::ReceiptRef {
    let (revision, _) = persistence_sqlite::repositories::SourceRevisionRepo::new(connection)
        .current(&case_id.0, &source_id.0)
        .unwrap();
    domain::evidence_lineage::ReceiptRef::new(
        domain::evidence_lineage::ReceiptKind::SnapshotAnalysis,
        domain::evidence_lineage::GenerationRef::new(revision, "missing").unwrap(),
        "missing",
    )
    .unwrap()
}

#[test]
fn timeline_pages_facets_and_detail_are_read_only() {
    let temp = workspace();
    let active = case_service::create_case(temp.path(), "timeline-read", None).unwrap();
    let id = active
        .with_write(|db| {
            Ok::<_, persistence_sqlite::DbError>(source(
                db,
                &active.case_root,
                &active.meta.id,
                "timeline",
                "windows",
            ))
        })
        .unwrap();
    let case = CaseReadSession::open(&active.db_path()).unwrap();
    assert_source_unchanged(&active.case_root, &id, || {
        let page = timeline_service::query_timeline_filtered_for_case(
            &case,
            &active.case_root,
            &active.meta.id,
            timeline_service::TimelineQuery::unfiltered(0, 10),
        )
        .unwrap();
        assert_eq!(page.total, 1);
        let detail = timeline_service::get_timeline_event_by_id_for_case(
            &case,
            &active.case_root,
            &active.meta.id,
            page.items[0].evidence_ref.as_ref().unwrap(),
        )
        .unwrap()
        .unwrap();
        assert_eq!(detail.id, page.items[0].id);
        let facets = timeline_service::get_timeline_facets_for_case(
            &case,
            &active.case_root,
            &active.meta.id,
            &domain::timeline::query::TimelineFacetRequest::unfiltered(10),
        )
        .unwrap();
        assert_eq!(facets.total_events, 1);
    });
}

#[test]
fn dashboard_graph_correlation_and_infrastructure_queries_do_not_build_or_replace() {
    let temp = workspace();
    let active = case_service::create_case(temp.path(), "dashboard-read", None).unwrap();
    let id = active
        .with_write(|db| {
            Ok::<_, persistence_sqlite::DbError>(source(
                db,
                &active.case_root,
                &active.meta.id,
                "dashboard",
                "linux",
            ))
        })
        .unwrap();
    let case_path = active.db_path();
    let case_before = std::fs::read(&case_path).unwrap();
    let graph_path = active.case_root.join("indexes/case-graph.db");
    assert!(!graph_path.exists());
    let case = CaseReadSession::open(&case_path).unwrap();

    assert_source_unchanged(&active.case_root, &id, || {
        correlation::get_correlation_snapshot_read_only_for_case(
            &case,
            &active.case_root,
            &active.meta.id,
        )
        .unwrap();
        graph_service::get_graph_snapshot_for_case_read_only(
            &case,
            &active.case_root,
            &active.meta.id.0,
        )
        .unwrap();
        graph_service::query_graph_for_case_read_only(
            &case,
            &active.case_root,
            &active.meta.id.0,
            domain::graph_query::GraphQuery {
                start_ids: Vec::new(),
                edge_types: Vec::new(),
                max_depth: 1,
                confidence_floor: None,
                limit: 10,
                edge_limit: 10,
            },
        )
        .unwrap();
        graph_service::get_node_neighborhood_for_case_read_only(
            &case,
            &active.case_root,
            &active.meta.id.0,
            "ds:dashboard:file",
            1,
        )
        .unwrap();
        graph_service::get_provenance_chain_for_case_read_only(
            &case,
            &active.case_root,
            &active.meta.id.0,
            "ds:dashboard:edge-missing",
        )
        .unwrap_err();
        app_services::analysis::get_case_overview_snapshot_for_case_read_only(
            &case,
            &active.case_root,
            &active.meta.id.0,
        )
        .unwrap();
        infrastructure_graph_service::get_infrastructure_graph(
            &case,
            &active.case_root,
            &active.meta.id,
        )
        .unwrap();
    });
    assert_eq!(std::fs::read(&case_path).unwrap(), case_before);
    assert!(!graph_path.exists());
}

#[test]
fn projection_builder_publishes_ready_then_reports_stale_generation() {
    let temp = workspace();
    let active = case_service::create_case(temp.path(), "projection-builder", None).unwrap();
    let id = active
        .with_write(|db| {
            Ok::<_, persistence_sqlite::DbError>(source(
                db,
                &active.case_root,
                &active.meta.id,
                "projection",
                "linux",
            ))
        })
        .unwrap();
    let case_path = active.db_path();
    let mut write_case = persistence_sqlite::CaseWriteSession::open_existing(&case_path).unwrap();
    let report = case_projection_service::rebuild_case_projections(
        &mut write_case,
        &active.case_root,
        &active.meta.id.0,
        &AtomicBool::new(false),
    )
    .unwrap();
    assert!(report.graph_rebuilt && report.correlation_rebuilt && report.infrastructure_rebuilt);
    assert!(active.case_root.join("indexes/case-graph.db").is_file());
    assert!(active
        .case_root
        .join("indexes/case-graph-snapshot.cache.json")
        .is_file());
    assert!(active
        .case_root
        .join("indexes/case-overview.cache.json")
        .is_file());
    assert!(active
        .case_root
        .join("indexes/infrastructure-graph.cache.json")
        .is_file());

    let case_before = std::fs::read(&case_path).unwrap();
    let read_case = CaseReadSession::open(&case_path).unwrap();
    let ready = graph_service::get_graph_snapshot_for_case_read_only(
        &read_case,
        &active.case_root,
        &active.meta.id.0,
    )
    .unwrap();
    assert_eq!(ready.projection_status, "ready");
    let cached_overview = app_services::analysis::get_case_overview_snapshot_for_case_read_only(
        &read_case,
        &active.case_root,
        &active.meta.id.0,
    )
    .unwrap();
    let cached_infra = infrastructure_graph_service::get_infrastructure_graph(
        &read_case,
        &active.case_root,
        &active.meta.id,
    )
    .unwrap();
    assert_eq!(cached_overview.data_sources.len(), 1);
    assert!(!cached_infra.nodes.is_empty());
    assert_eq!(std::fs::read(&case_path).unwrap(), case_before);

    let source_conn =
        persistence_source::SourceWriteSession::open_or_create(&active.case_root, &id).unwrap();
    GraphRepo::new(&source_conn)
        .insert_nodes_batch(&[domain::GraphNode {
            id: "projection-new-node".to_string(),
            case_id: active.meta.id.0.clone(),
            node_type: domain::NodeType::Artifact,
            label: "new artifact".to_string(),
            summary: "forces a new source manifest".to_string(),
            tags: vec!["fixture".to_string()],
            created_at: "2026-10-23T00:00:00Z".to_string(),
        }])
        .unwrap();

    let stale = graph_service::get_graph_snapshot_for_case_read_only(
        &read_case,
        &active.case_root,
        &active.meta.id.0,
    )
    .unwrap();
    assert_eq!(stale.projection_status, "stale");
}

#[test]
fn interrupted_case_projection_withholds_all_results_until_recovery() {
    let temp = workspace();
    let active = case_service::create_case(temp.path(), "projection-recover", None).unwrap();
    let path = active.db_path();
    let root = &active.case_root;
    let case = &active.meta.id;
    let mut writer = persistence_sqlite::CaseWriteSession::open_existing(&path).unwrap();
    let cancel = AtomicBool::new(false);
    case_projection_service::rebuild_case_projections(&mut writer, root, &case.0, &cancel).unwrap();
    persistence_sqlite::repositories::StructureLifecycleRepo::new(&writer)
        .begin_case_projection(&case.0, &"0".repeat(64))
        .unwrap();
    drop(writer);

    let reader = CaseReadSession::open(&path).unwrap();
    let snapshot =
        graph_service::get_graph_snapshot_for_case_read_only(&reader, root, &case.0).unwrap();
    assert_eq!(snapshot.projection_status, "stale");
    assert!(correlation::get_correlation_snapshot_read_only_for_case(&reader, root, case).is_err());
    assert!(infrastructure_graph_service::get_infrastructure_graph(&reader, root, case).is_err());

    let runtime = case_projection_service::CaseProjectionRuntime::new(
        std::sync::Arc::new(source_kernel::task_runtime::TaskManager::new()),
        None,
    );
    let writer = persistence_sqlite::CaseWriteSession::open_existing(&path).unwrap();
    assert!(case_projection_service::recover_pending_case_projections(
        &runtime, &writer, &case.0, root,
    )
    .unwrap()
    .is_some());
    for (_, result) in runtime.tasks.wait_all(std::time::Duration::from_secs(30)) {
        result.unwrap();
    }
    let snapshot =
        graph_service::get_graph_snapshot_for_case_read_only(&reader, root, &case.0).unwrap();
    assert_eq!(snapshot.projection_status, "ready");
    correlation::get_correlation_snapshot_read_only_for_case(&reader, root, case).unwrap();
    infrastructure_graph_service::get_infrastructure_graph(&reader, root, case).unwrap();
}

#[test]
fn projection_builder_honors_pre_cancelled_work() {
    let temp = workspace();
    let active = case_service::create_case(temp.path(), "projection-cancel", None).unwrap();
    let case_path = active.db_path();
    let mut connection = persistence_sqlite::CaseWriteSession::open_existing(&case_path).unwrap();
    let error = case_projection_service::rebuild_case_projections(
        &mut connection,
        &active.case_root,
        &active.meta.id.0,
        &AtomicBool::new(true),
    )
    .unwrap_err();
    assert!(matches!(
        error,
        case_projection_service::CaseProjectionError::Cancelled
    ));
    assert!(!active.case_root.join("indexes/case-graph.db").exists());
}

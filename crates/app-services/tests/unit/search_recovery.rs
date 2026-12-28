use super::*;
use domain::{DataSource, DataSourceKind, DataSourceProvenance};
use persistence_sqlite::repositories::{DataSourceRepo, JobRepo};
use source_kernel::task_runtime::TaskManager;

#[test]
fn queued_recovery_skips_retired_deleted_and_replaced_captures_before_job_creation() {
    let root = tempfile::tempdir().unwrap();
    let active = crate::cases::create_case(root.path(), "search-recovery", None).unwrap();
    let case = &active.meta.id;
    let mut db = persistence_sqlite::CaseWriteSession::open_existing(&active.db_path()).unwrap();
    let runtime = PostImportRuntime {
        tasks: Arc::new(TaskManager::new()),
        capabilities: Arc::new(
            crate::structure_run_capabilities::StructureRunCapabilityPort::ordinary(),
        ),
        events: None,
    };
    for id in ["retiring", "deleted", "replaced", "pending"] {
        let source = DataSource {
            id: DataSourceId(id.into()),
            name: id.into(),
            kind: DataSourceKind::LogicalDirectory,
            source_path: root.path().join(id),
            imported_at: chrono::Utc::now(),
            provenance: DataSourceProvenance::unknown(),
        };
        let mut storage = persistence_source::control::source_storage(id, Some("linux"), None);
        storage.import_state = if id == "pending" { "pending" } else { "ready" }.into();
        DataSourceRepo::new(&db)
            .insert_with_storage(case, &source, &storage)
            .unwrap();
        crate::tests::query_identity::register(&db, case, &source.id).unwrap();
    }
    let pending = SourceRevisionRepo::new(&db).ready_captures(case).unwrap();
    assert_eq!(pending.len(), 3);
    let writer = persistence_sqlite::CaseWriteSession::open_existing(&active.db_path()).unwrap();
    DataSourceRepo::new(&writer)
        .update_import_state(&DataSourceId("retiring".into()), "failed", None)
        .unwrap();
    DataSourceRepo::new(&writer)
        .delete_cascade_with_audit(&DataSourceId("deleted".into()), "{}")
        .unwrap();
    let revisions = SourceRevisionRepo::new(&writer);
    let (_, mut content) = revisions.current(&case.0, "replaced").unwrap();
    content.acquisition_id = domain::structure::AcquisitionId::new("replacement").unwrap();
    revisions.bind(&case.0, "replaced", &content, true).unwrap();
    for capture in pending {
        let result = super::super::queue::retry(
            &runtime,
            &mut db,
            case,
            &active.case_root,
            &capture.source.source_id,
            ExecutableCapability::Search,
            Some(&capture),
        );
        assert!(matches!(
            result,
            Err(PostImportError::Search(
                crate::search_service::SearchError::InputChanged
            ))
        ));
    }
    assert!(JobRepo::new(&db).list_recent(10).unwrap().is_empty());
    let remaining = SourceRevisionRepo::new(&db).ready_captures(case).unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].acquisition_id, content.acquisition_id);
}

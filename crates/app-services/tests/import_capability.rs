use std::path::{Path, PathBuf};

use app_services::import::{
    ImportAnalysisMode, ImportError, ImportRequest, ImportService, ImportSettings, ImportSourceKind,
};
use domain::error::{ErrorCategory, ServiceErrorCategory};
use domain::{structure::RunState, CaseId, DataSourcePlatform};
use persistence_sqlite::repositories::{job_repo::JobRepo, structure_run_repo::StructureRunRepo};
use source_kernel::active_case::ActiveCase;

struct ImportCase {
    active: ActiveCase,
    evidence: PathBuf,
    directory: tempfile::TempDir,
}

impl ImportCase {
    fn new() -> Self {
        let parent =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.codex-tmp/import-capability");
        std::fs::create_dir_all(&parent).unwrap();
        let directory = tempfile::tempdir_in(parent).unwrap();
        let evidence = directory.path().join("evidence");
        std::fs::create_dir(&evidence).unwrap();
        std::fs::write(evidence.join("note.txt"), b"evidence").unwrap();
        let active = app_services::case_service::create_case(
            &directory.path().join("cases"),
            "import-capability",
            None,
        )
        .unwrap();
        Self {
            active,
            evidence,
            directory,
        }
    }

    fn request(&self) -> ImportRequest {
        ImportRequest {
            client_request_key: "import-capability-request".into(),
            source_path: self.evidence.to_str().unwrap().into(),
            source_kind: ImportSourceKind::Auto,
            platform: DataSourcePlatform::Linux,
            profile: None,
            settings: ImportSettings {
                analysis_mode: ImportAnalysisMode::MetadataOnly,
                max_import_workers: Some(1),
                max_analysis_workers: Some(1),
            },
        }
    }
}

#[test]
fn replay_uses_original_job_after_source_is_moved() {
    let case = ImportCase::new();
    let service = ImportService::new();
    let first = service.submit(&case.active, case.request()).unwrap();
    assert!(!first.replayed);
    std::fs::rename(
        &case.evidence,
        case.directory.path().join("relocated-evidence"),
    )
    .unwrap();

    let replay = service.submit(&case.active, case.request()).unwrap();
    assert!(replay.replayed);
    assert_eq!(replay.job_id, first.job_id);
    assert_eq!(replay.owner, first.owner);
    assert_eq!(replay.state, first.state);
    let connection =
        persistence_sqlite::CaseWriteSession::open_existing(&case.active.db_path()).unwrap();
    assert_eq!(JobRepo::new(&connection).list_recent(10).unwrap().len(), 1);

    let mut changed = case.request();
    changed.settings.max_import_workers = Some(2);
    assert!(matches!(
        service.submit(&case.active, changed),
        Err(ImportError::Import(
            structure_runtime::structure_import_service::StructureImportError::InputSettings
        ))
    ));
    assert_eq!(JobRepo::new(&connection).list_recent(10).unwrap().len(), 1);
}

#[test]
fn status_queries_current_persisted_state_and_checks_case() {
    let case = ImportCase::new();
    let service = ImportService::new();
    let task = service.submit(&case.active, case.request()).unwrap();
    let connection =
        persistence_sqlite::CaseWriteSession::open_existing(&case.active.db_path()).unwrap();
    StructureRunRepo::new(&connection)
        .transition(&task.owner, RunState::Queued, RunState::Running)
        .unwrap();

    assert_eq!(
        service
            .status(&connection, &case.active.meta.id, &task.job_id)
            .unwrap(),
        RunState::Running
    );
    assert_eq!(task.state, RunState::Queued);
    assert!(matches!(
        service.status(&connection, &CaseId("another-case".into()), &task.job_id),
        Err(ImportError::ForeignCase)
    ));
}

#[test]
fn cancellation_preserves_read_only_database_error() {
    let case = ImportCase::new();
    let service = ImportService::new();
    let task = service.submit(&case.active, case.request()).unwrap();
    let read_only =
        persistence_sqlite::test_fixtures::app_services::structure::import::open_read_only_import_cancellation_case(&case.active.db_path()).unwrap();

    let error = service
        .cancel(&read_only, &case.active.meta.id, &task.job_id)
        .unwrap_err();
    assert!(matches!(error, ImportError::Job(_)));
    assert_eq!(error.category(), ErrorCategory::Io);

    let writer =
        persistence_sqlite::CaseWriteSession::open_existing(&case.active.db_path()).unwrap();
    assert!(service
        .cancel(&writer, &case.active.meta.id, &task.job_id)
        .unwrap());
    assert!(!service
        .cancel(&writer, &case.active.meta.id, &task.job_id)
        .unwrap());
}

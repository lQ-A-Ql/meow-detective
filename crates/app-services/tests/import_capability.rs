use std::path::{Path, PathBuf};

use app_services::import::{
    ImportAnalysisMode, ImportError, ImportRequest, ImportService, ImportSettings, ImportSourceKind,
};
use domain::{structure::RunState, DataSourcePlatform};
use persistence_sqlite::repositories::JobRepo;
use persistence_sqlite::repositories::StructureRunRepo;
use source_kernel::source_db::ActiveCase;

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
        let active = app_services::cases::create_case(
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
fn scheduled_import_uses_the_bound_database_and_replays_the_completed_run() {
    let case = ImportCase::new();
    let service = ImportService::new();
    let tasks = source_kernel::task_runtime::TaskManager::new();
    let mut connection =
        persistence_sqlite::CaseWriteSession::open_existing(&case.active.db_path()).unwrap();
    let accepted = service
        .start(
            &mut connection,
            &case.active.meta.id,
            case.request(),
            &tasks,
            std::sync::Arc::new(app_services::import::StructureRunCapabilityPort::ordinary()),
        )
        .unwrap();
    assert!(!connection.in_transaction());
    for (_, result) in tasks.wait_all(std::time::Duration::from_secs(60)) {
        result.unwrap();
    }
    assert_eq!(tasks.task_count(), 0);
    let replay = service.submit(&case.active, case.request()).unwrap();
    assert!(replay.replayed);
    assert_eq!(replay.job_id, accepted.job_id);
    assert_eq!(replay.owner.key.run_id, accepted.reference.run_id);
    assert_eq!(replay.state, RunState::Succeeded);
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
            structure_runtime::intake::StructureImportError::InputSettings
        ))
    ));
    assert_eq!(JobRepo::new(&connection).list_recent(10).unwrap().len(), 1);
}

#[test]
fn replay_returns_current_persisted_run_state() {
    let case = ImportCase::new();
    let service = ImportService::new();
    let task = service.submit(&case.active, case.request()).unwrap();
    let connection =
        persistence_sqlite::CaseWriteSession::open_existing(&case.active.db_path()).unwrap();
    StructureRunRepo::new(&connection)
        .transition(&task.owner, RunState::Queued, RunState::Running)
        .unwrap();

    let replay = service.submit(&case.active, case.request()).unwrap();
    assert!(replay.replayed);
    assert_eq!(replay.owner, task.owner);
    assert_eq!(replay.job_id, task.job_id);
    assert_eq!(replay.state, RunState::Running);
    assert_eq!(task.state, RunState::Queued);
}

#[test]
fn run_cancellation_keeps_the_original_import_job_on_replay() {
    use domain::structure_query::{CancelRunRequest, RunScope};
    use source_kernel::task_runtime::TaskManager;
    use std::sync::Arc;
    use structure_runtime::runs::StructureRunControlService;

    let case = ImportCase::new();
    let service = ImportService::new();
    let task = service.submit(&case.active, case.request()).unwrap();
    let controls = StructureRunControlService::new(
        Arc::new(TaskManager::new()),
        Arc::new(app_services::import::StructureRunCapabilityPort::ordinary()),
    );
    let mut cancel = CancelRunRequest {
        case_id: "another-case".into(),
        run_id: task.owner.key.run_id.clone(),
        scope: RunScope::Run,
    };
    assert!(controls.cancel(&case.active, &cancel).is_err());
    assert_eq!(
        service.submit(&case.active, case.request()).unwrap().state,
        RunState::Queued
    );
    cancel.case_id = task.owner.key.case_id.clone();
    for _ in 0..2 {
        let result = controls.cancel(&case.active, &cancel).unwrap();
        assert_eq!(result.reference.state, RunState::Cancelled);
        assert_eq!(result.reference.attempt_id, task.owner.attempt_id);
    }
    let replay = service.submit(&case.active, case.request()).unwrap();
    assert_eq!(replay.owner, task.owner);
    assert_eq!(replay.job_id, task.job_id);
    assert_eq!(replay.state, RunState::Cancelled);
    let connection = persistence_sqlite::CaseReadSession::open(&case.active.db_path()).unwrap();
    let jobs = JobRepo::new(&connection).list_recent(10).unwrap();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].status, "cancelled");
}

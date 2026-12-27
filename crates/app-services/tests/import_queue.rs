use std::path::Path;
use std::sync::{atomic::AtomicBool, Arc};
use std::time::{Duration, Instant};

use app_services::import::{
    ImportAnalysisMode, ImportRequest, ImportService, ImportSettings, ImportSourceKind,
    StructureRunCapabilityPort,
};
use domain::{import::ImportAcceptance, structure::RunState, DataSourcePlatform};
use import_core::pipeline::acquire_import_group_slot;
use persistence_sqlite::repositories::{DataSourceRepo, StructureRunRepo};
use persistence_sqlite::CaseWriteSession;
use source_kernel::task_runtime::TaskManager;

struct Case {
    tasks: TaskManager,
    connection: CaseWriteSession,
    id: domain::CaseId,
    root: tempfile::TempDir,
}

impl Case {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let active = app_services::cases::create_case(root.path(), "queue", None).unwrap();
        let connection = CaseWriteSession::open_existing(&active.db_path()).unwrap();
        Self {
            tasks: TaskManager::new(),
            connection,
            id: active.meta.id.clone(),
            root,
        }
    }

    fn start(&mut self, key: &str, path: &Path) -> ImportAcceptance {
        ImportService::new()
            .start(
                &mut self.connection,
                &self.id,
                ImportRequest {
                    client_request_key: key.to_owned(),
                    source_path: path.to_str().unwrap().to_owned(),
                    source_kind: ImportSourceKind::Auto,
                    platform: DataSourcePlatform::Linux,
                    profile: None,
                    settings: ImportSettings {
                        analysis_mode: ImportAnalysisMode::MetadataOnly,
                        max_import_workers: None,
                        max_analysis_workers: None,
                    },
                },
                &self.tasks,
                Arc::new(StructureRunCapabilityPort::ordinary()),
            )
            .unwrap()
    }

    fn state(&self, job: &ImportAcceptance) -> RunState {
        StructureRunRepo::new(&self.connection)
            .get(&domain::structure::RunKey {
                case_id: self.id.0.clone(),
                run_id: job.reference.run_id.clone(),
            })
            .unwrap()
            .unwrap()
            .state
    }
}

#[test]
fn a_conflicting_image_waits_while_a_disjoint_image_runs_and_the_waiter_can_cancel() {
    let mut case = Case::new();
    let first = case.root.path().join("first.raw");
    let alias = case.root.path().join("alias.raw");
    let second = case.root.path().join("second.raw");
    std::fs::write(&first, testing::builders::linux_root_ext4_image()).unwrap();
    std::fs::hard_link(&first, &alias).unwrap();
    std::fs::write(&second, testing::builders::linux_root_ext4_image()).unwrap();
    let held = acquire_import_group_slot(&case.id.0, &AtomicBool::new(false)).unwrap();
    let a = case.start("a", &first);
    let b = case.start("b", &alias);
    let c = case.start("c", &second);
    assert_eq!(case.start("a", &first).job_id, a.job_id);
    assert_eq!(case.tasks.task_count(), 3);
    for job in [&a, &b, &c] {
        assert_eq!(case.state(job), RunState::Queued);
    }
    drop(held);
    let deadline = Instant::now() + Duration::from_secs(30);
    let parallel = source_kernel::resources::default_cpu_budget() > 1;
    loop {
        let (left, right) = (case.state(&a), case.state(&c));
        assert_eq!(case.state(&b), RunState::Queued);
        if left == RunState::Running && (!parallel || right == RunState::Running) {
            break;
        }
        assert!(Instant::now() < deadline && !left.is_terminal() && !right.is_terminal());
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(case.tasks.cancel(&b.job_id.0));
    case.tasks
        .wait_task(&b.job_id.0, Duration::from_secs(5))
        .unwrap()
        .unwrap();
    assert_eq!(case.state(&b), RunState::Cancelled);
    for job in [&a, &c] {
        case.tasks
            .wait_task(&job.job_id.0, Duration::from_secs(90))
            .unwrap()
            .unwrap();
        assert_eq!(case.state(job), RunState::Succeeded);
    }
    assert_eq!(
        DataSourceRepo::new(&case.connection)
            .find_by_case(&case.id)
            .unwrap()
            .len(),
        2
    );
    assert_eq!(case.tasks.task_count(), 0);
}

#[test]
fn retirement_settles_all_deferred_imports_before_the_case_lease_is_released() {
    let mut case = Case::new();
    let path = case.root.path().join("queued.raw");
    std::fs::write(&path, testing::builders::linux_root_ext4_image()).unwrap();
    let held = acquire_import_group_slot(&case.id.0, &AtomicBool::new(false)).unwrap();
    let jobs = (0..6)
        .map(|i| case.start(&format!("job-{i}"), &path))
        .collect::<Vec<_>>();
    let outcomes = case
        .tasks
        .retire_case_and_drain(&case.id.0, Duration::from_secs(10));
    assert_eq!(outcomes.len(), jobs.len());
    for (_, result) in outcomes {
        result.unwrap();
    }
    for job in &jobs {
        assert_eq!(case.state(job), RunState::Cancelled);
    }
    assert_eq!(case.tasks.task_count(), 0);
    assert!(DataSourceRepo::new(&case.connection)
        .find_by_case(&case.id)
        .unwrap()
        .is_empty());
    drop(held);
}

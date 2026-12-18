#[path = "support/import_manifest_isolation.rs"]
mod fixture;
#[path = "import_result_recovery/missing_store.rs"]
mod missing_store;
#[path = "support/resource_admission_log.rs"]
mod resource_admission_log;

use app_services::{cases, import::StructureRunCapabilityPort, tasks};
use domain::{
    structure::{RunRecoveryCode, RunRecoveryStage, RunState},
    structure_query::{RetryRunRequest, RunScope},
};
use persistence_sqlite::repositories::{JobRepo, StructureLifecycleRepo, StructureRunRepo};
use source_kernel::task_runtime::TaskManager;
use std::sync::{atomic::AtomicBool, Arc};
use structure_runtime::runs::{
    execute_structure_run, StructureRunControlService, StructureRunExecution,
};

#[test]
fn missing_a_result_does_not_block_case_open_or_publish_b() {
    let mut fixture = fixture::Fixture::new();
    let a = fixture
        .submit_single("result-a")
        .unwrap()
        .run
        .registration
        .owner;
    let b = fixture
        .submit_single("result-b")
        .unwrap()
        .run
        .registration
        .owner;
    execute_unpublished(&mut fixture, &a);
    execute_unpublished(&mut fixture, &b);
    let missing =
        persistence_sqlite::test_fixtures::remove_run_output_checkpoint(&fixture.connection, &a)
            .unwrap();
    let reopened = cases::open_case(&fixture.active.case_root)
        .expect("one missing Run output must not prevent opening the case");
    assert_eq!(reopened.meta.id, fixture.active.meta.id);
    let lifecycle = StructureLifecycleRepo::new(&fixture.connection);
    assert_ne!(
        lifecycle.get_publication(&a).unwrap().map(|p| p.status),
        Some("published".into())
    );
    assert_eq!(
        lifecycle.get_publication(&b).unwrap().unwrap().status,
        "published"
    );
    let a_job = JobRepo::new(&fixture.connection)
        .find_by_id(&fixture.job(&a))
        .unwrap()
        .unwrap();
    let b_job = JobRepo::new(&fixture.connection)
        .find_by_id(&fixture.job(&b))
        .unwrap()
        .unwrap();
    assert_eq!(a_job.status, "failed");
    assert!(a_job.detail.contains("result"), "{}", a_job.detail);
    assert_eq!(b_job.status, "completed");
    let failure = StructureRunRepo::new(&fixture.connection)
        .recovery_failure(&a)
        .unwrap()
        .unwrap();
    assert_eq!(failure.stage, RunRecoveryStage::Publication);
    assert_eq!(failure.code, RunRecoveryCode::ResultMissing);
    let summary = structure_runtime::runs::StructureRunQueryService::new()
        .get_run(
            &reopened,
            &domain::structure_query::RunRequest {
                case_id: a.key.case_id.clone(),
                run_id: a.key.run_id.clone(),
            },
        )
        .unwrap();
    assert_eq!(summary.recovery_failure, Some(failure.clone()));
    assert_eq!(a_job.detail, failure.message());
    // Purpose checks use a real successful attempt, whose actual file results exist.
    let controls =
        persistence_sqlite::repositories::StructureRunControlRepo::new(&fixture.connection);
    persistence_sqlite::test_fixtures::seed_execution_resume_request(
        &fixture.connection,
        &a,
        "existing-execution-key",
    )
    .unwrap();
    assert!(controls
        .publication_retry_request(&a.key, "existing-execution-key")
        .unwrap()
        .is_none());
    assert!(matches!(
        controls.bind_publication_retry(&a, "existing-execution-key"),
        Err(persistence_sqlite::repositories::RunControlError::Conflict)
    ));
    controls
        .bind_publication_retry(&a, "recover-original-a")
        .unwrap();
    controls
        .bind_publication_retry(&a, "recover-original-a")
        .unwrap();
    assert_eq!(
        controls
            .publication_retry_request(&a.key, "recover-original-a")
            .unwrap(),
        Some(a.clone())
    );
    assert!(controls
        .resumed_request(&a.key, "recover-original-a")
        .unwrap()
        .is_none());
    assert!(matches!(
        controls.resume_completed(&a, "recover-original-a"),
        Err(persistence_sqlite::repositories::RunControlError::Conflict)
    ));
    let mut wrong = a.clone();
    wrong.owner_id = "not-original-owner".into();
    assert!(controls
        .bind_publication_retry(&wrong, "foreign-owner")
        .is_err());
    assert_catalog_bytes(&fixture, &b);
    assert_eq!(
        persistence_sqlite::test_fixtures::run_job_binding_count(&fixture.connection).unwrap(),
        (2, 2)
    );
    missing.restore(&fixture.connection).unwrap();
    let service = StructureRunControlService::new(
        Arc::new(TaskManager::new()),
        Arc::new(StructureRunCapabilityPort::ordinary()),
    );
    let request = RetryRunRequest {
        regenerate_attempt_id: None,
        case_id: a.key.case_id.clone(),
        run_id: a.key.run_id.clone(),
        client_request_key: "recover-original-a".into(),
        scope: RunScope::Run,
    };
    let restored = service.retry(&reopened, &request).unwrap();
    assert_eq!(restored.attempt_id, a.attempt_id);
    assert_eq!(restored.run_id, a.key.run_id);
    assert_eq!(restored.state, RunState::Succeeded);
    assert_eq!(service.retry(&reopened, &request).unwrap(), restored);
    let mut unrelated_request = request.clone();
    unrelated_request.client_request_key = "another-unbound-key".into();
    assert!(service.retry(&reopened, &unrelated_request).is_err());
    assert!(StructureRunRepo::new(&fixture.connection)
        .recovery_failure(&a)
        .unwrap()
        .is_none());
    assert_eq!(
        JobRepo::new(&fixture.connection)
            .find_by_id(&fixture.job(&a))
            .unwrap()
            .unwrap()
            .status,
        "completed"
    );
    assert_eq!(
        persistence_sqlite::test_fixtures::run_job_binding_count(&fixture.connection).unwrap(),
        (2, 2)
    );
    assert_catalog_bytes(&fixture, &a);
}

#[test]
fn failed_manifest_run_and_job_are_settled_by_one_recovery_owner() {
    let mut fixture = fixture::Fixture::new();
    let failed = fixture.failed_collection(true);
    cases::open_case(&fixture.active.case_root).unwrap();
    let run = StructureRunRepo::new(&fixture.connection)
        .get(&failed.key)
        .unwrap()
        .unwrap();
    assert_eq!(
        run.state,
        RunState::Interrupted,
        "blocked Run needs an executable retry state"
    );
    let before = JobRepo::new(&fixture.connection)
        .find_by_id(&fixture.job(&failed))
        .unwrap()
        .unwrap();
    assert_eq!(before.status, "failed");
    assert!(before.detail.contains("manifest"), "{}", before.detail);
    tasks::recover_interrupted_jobs(&fixture.connection).unwrap();
    let after = JobRepo::new(&fixture.connection)
        .find_by_id(&fixture.job(&failed))
        .unwrap()
        .unwrap();
    let run = StructureRunRepo::new(&fixture.connection)
        .get(&failed.key)
        .unwrap()
        .unwrap();
    let handoff = fixture.handoff(&failed);
    std::fs::write(
        fixture.manifest_path(&handoff.import_set_id),
        handoff.manifest_payload.as_bytes(),
    )
    .unwrap();
    let tasks = Arc::new(TaskManager::new());
    let service = StructureRunControlService::new(
        tasks.clone(),
        Arc::new(StructureRunCapabilityPort::ordinary()),
    );
    let retried = service
        .retry(
            &fixture.active,
            &RetryRunRequest {
                regenerate_attempt_id: None,
                case_id: failed.key.case_id.clone(),
                run_id: failed.key.run_id.clone(),
                scope: RunScope::Run,
                client_request_key: "retry-original-prep".into(),
            },
        )
        .unwrap();
    assert_eq!(retried.run_id, failed.key.run_id);
    assert_ne!(retried.attempt_id, run.registration.owner.attempt_id);
    assert_eq!(
        persistence_sqlite::test_fixtures::run_job_binding_count(&fixture.connection).unwrap(),
        (1, 1)
    );
    assert_eq!(
        tasks.wait_task(&fixture.job(&failed).0, std::time::Duration::from_secs(60)),
        Some(Ok(()))
    );
    let final_run = StructureRunRepo::new(&fixture.connection)
        .get(&failed.key)
        .unwrap()
        .unwrap();
    assert_eq!(final_run.state, RunState::Succeeded);
    assert_catalog_bytes(&fixture, &final_run.registration.owner);
    assert_eq!((after.status, after.detail), (before.status, before.detail));
}

fn execute_unpublished(fixture: &mut fixture::Fixture, owner: &domain::structure::RunOwner) {
    let state = execute_structure_run(StructureRunExecution {
        connection: &mut fixture.connection,
        case_root: &fixture.active.case_root,
        active_case_id: &fixture.active.meta.id,
        owner,
        cancel: &Arc::new(AtomicBool::new(false)),
        capabilities: &StructureRunCapabilityPort::ordinary(),
    })
    .unwrap();
    assert_eq!(state, RunState::Succeeded);
    assert!(StructureLifecycleRepo::new(&fixture.connection)
        .get_publication(owner)
        .unwrap()
        .is_none());
}

fn assert_catalog_bytes(fixture: &fixture::Fixture, owner: &domain::structure::RunOwner) {
    let cancel = Arc::new(AtomicBool::new(false));
    let run = StructureRunRepo::new(&fixture.connection)
        .get(&owner.key)
        .unwrap()
        .unwrap();
    let source_id = run.registration.request.payload["importOptions"]["sources"][0]["sourceId"]
        .as_str()
        .unwrap();
    let source = domain::DataSourceId(source_id.to_string());
    let (revision, content) =
        persistence_sqlite::repositories::SourceRevisionRepo::new(&fixture.connection)
            .current(&fixture.active.meta.id.0, &source.0)
            .unwrap();
    let capture =
        domain::structure::SourceCaptureRef::new(revision.clone(), content.acquisition_id).unwrap();
    let result = import_core::catalog::published_catalog_result(
        &fixture.connection,
        &fixture.active.case_root,
        &capture,
        &cancel,
    )
    .unwrap();
    let mut namespace = result
        .namespace
        .unwrap()
        .open(&fixture.active.case_root)
        .unwrap();
    let mut entries = Vec::new();
    let mut cursor = None;
    loop {
        let page = namespace.page(cursor.as_deref()).unwrap();
        entries.extend(page.entries);
        cursor = page.next_cursor;
        if cursor.is_none() {
            assert!(page.eof_witness.is_some());
            break;
        }
    }
    let files = entries
        .iter()
        .filter(|entry| entry.is_file())
        .collect::<Vec<_>>();
    assert_eq!(files.len(), 4);
    let scope = evidence_access::source_runtime::acquire_catalog_scope(
        &fixture.connection,
        &fixture.active.case_root,
        &revision,
    )
    .unwrap();
    let mut reader = evidence_access::file_service::SourceReadSession::open_bound(
        &fixture.active.case_root,
        scope,
    )
    .unwrap();
    let original = std::fs::read(fixture::Fixture::sample()).unwrap();
    for (path, block, length) in [
        ("README.TXT", 30, 8192),
        ("报告.TXT", 34, 4096),
        ("REPORT/SUMMARY.TXT", 31, 4096),
        ("REPORT/DATA/VALUES.BIN", 32, 2048),
    ] {
        let entry = files
            .iter()
            .find(|entry| entry.path.ends_with(path))
            .unwrap();
        let bytes = reader
            .with_context(|context| {
                context.read_extraction_chunk_by_id(&entry.id, 0, length as u32 + 1)
            })
            .unwrap();
        assert_eq!(
            bytes,
            original[block * 2048..block * 2048 + length],
            "{path}"
        );
    }
}

#[test]
fn recovery_diagnosis_write_failure_is_a_case_error_and_rolls_back_job_projection() {
    let mut fixture = fixture::Fixture::new();
    let a = fixture
        .submit_single("fatal-result-a")
        .unwrap()
        .run
        .registration
        .owner;
    execute_unpublished(&mut fixture, &a);
    let _removed =
        persistence_sqlite::test_fixtures::remove_run_output_checkpoint(&fixture.connection, &a)
            .unwrap();
    persistence_sqlite::test_fixtures::reject_run_recovery_write(&fixture.connection).unwrap();
    let before = JobRepo::new(&fixture.connection)
        .find_by_id(&fixture.job(&a))
        .unwrap()
        .unwrap();
    assert!(structure_runtime::runs::recover_case_runs(
        &mut fixture.connection,
        &fixture.active.case_root,
        &fixture.active.meta.id.0
    )
    .is_err());
    assert!(StructureRunRepo::new(&fixture.connection)
        .recovery_failure(&a)
        .unwrap()
        .is_none());
    let after = JobRepo::new(&fixture.connection)
        .find_by_id(&fixture.job(&a))
        .unwrap()
        .unwrap();
    assert_eq!((after.status, after.detail), (before.status, before.detail));
}

#[test]
fn ordinary_successful_run_cannot_use_publication_recovery_without_a_bound_request() {
    let mut fixture = fixture::Fixture::new();
    let owner = fixture
        .submit_single("ordinary-success")
        .unwrap()
        .run
        .registration
        .owner;
    fixture.execute_and_check_catalog(&owner);
    let service = StructureRunControlService::new(
        Arc::new(TaskManager::new()),
        Arc::new(StructureRunCapabilityPort::ordinary()),
    );
    assert!(service
        .retry(
            &fixture.active,
            &RetryRunRequest {
                regenerate_attempt_id: None,
                case_id: owner.key.case_id.clone(),
                run_id: owner.key.run_id.clone(),
                scope: RunScope::Run,
                client_request_key: "not-a-recovery".into()
            }
        )
        .is_err());
    assert_eq!(
        persistence_sqlite::test_fixtures::run_job_binding_count(&fixture.connection).unwrap(),
        (1, 1)
    );
}

#[test]
fn a_prepared_invalid_result_is_isolated_and_repaired_in_its_original_attempt() {
    resource_admission_log::init();
    use persistence_sqlite::test_fixtures::{
        allow_job_completion, corrupt_run_outcome, reject_job_completion, RunOutcomeFault,
    };
    for fault in [
        RunOutcomeFault::Schema,
        RunOutcomeFault::Digest,
        RunOutcomeFault::Json,
    ] {
        let mut f = fixture::Fixture::new();
        let a = f
            .submit_single("prepared-a")
            .unwrap()
            .run
            .registration
            .owner;
        let b = f
            .submit_single("prepared-b")
            .unwrap()
            .run
            .registration
            .owner;
        execute_unpublished(&mut f, &a);
        execute_unpublished(&mut f, &b);
        reject_job_completion(&f.connection).unwrap();
        let job = f.job(&a);
        let error = structure_runtime::runs::publish_job_outcome(
            &mut f.connection,
            &f.active.case_root,
            &a,
            &job,
            RunState::Succeeded,
        )
        .unwrap_err();
        assert!(matches!(
            error,
            structure_runtime::runs::StructureRunControlError::Import(_)
        ));
        allow_job_completion(&f.connection).unwrap();
        assert_eq!(
            StructureLifecycleRepo::new(&f.connection)
                .get_publication(&a)
                .unwrap()
                .unwrap()
                .status,
            "prepared"
        );
        let damaged = corrupt_run_outcome(&f.connection, &a, fault).unwrap();
        structure_runtime::runs::recover_case_runs(
            &mut f.connection,
            &f.active.case_root,
            &f.active.meta.id.0,
        )
        .unwrap();
        let lifecycle = StructureLifecycleRepo::new(&f.connection);
        assert_eq!(
            lifecycle.get_publication(&a).unwrap().unwrap().status,
            "failed"
        );
        assert_eq!(
            lifecycle.get_publication(&b).unwrap().unwrap().status,
            "published"
        );
        let reason = StructureRunRepo::new(&f.connection)
            .recovery_failure(&a)
            .unwrap()
            .unwrap();
        assert_eq!(reason.stage, RunRecoveryStage::Publication);
        assert_eq!(reason.code, RunRecoveryCode::ResultInvalid);
        let service = StructureRunControlService::new(
            Arc::new(TaskManager::new()),
            Arc::new(StructureRunCapabilityPort::ordinary()),
        );
        let request = RetryRunRequest {
            regenerate_attempt_id: None,
            case_id: a.key.case_id.clone(),
            run_id: a.key.run_id.clone(),
            client_request_key: "repair-prepared".into(),
            scope: RunScope::Run,
        };
        assert!(matches!(
            service.retry(&f.active, &request),
            Err(structure_runtime::runs::StructureRunControlError::Recovery(
                _
            ))
        ));
        assert_eq!(
            persistence_sqlite::test_fixtures::run_job_binding_count(&f.connection).unwrap(),
            (2, 2)
        );
        damaged.restore(&f.connection).unwrap();
        let result = service.retry(&f.active, &request).unwrap();
        assert_eq!(result.attempt_id, a.attempt_id);
        assert_eq!(service.retry(&f.active, &request).unwrap(), result);
        assert_eq!(
            StructureLifecycleRepo::new(&f.connection)
                .get_publication(&a)
                .unwrap()
                .unwrap()
                .status,
            "published"
        );
        assert!(StructureRunRepo::new(&f.connection)
            .recovery_failure(&a)
            .unwrap()
            .is_none());
        assert_catalog_bytes(&f, &a);
        assert_catalog_bytes(&f, &b);
    }
}

#[test]
fn a_case_job_projection_database_failure_is_fatal_after_preparation() {
    let mut f = fixture::Fixture::new();
    let owner = f
        .submit_single("fatal-job-projection")
        .unwrap()
        .run
        .registration
        .owner;
    execute_unpublished(&mut f, &owner);
    persistence_sqlite::test_fixtures::reject_job_completion(&f.connection).unwrap();
    assert!(structure_runtime::runs::recover_case_runs(
        &mut f.connection,
        &f.active.case_root,
        &f.active.meta.id.0
    )
    .is_err());
    assert!(StructureRunRepo::new(&f.connection)
        .recovery_failure(&owner)
        .unwrap()
        .is_none());
    assert_eq!(
        StructureLifecycleRepo::new(&f.connection)
            .get_publication(&owner)
            .unwrap()
            .unwrap()
            .status,
        "prepared"
    );
}

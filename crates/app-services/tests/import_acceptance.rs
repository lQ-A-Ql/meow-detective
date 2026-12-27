#[path = "support/import_acceptance.rs"]
mod fixture;

use app_services::import::ImportService;
use fixture::Fixture;

#[test]
fn accepted_multi_image_request_returns_original_identity_when_manifest_preparation_fails() {
    let fixture = Fixture::new(true);
    let request = fixture.request("accepted-but-preparation-failed");
    let accepted = fixture.submit(request.clone());
    assert!(!accepted.replayed);
    let (owner, job) = fixture.binding(&request.client_request_key);
    assert_eq!(accepted.owner, owner);
    assert_eq!(accepted.job_id, job);
    assert_eq!(fixture.counts(), (1, 1, 1));
    let handoff = fixture.handoff(&owner);
    assert_eq!(handoff.status, "failed");
    assert!(!handoff.manifest_payload.is_empty());
    fixture.assert_unpublished(&accepted);
    assert_eq!(
        std::fs::read(fixture.active.case_root.join("import-sets")).unwrap(),
        b"preserve blocking parent"
    );
    let replay = fixture.submit(request);
    assert!(replay.replayed);
    assert_eq!(replay.preparation_failure, accepted.preparation_failure);
    assert_eq!(replay.owner, owner);
    assert_eq!(replay.job_id, job);
    assert_eq!(fixture.handoff(&owner), handoff);
    assert_eq!(fixture.counts(), (1, 1, 1));
    fixture.assert_unpublished(&replay);
}

#[test]
fn unknown_response_replays_one_request_but_explicit_new_operation_gets_a_new_job() {
    let fixture = Fixture::new(false);
    let request = fixture.request("unknown-response");
    let discarded = fixture.submit(request.clone());
    let accepted_owner = discarded.owner.clone();
    let accepted_job = discarded.job_id.clone();
    drop(discarded); // The caller never receives this accepted response.
    let replay = fixture.submit(request.clone());
    assert!(replay.replayed);
    assert_eq!(replay.owner, accepted_owner);
    assert_eq!(replay.job_id, accepted_job);
    assert_eq!(fixture.counts(), (1, 1, 1));
    let mut changed = request.clone();
    changed.settings.max_import_workers = Some(2);
    assert!(matches!(
        ImportService::new().submit(&fixture.active, changed),
        Err(app_services::import::ImportError::Import(
            structure_runtime::intake::StructureImportError::InputSettings
        ))
    ));
    assert_eq!(fixture.counts(), (1, 1, 1));
    let next = fixture.submit(fixture.request("explicit-new-operation"));
    assert!(!next.replayed);
    assert_ne!(next.owner.key.run_id, accepted_owner.key.run_id);
    assert_ne!(next.job_id, accepted_job);
    assert_eq!(fixture.counts(), (2, 2, 2));
    let handoff = fixture.handoff(&accepted_owner);
    assert_eq!(handoff.status, "written");
    assert_eq!(
        fixture.binding("unknown-response"),
        (accepted_owner, accepted_job)
    );
}

#[test]
fn accepted_preparation_failure_start_returns_original_receipt_without_scheduling() {
    let mut fixture = Fixture::new(true);
    let request = fixture.request("failed-start-acceptance");
    let accepted = fixture.submit(request.clone());
    fixture.assert_unpublished(&accepted);
    let tasks = source_kernel::task_runtime::TaskManager::new();
    for _ in 0..2 {
        let receipt = ImportService::new()
            .start(
                &mut fixture.writer,
                &fixture.active.meta.id,
                request.clone(),
                &tasks,
                std::sync::Arc::new(app_services::import::StructureRunCapabilityPort::ordinary()),
            )
            .expect("already accepted preparation failure is a receipt, not an admission error");
        assert_eq!(receipt.job_id, accepted.job_id);
        assert_eq!(receipt.reference.case_id, accepted.owner.key.case_id);
        assert_eq!(receipt.reference.run_id, accepted.owner.key.run_id);
        assert_eq!(receipt.reference.attempt_id, accepted.owner.attempt_id);
        assert_eq!(
            receipt.reference.state,
            domain::structure::RunState::Interrupted
        );
        assert_eq!(receipt.preparation_failure, accepted.preparation_failure);
        assert_eq!(tasks.task_count(), 0);
        assert!(!tasks.is_running(&accepted.job_id.0));
        assert_eq!(fixture.counts(), (1, 1, 1));
        fixture.assert_unpublished(&accepted);
    }
}

#[test]
fn preparation_database_failure_is_not_returned_as_accepted() {
    let fixture = Fixture::new(true);
    let plan = source_reconstruction::cluster_service::plan_linux_evidence_set_import(
        &fixture.images,
        None,
    )
    .unwrap();
    let job = persistence_sqlite::repositories::JobRepo::new(&fixture.writer)
        .create(&fixture.active.meta.id.0, "Import test")
        .unwrap();
    let mut initial_writer =
        persistence_sqlite::CaseWriteSession::open_existing(&fixture.active.db_path()).unwrap();
    let initial = structure_runtime::intake::submit_structure_import(
        structure_runtime::intake::StructureImportRequest {
            connection: &mut initial_writer,
            case_root: &fixture.active.case_root,
            case_id: &fixture.active.meta.id,
            job_id: &job,
            client_request_key: "control-prepare-database-failure",
            sources: plan.member_import_configs().unwrap(),
            evidence_set: Some(&plan),
            analysis_mode: import_core::processing::ImportAnalysisMode::MetadataOnly,
            max_import_workers: Some(1),
            max_analysis_workers: Some(1),
        },
    );
    assert!(matches!(
        initial,
        Err(structure_runtime::intake::StructureImportError::Manifest(_))
    ));
    let run = persistence_sqlite::repositories::StructureRunRepo::new(&fixture.writer)
        .find_by_job(&job.0)
        .unwrap()
        .unwrap();
    assert_eq!(run.state, domain::structure::RunState::Queued);
    let owner = run.registration.owner.clone();
    let handoff = fixture.handoff(&owner);
    assert_eq!(handoff.status, "failed");
    let mut readonly = persistence_sqlite::test_fixtures::open_read_only_import_cancellation_case(
        &fixture.active.db_path(),
    )
    .unwrap();
    let result = structure_runtime::intake::prepare_accepted_import(
        &mut readonly,
        &fixture.active.case_root,
        persistence_sqlite::repositories::RunCreation {
            created: false,
            run,
        },
    );
    assert!(matches!(
        result,
        Err(structure_runtime::intake::StructureImportError::Database(_))
            | Err(structure_runtime::intake::StructureImportError::RunStorage(
                persistence_sqlite::repositories::RunRepoError::Database(_)
            )),
    ));
    let repository = persistence_sqlite::repositories::StructureRunRepo::new(&fixture.writer);
    assert_eq!(
        repository.get(&owner.key).unwrap().unwrap().state,
        domain::structure::RunState::Queued
    );
    assert!(repository.recovery_failure(&owner).unwrap().is_none());
    assert_eq!(fixture.handoff(&owner), handoff);
    assert_eq!(
        std::fs::read(fixture.active.case_root.join("import-sets")).unwrap(),
        b"preserve blocking parent"
    );
    assert_eq!(fixture.counts(), (1, 1, 1));
}
#[test]
fn accepted_preparation_failure_can_cancel_its_empty_original_attempt_without_publication() {
    use domain::{
        structure::RunState,
        structure_query::{CancelRunRequest, RunScope},
    };
    use persistence_sqlite::repositories::{JobRepo, StructureRunRepo};
    use source_kernel::task_runtime::TaskManager;
    use std::sync::Arc;
    use structure_runtime::runs::StructureRunControlService;

    let f = Fixture::new(true);
    let accepted = f.submit(f.request("cancel-accepted-preparation"));
    let query = structure_runtime::runs::StructureRunQueryService::new();
    let query_request = domain::structure_query::RunRequest {
        case_id: accepted.owner.key.case_id.clone(),
        run_id: accepted.owner.key.run_id.clone(),
    };
    let before = query.get_run(&f.active, &query_request).unwrap();
    assert!(before.can_cancel);
    assert_eq!(before.reference.attempt_id, accepted.owner.attempt_id);
    assert_eq!(accepted.state, RunState::Interrupted);
    assert!(accepted.preparation_failure.is_some());
    let tasks = Arc::new(TaskManager::new());
    let controls = StructureRunControlService::new(
        tasks.clone(),
        Arc::new(app_services::import::StructureRunCapabilityPort::ordinary()),
    );
    let cancel = CancelRunRequest {
        case_id: accepted.owner.key.case_id.clone(),
        run_id: accepted.owner.key.run_id.clone(),
        scope: RunScope::Run,
    };
    for _ in 0..2 {
        let response = controls.cancel(&f.active, &cancel).unwrap();
        assert_eq!(response.reference.state, RunState::Cancelled);
        assert_eq!(response.reference.attempt_id, accepted.owner.attempt_id);
        assert!(!response.can_cancel);
        assert_ne!(response.query_version, before.query_version);
        assert!(response.recovery_failure.is_none());
        assert_eq!(tasks.task_count(), 0);
    }
    let run = StructureRunRepo::new(&f.writer)
        .get(&accepted.owner.key)
        .unwrap()
        .unwrap();
    assert_eq!(run.registration.owner, accepted.owner);
    assert_eq!(run.registration.job_id, Some(accepted.job_id.0.clone()));
    assert_eq!(
        JobRepo::new(&f.writer)
            .find_by_id(&accepted.job_id)
            .unwrap()
            .unwrap()
            .status,
        "cancelled"
    );
    let queried_after = query.get_run(&f.active, &query_request).unwrap();
    assert!(!queried_after.can_cancel);
    assert_eq!(
        queried_after.reference.attempt_id,
        before.reference.attempt_id
    );
    assert_eq!(f.counts(), (1, 1, 1));
    let lifecycle = persistence_sqlite::repositories::StructureLifecycleRepo::new(&f.writer);
    assert!(lifecycle
        .get_publication(&accepted.owner)
        .unwrap()
        .is_none());
    assert!(lifecycle.get_outcome(&accepted.owner).unwrap().is_none());
    assert_eq!(
        std::fs::read(f.active.case_root.join("import-sets")).unwrap(),
        b"preserve blocking parent"
    );
    let reopened = app_services::cases::open_case(&f.active.case_root).unwrap();
    assert_eq!(
        controls.cancel(&reopened, &cancel).unwrap().reference.state,
        RunState::Cancelled
    );
    let replay = ImportService::new()
        .submit(&reopened, f.request("cancel-accepted-preparation"))
        .unwrap();
    assert_eq!(replay.owner, accepted.owner);
    assert_eq!(replay.job_id, accepted.job_id);
    assert_eq!(replay.state, RunState::Cancelled);
    assert!(replay.preparation_failure.is_none());
}

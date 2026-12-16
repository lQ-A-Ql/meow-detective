#[path = "support/import_manifest_pagination.rs"]
mod pagination;
#[path = "support/import_manifest_isolation.rs"]
mod support;

use domain::structure::RunState;
use persistence_sqlite::repositories::{JobRepo, StructureLifecycleRepo, StructureRunRepo};
use structure_runtime::structure_run_control_service::recover_case_runs;
use support::Fixture;

#[test]
fn failed_multi_image_handoff_does_not_block_single_image_submission_replay_or_completion() {
    for mismatch in [false, true] {
        let mut fixture = Fixture::new();
        let failed = fixture.failed_collection(mismatch);
        let original = fixture.handoff(&failed);
        assert_eq!(original.status, "failed");
        let single = fixture.submit_single("single-b").unwrap();
        let replay = fixture.submit_single("single-b").unwrap();
        assert!(single.created);
        assert!(!replay.created);
        assert_eq!(single.run.registration.owner, replay.run.registration.owner);
        assert_eq!(
            single.run.registration.job_id,
            replay.run.registration.job_id
        );
        assert_eq!(
            single.run.registration.request.payload,
            replay.run.registration.request.payload
        );
        assert_eq!(fixture.handoff(&failed), original);
        fixture.execute_and_check_catalog(&single.run.registration.owner);
        assert_eq!(fixture.handoff(&failed), original);
        if mismatch {
            assert_eq!(
                std::fs::read(fixture.manifest_path(&original.import_set_id)).unwrap(),
                b"foreign manifest must survive"
            );
        }
    }
}

#[test]
fn worker_start_and_case_recovery_ignore_an_unrelated_failed_manifest() {
    let mut fixture = Fixture::new();
    let single = fixture.submit_single("single-before-a").unwrap();
    let failed = fixture.failed_collection(true);
    fixture.execute_and_check_catalog(&single.run.registration.owner);
    assert_eq!(fixture.handoff(&failed).status, "failed");
    assert_eq!(
        recover_case_runs(
            &mut fixture.connection,
            &fixture.active.case_root,
            &fixture.active.meta.id.0
        )
        .unwrap(),
        0
    );
    assert_eq!(
        StructureRunRepo::new(&fixture.connection)
            .get(&failed.key)
            .unwrap()
            .unwrap()
            .state,
        RunState::Queued
    );
    assert_eq!(fixture.handoff(&failed).status, "failed");
    assert_eq!(
        StructureRunRepo::new(&fixture.connection)
            .get(&single.run.registration.owner.key)
            .unwrap()
            .unwrap()
            .state,
        RunState::Succeeded
    );
    assert_eq!(
        JobRepo::new(&fixture.connection)
            .find_by_id(&fixture.job(&single.run.registration.owner))
            .unwrap()
            .unwrap()
            .status,
        "completed"
    );
    assert!(StructureLifecycleRepo::new(&fixture.connection)
        .get_publication(&single.run.registration.owner)
        .unwrap()
        .is_some());
}

#[test]
fn own_failed_handoff_recovers_exact_original_payload_after_matching_crash_retry() {
    let mut fixture = Fixture::new();
    let owner = fixture.failed_collection(true);
    let before = fixture.handoff(&owner);
    std::fs::write(
        fixture.manifest_path(&before.import_set_id),
        before.manifest_payload.as_bytes(),
    )
    .unwrap();
    let recovered = structure_runtime::structure_import_service::recover_run_manifest(
        &fixture.connection,
        &fixture.active.case_root,
        &owner.key,
    )
    .unwrap();
    assert_eq!(
        recovered,
        structure_runtime::structure_import_service::ManifestRecoveryState::Recovered
    );
    let after = fixture.handoff(&owner);
    assert_eq!(after.status, "written");
    assert_eq!(after.manifest_payload, before.manifest_payload);
    assert_eq!(after.manifest_sha256, before.manifest_sha256);
    assert_eq!(after.import_set_id, before.import_set_id);
    assert_eq!(
        std::fs::read(fixture.manifest_path(&after.import_set_id)).unwrap(),
        before.manifest_payload.as_bytes()
    );
    assert!(persistence_sqlite::test_fixtures::manifest_handoff_error(
        &fixture.connection,
        &owner.key
    )
    .unwrap()
    .is_none());
}

#[test]
fn bulk_manifest_recovery_reports_each_failure_and_still_recovers_later_handoffs() {
    use structure_runtime::structure_import_service::{
        recover_pending_manifests, ManifestRecoveryFailure, ManifestRecoveryState,
    };
    let mut fixture = Fixture::new();
    let owner = fixture.failed_collection(true);
    let blocked = fixture.handoff(&owner);
    let single = fixture.submit_single("other-single").unwrap();
    let other = &single.run.registration.owner;
    StructureLifecycleRepo::new(&fixture.connection)
        .insert_manifest(
            &other.key.case_id,
            &other.key.run_id,
            &blocked.import_set_id,
            "linux-evidence-set-manifest-v2",
            &blocked.manifest_payload,
            &blocked.manifest_sha256,
        )
        .unwrap();
    let later = fixture.failed_collection_named("recoverable-c", true);
    let later_handoff = fixture.handoff(&later);
    std::fs::write(
        fixture.manifest_path(&later_handoff.import_set_id),
        later_handoff.manifest_payload.as_bytes(),
    )
    .unwrap();
    let report = recover_pending_manifests(
        &fixture.connection,
        &fixture.active.case_root,
        &fixture.active.meta.id.0,
    )
    .unwrap();
    assert_eq!(report.failed, 2);
    assert_eq!(report.recovered, 1);
    assert_eq!(report.by_run.len(), 3);
    assert_eq!(
        report.by_run[&later.key.run_id],
        Ok(ManifestRecoveryState::Recovered)
    );
    assert_eq!(
        report.by_run[&owner.key.run_id],
        Err(ManifestRecoveryFailure::DestinationConflict)
    );
    assert_eq!(
        report.by_run[&other.key.run_id],
        Err(ManifestRecoveryFailure::InvalidMembership)
    );
    std::fs::write(
        fixture.manifest_path(&blocked.import_set_id),
        blocked.manifest_payload.as_bytes(),
    )
    .unwrap();
    let report = recover_pending_manifests(
        &fixture.connection,
        &fixture.active.case_root,
        &fixture.active.meta.id.0,
    )
    .unwrap();
    assert_eq!(report.failed, 1);
    assert_eq!(report.recovered, 1);
    assert_eq!(
        report.by_run[&owner.key.run_id],
        Ok(ManifestRecoveryState::Recovered)
    );
    assert_eq!(
        report.by_run[&other.key.run_id],
        Err(ManifestRecoveryFailure::InvalidMembership)
    );
}

#[test]
fn malformed_handoffs_remain_failed_with_sanitized_diagnostics_and_never_write_outside_case() {
    use persistence_sqlite::test_fixtures::{corrupt_manifest_handoff, ManifestHandoffFault};
    use structure_runtime::structure_import_service::{
        recover_run_manifest, ManifestRecoveryFailure, StructureImportError,
    };
    for (fault, expected) in [
        (
            ManifestHandoffFault::InvalidDigest,
            ManifestRecoveryFailure::InvalidPayload,
        ),
        (
            ManifestHandoffFault::InvalidPayload,
            ManifestRecoveryFailure::InvalidPayload,
        ),
        (
            ManifestHandoffFault::ForeignSet,
            ManifestRecoveryFailure::InvalidMembership,
        ),
        (
            ManifestHandoffFault::Missing,
            ManifestRecoveryFailure::MissingHandoff,
        ),
    ] {
        let mut fixture = Fixture::new();
        let owner = fixture.failed_collection(true);
        let before = fixture.handoff(&owner);
        std::fs::remove_file(fixture.manifest_path(&before.import_set_id)).unwrap();
        corrupt_manifest_handoff(&fixture.connection, &owner.key, fault).unwrap();
        let result =
            recover_run_manifest(&fixture.connection, &fixture.active.case_root, &owner.key);
        assert!(
            matches!(result, Err(StructureImportError::Manifest(failure)) if failure == expected)
        );
        if !matches!(fault, ManifestHandoffFault::Missing) {
            assert_eq!(fixture.handoff(&owner).status, "failed");
            let message = persistence_sqlite::test_fixtures::manifest_handoff_error(
                &fixture.connection,
                &owner.key,
            )
            .unwrap()
            .unwrap();
            assert_eq!(message, expected.to_string());
            assert!(!message.contains(fixture.active.case_root.to_str().unwrap()));
        }
        assert!(!fixture.root.path().join("outside").exists());
        let single = fixture.submit_single("single-after-corrupt").unwrap();
        assert!(single.created);
    }
}

#[test]
fn a_manifest_status_database_failure_is_returned_instead_of_a_local_report() {
    let mut fixture = Fixture::new();
    fixture.failed_collection(true);
    persistence_sqlite::test_fixtures::reject_manifest_status_write(&fixture.connection).unwrap();
    let result = structure_runtime::structure_import_service::recover_pending_manifests(
        &fixture.connection,
        &fixture.active.case_root,
        &fixture.active.meta.id.0,
    );
    assert!(matches!(
        result,
        Err(structure_runtime::structure_import_service::StructureImportError::Database(_))
    ));
}

#[test]
fn retry_and_retry_replay_finish_single_image_while_another_handoff_stays_failed() {
    use app_services::structure_run_capabilities::StructureRunCapabilityPort;
    use domain::structure_query::{CancelRunRequest, RetryRunRequest, RunScope};
    use source_kernel::task_runtime::TaskManager;
    use std::{sync::Arc, time::Duration};
    use structure_runtime::structure_run_control_service::StructureRunControlService;
    let mut fixture = Fixture::new();
    let single = fixture.submit_single("retry-single-b").unwrap();
    let failed = fixture.failed_collection(true);
    let original = fixture.handoff(&failed);
    let tasks = Arc::new(TaskManager::new());
    let service = StructureRunControlService::new(
        Arc::clone(&tasks),
        Arc::new(StructureRunCapabilityPort::ordinary()),
    );
    let owner = &single.run.registration.owner;
    service
        .cancel(
            &fixture.active,
            &CancelRunRequest {
                case_id: owner.key.case_id.clone(),
                run_id: owner.key.run_id.clone(),
                scope: RunScope::Run,
            },
        )
        .unwrap();
    let request = RetryRunRequest {
        case_id: owner.key.case_id.clone(),
        run_id: owner.key.run_id.clone(),
        scope: RunScope::Run,
        client_request_key: "retry-b-only".into(),
    };
    let retried = service.retry(&fixture.active, &request).unwrap();
    assert_ne!(retried.attempt_id, owner.attempt_id);
    assert_eq!(
        tasks.wait_task(&fixture.job(owner).0, Duration::from_secs(30)),
        Some(Ok(()))
    );
    let replay = service.retry(&fixture.active, &request).unwrap();
    assert_eq!(replay.attempt_id, retried.attempt_id);
    assert_eq!(replay.state, RunState::Succeeded);
    assert_eq!(fixture.handoff(&failed), original);
    let current = StructureRunRepo::new(&fixture.connection)
        .get(&owner.key)
        .unwrap()
        .unwrap();
    assert_eq!(current.state, RunState::Succeeded);
    assert_eq!(
        JobRepo::new(&fixture.connection)
            .find_by_id(&fixture.job(owner))
            .unwrap()
            .unwrap()
            .status,
        "completed"
    );
    assert_eq!(fixture.handoff(&failed), original);
}

#[test]
fn manifest_creation_never_clobbers_a_competing_writer() {
    use source_reconstruction::cluster_service::write_linux_evidence_set_manifest_payload;
    use std::sync::{Arc, Barrier};
    let mut fixture = Fixture::new();
    let owner = fixture.failed_collection(true);
    let handoff = fixture.handoff(&owner);
    let path = fixture.manifest_path(&handoff.import_set_id);
    assert!(write_linux_evidence_set_manifest_payload(
        &fixture.active.case_root,
        "../outside",
        handoff.manifest_payload.as_bytes(),
    )
    .is_err());
    assert!(!fixture.root.path().join("outside").exists());
    let conflict = b"foreign manifest must survive";
    assert!(write_linux_evidence_set_manifest_payload(
        &fixture.active.case_root,
        &handoff.import_set_id,
        handoff.manifest_payload.as_bytes()
    )
    .is_err());
    assert_eq!(std::fs::read(&path).unwrap(), conflict);
    std::fs::remove_file(&path).unwrap();
    let mut plan = source_reconstruction::cluster_service::plan_linux_evidence_set_import(
        fixture.root.path().join("collection-images-failed-a"),
        None,
    )
    .unwrap();
    plan.import_set_id.clone_from(&handoff.import_set_id);
    plan.import_set_name = "Competing creation".into();
    let competitor = source_reconstruction::cluster_service::render_linux_evidence_set_manifest(
        &fixture.active.case_root,
        &plan,
    )
    .unwrap();
    let payloads = [handoff.manifest_payload.as_bytes().to_vec(), competitor];
    assert_ne!(payloads[0], payloads[1]);
    let barrier = Arc::new(Barrier::new(3));
    let results = std::thread::scope(|scope| {
        let workers = payloads
            .iter()
            .map(|payload| {
                let barrier = Arc::clone(&barrier);
                let root = &fixture.active.case_root;
                let set = &handoff.import_set_id;
                scope.spawn(move || {
                    barrier.wait();
                    write_linux_evidence_set_manifest_payload(root, set, payload)
                })
            })
            .collect::<Vec<_>>();
        barrier.wait();
        workers
            .into_iter()
            .map(|worker| worker.join().unwrap())
            .collect::<Vec<_>>()
    });
    assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
    let durable = std::fs::read(&path).unwrap();
    assert!(payloads.contains(&durable));
    assert_eq!(
        std::fs::read_dir(path.parent().unwrap()).unwrap().count(),
        1
    );
}

#[test]
fn case_recovery_publishes_unrelated_pending_run_without_touching_failed_manifest_owner() {
    let mut fixture = Fixture::new();
    let failed = fixture.failed_collection(true);
    let single = fixture.submit_single("pending-b").unwrap();
    let before = StructureRunRepo::new(&fixture.connection)
        .get(&failed.key)
        .unwrap()
        .unwrap();
    let recovered = recover_case_runs(
        &mut fixture.connection,
        &fixture.active.case_root,
        &fixture.active.meta.id.0,
    )
    .unwrap();
    assert_eq!(recovered, 1);
    let unchanged = StructureRunRepo::new(&fixture.connection)
        .get(&failed.key)
        .unwrap()
        .unwrap();
    assert_eq!(unchanged.state, before.state);
    assert_eq!(unchanged.event_sequence, before.event_sequence);
    assert_eq!(fixture.handoff(&failed).status, "failed");
    let recovered = StructureRunRepo::new(&fixture.connection)
        .get(&single.run.registration.owner.key)
        .unwrap()
        .unwrap();
    assert_eq!(recovered.state, RunState::Interrupted);
    assert_eq!(
        StructureLifecycleRepo::new(&fixture.connection)
            .get_publication(&recovered.registration.owner)
            .unwrap()
            .unwrap()
            .status,
        "published"
    );
    assert_eq!(
        JobRepo::new(&fixture.connection)
            .find_by_id(&fixture.job(&failed))
            .unwrap()
            .unwrap()
            .status,
        "pending"
    );
}

#[test]
fn application_import_replay_ignores_another_runs_failed_handoff() {
    use app_services::import::{ImportRequest, ImportService, ImportSettings, ImportSourceKind};
    let mut fixture = Fixture::new();
    let failed = fixture.failed_collection(true);
    let before = fixture.handoff(&failed);
    let request = ImportRequest {
        client_request_key: "application-single-b".into(),
        source_path: Fixture::sample().to_str().unwrap().into(),
        source_kind: ImportSourceKind::Auto,
        platform: domain::DataSourcePlatform::Linux,
        profile: None,
        settings: ImportSettings {
            analysis_mode: import_core::import_analysis::ImportAnalysisMode::MetadataOnly,
            max_import_workers: Some(1),
            max_analysis_workers: Some(1),
        },
    };
    let service = ImportService::new();
    let first = service.submit(&fixture.active, request.clone()).unwrap();
    let replay = service.submit(&fixture.active, request).unwrap();
    assert!(!first.replayed);
    assert!(replay.replayed);
    assert_eq!(first.job_id, replay.job_id);
    assert_eq!(first.owner, replay.owner);
    assert_eq!(
        JobRepo::new(&fixture.connection)
            .list_recent(10)
            .unwrap()
            .len(),
        2
    );
    fixture.execute_and_check_catalog(&first.owner);
    assert_eq!(fixture.handoff(&failed), before);
}

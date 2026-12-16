use persistence_sqlite::repositories::structure_receipt_repo::StructureReceiptRepo;

use super::*;

#[test]
fn interrupted_confirmation_resumes_original_activities_and_receipts() {
    let fixture = Fixture::new();
    let request = submission(&fixture, false);
    let active = active(&fixture);
    let tasks = Arc::new(TaskManager::new());
    let service = StructureRunControlService::new(
        tasks.clone(),
        Arc::new(StructureRunCapabilityPort::ordinary()),
    );
    let planned = service.plan(&active, &request).unwrap();
    let original = record(&active, &planned.reference.run_id);
    let job = original.registration.job_id.clone().unwrap();
    persistence_sqlite::test_fixtures::app_services::structure::control::set_confirmation_interrupted(
        &*active.write_session().unwrap(), true,
    ).unwrap();
    service
        .start(
            &active,
            &RunRequest {
                case_id: fixture.case_id.0.clone(),
                run_id: planned.reference.run_id.clone(),
            },
        )
        .unwrap();
    assert!(tasks
        .wait_task(&job, Duration::from_secs(30))
        .unwrap()
        .is_err());
    let interrupted = record(&active, &planned.reference.run_id);
    assert_eq!(interrupted.state, RunState::Interrupted);
    let original_receipts = {
        let session = active.write_session().unwrap();
        persistence_sqlite::test_fixtures::app_services::structure::control::set_confirmation_interrupted(
            &*session, false,
        ).unwrap();
        persistence_sqlite::test_fixtures::app_services::structure::control::saved_receipt_bodies(
            &*session,
        )
        .unwrap()
    };
    assert!(!original_receipts.is_empty());
    let retry = RetryRunRequest {
        case_id: fixture.case_id.0.clone(),
        run_id: planned.reference.run_id.clone(),
        scope: RunScope::Run,
        client_request_key: "resume-confirmation".into(),
    };
    let resumed = service.retry(&active, &retry).unwrap();
    assert_eq!(resumed.attempt_id, original.registration.owner.attempt_id);
    assert_eq!(tasks.wait_task(&job, Duration::from_secs(30)), Some(Ok(())));
    let completed = record(&active, &planned.reference.run_id);
    assert_eq!(completed.state, RunState::Succeeded);
    assert_eq!(completed.attempt_number, 1);
    let connection = active.write_session().unwrap();
    let receipts =
        persistence_sqlite::test_fixtures::app_services::structure::control::saved_receipt_bodies(
            &*connection,
        )
        .unwrap();
    assert_eq!(receipts, original_receipts);
    drop(connection);
    let repeated = service.retry(&active, &retry).unwrap();
    assert_eq!(repeated.attempt_id, resumed.attempt_id);
    assert_eq!(repeated.state, RunState::Succeeded);
}

#[test]
fn run_retry_executes_only_the_cancelled_range_and_retains_the_successful_prior_target() {
    let fixture = Fixture::new();
    let request = submission(&fixture, true);
    let submission = &request.submission;
    let first_id = submission.targets[0].identity().unwrap();
    let second_id = submission.targets[1].identity().unwrap();
    let active = active(&fixture);
    let tasks = Arc::new(TaskManager::new());
    let service = StructureRunControlService::new(
        Arc::clone(&tasks),
        Arc::new(StructureRunCapabilityPort::ordinary()),
    );
    let planned = service.plan(&active, &request).unwrap();
    let original = record(&active, &planned.reference.run_id);
    let job = original.registration.job_id.clone().unwrap();
    service
        .cancel(
            &active,
            &CancelRunRequest {
                case_id: fixture.case_id.0.clone(),
                run_id: planned.reference.run_id.clone(),
                scope: RunScope::Targets {
                    target_ids: vec![second_id.clone()],
                },
            },
        )
        .unwrap();
    service
        .start(
            &active,
            &RunRequest {
                case_id: fixture.case_id.0.clone(),
                run_id: planned.reference.run_id.clone(),
            },
        )
        .unwrap();
    assert_eq!(tasks.wait_task(&job, Duration::from_secs(30)), Some(Ok(())));
    let prior = record(&active, &planned.reference.run_id);
    assert_eq!(prior.state, RunState::Partial);
    let (successful, original_receipt) = {
        let connection = active.write_session().unwrap();
        let runs = StructureRunRepo::new(&*connection);
        let successful = runs
            .get_target(prior.key(), &prior.registration.owner.attempt_id, &first_id)
            .unwrap()
            .unwrap();
        let cancelled = runs
            .get_target(
                prior.key(),
                &prior.registration.owner.attempt_id,
                &second_id,
            )
            .unwrap()
            .unwrap();
        assert_eq!(successful.status, TargetStatus::Verified);
        assert_eq!(cancelled.status, TargetStatus::Cancelled);
        let receipt = StructureReceiptRepo::new(&*connection)
            .get_for_run(
                &prior.registration.owner,
                successful.evidence_ids.first().unwrap(),
            )
            .unwrap()
            .unwrap();
        (successful, receipt)
    };
    let retried = service
        .retry(
            &active,
            &RetryRunRequest {
                case_id: fixture.case_id.0.clone(),
                run_id: planned.reference.run_id.clone(),
                scope: RunScope::Run,
                client_request_key: "retry-only-incomplete-range".into(),
            },
        )
        .unwrap();
    assert_eq!(tasks.wait_task(&job, Duration::from_secs(30)), Some(Ok(())));
    let current = record(&active, &planned.reference.run_id);
    assert_eq!(current.state, RunState::Succeeded);
    assert_eq!(current.registration.request, original.registration.request);
    assert_eq!(current.registration.job_id.as_deref(), Some(job.as_str()));
    let connection = active.write_session().unwrap();
    let runs = StructureRunRepo::new(&*connection);
    let results = runs
        .list_targets(
            current.key(),
            &retried.attempt_id,
            RunPageRequest::default(),
        )
        .unwrap();
    assert_eq!(results.entries.len(), 1);
    assert_eq!(results.entries[0].target_id, second_id);
    assert_eq!(results.entries[0].status, TargetStatus::Verified);
    assert!(runs
        .get_target(current.key(), &retried.attempt_id, &first_id)
        .unwrap()
        .is_none());
    assert_eq!(
        runs.get_target(prior.key(), &prior.registration.owner.attempt_id, &first_id)
            .unwrap(),
        Some(successful.clone())
    );
    assert_eq!(
        StructureReceiptRepo::new(&*connection)
            .get_for_run(
                &prior.registration.owner,
                successful.evidence_ids.first().unwrap()
            )
            .unwrap(),
        Some(original_receipt)
    );
    assert_eq!(
        StructureRunControlRepo::new(&*connection)
            .attempt_selection(&current.registration.owner)
            .unwrap()
            .unwrap()
            .target_ids,
        std::collections::BTreeSet::from([second_id])
    );
}

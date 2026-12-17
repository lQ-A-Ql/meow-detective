#[path = "../../structure-runtime/tests/support/structure_runtime_fixture.rs"]
mod fixture;

#[path = "structure_run_control_service/cancellation.rs"]
mod cancellation;
#[path = "structure_run_control_service/intake_cancellation.rs"]
mod intake_cancellation;
#[path = "structure_run_control_service/processing.rs"]
mod processing;
#[path = "structure_run_control_service/retry.rs"]
mod retry;

use std::{sync::Arc, time::Duration};

use app_services::import::StructureRunCapabilityPort;
use domain::structure_query::{
    CancelRunRequest, PlanRunRequest, RetryRunRequest, RunRequest, RunScope,
};
use domain::{
    structure::{ByteRange, RunKey, RunState, StructureSubmission, TargetSelector, TargetStatus},
    CaseMeta,
};
use persistence_sqlite::repositories::JobRepo;
use persistence_sqlite::repositories::RunControlScope;
use persistence_sqlite::repositories::RunPageRequest;
use persistence_sqlite::repositories::StructureRunControlRepo;
use persistence_sqlite::repositories::StructureRunRepo;
use source_kernel::source_db::ActiveCase;
use source_kernel::task_runtime::TaskManager;
use structure_runtime::runs::StructureRunControlError;
use structure_runtime::runs::StructureRunControlService;
use structure_runtime::runs::StructureRunQueryService;
use structure_runtime::structure_runtime::{registered_source_seed, source_scope_id};

use fixture::Fixture;

fn active(fixture: &Fixture) -> ActiveCase {
    ActiveCase::new(
        CaseMeta {
            id: fixture.case_id.clone(),
            name: "Structure control".into(),
            number: None,
            examiner: None,
            notes: None,
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
        },
        fixture.root.path().to_owned(),
        persistence_sqlite::CaseWriteSession::open_existing(&fixture.root.path().join("app.db"))
            .unwrap(),
    )
}

fn submission(fixture: &Fixture, explicit: bool) -> PlanRunRequest {
    let capture = fixture.source("control-evidence", b"actual structure control evidence");
    let mut request = fixture.request(vec![capture.clone()]);
    if explicit {
        let scope = source_scope_id(&request).unwrap();
        let seed = registered_source_seed(&fixture.connection, &capture, &scope).unwrap();
        request.targets = vec![
            TargetSelector::Block {
                view_id: seed.capability.view_id.clone(),
                range: ByteRange::new(0, 4).unwrap(),
            },
            TargetSelector::Block {
                view_id: seed.capability.view_id,
                range: ByteRange::new(4, 4).unwrap(),
            },
        ];
    }
    PlanRunRequest {
        submission: StructureSubmission::from_registered(&request).unwrap(),
        client_request_key: "public-structure-control".into(),
    }
}

fn record(active: &ActiveCase, run_id: &str) -> persistence_sqlite::repositories::RunRecord {
    StructureRunRepo::new(&*active.write_session().unwrap())
        .get(&RunKey {
            case_id: active.meta.id.0.clone(),
            run_id: run_id.into(),
        })
        .unwrap()
        .unwrap()
}

#[test]
fn preparation_failure_interrupts_the_run_and_finishes_its_bound_job() {
    let fixture = Fixture::new();
    let request = submission(&fixture, false);
    let active = active(&fixture);
    let tasks = Arc::new(TaskManager::new());
    let service = StructureRunControlService::new(
        Arc::clone(&tasks),
        Arc::new(StructureRunCapabilityPort::ordinary()),
    );
    let planned = service.plan(&active, &request).unwrap();
    let job = record(&active, &planned.reference.run_id)
        .registration
        .job_id
        .unwrap();
    std::fs::create_dir_all(active.case_root.join("cache")).unwrap();
    app_services::cases::delete_data_source_in(
        &mut active.write_session().unwrap(),
        &active.case_root,
        "control-evidence",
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
    assert!(tasks
        .wait_task(&job, Duration::from_secs(10))
        .unwrap()
        .is_err());
    assert_eq!(
        record(&active, &planned.reference.run_id).state,
        RunState::Interrupted
    );
    let connection = active.write_session().unwrap();
    assert_eq!(
        JobRepo::new(&*connection)
            .find_by_id(&domain::JobId(job))
            .unwrap()
            .unwrap()
            .status,
        "failed"
    );
}

#[test]
fn retired_case_registration_interrupts_the_run_and_its_job_together() {
    let fixture = Fixture::new();
    let request = submission(&fixture, false);
    let active = active(&fixture);
    let tasks = Arc::new(TaskManager::new());
    let service = StructureRunControlService::new(
        Arc::clone(&tasks),
        Arc::new(StructureRunCapabilityPort::ordinary()),
    );
    let planned = service.plan(&active, &request).unwrap();
    let job = record(&active, &planned.reference.run_id)
        .registration
        .job_id
        .unwrap();
    tasks.retire_case_and_drain(&fixture.case_id.0, Duration::from_secs(1));
    assert!(service
        .start(
            &active,
            &RunRequest {
                case_id: fixture.case_id.0.clone(),
                run_id: planned.reference.run_id.clone()
            }
        )
        .is_err());
    assert_eq!(
        record(&active, &planned.reference.run_id).state,
        RunState::Interrupted
    );
    let connection = active.write_session().unwrap();
    assert_eq!(
        JobRepo::new(&*connection)
            .find_by_id(&domain::JobId(job))
            .unwrap()
            .unwrap()
            .status,
        "failed"
    );
    assert_eq!(tasks.task_count(), 0);
}

#[test]
fn metadata_plan_is_idempotent_and_start_executes_the_real_registered_input() {
    let fixture = Fixture::new();
    let request = submission(&fixture, false);
    let active = active(&fixture);
    let tasks = Arc::new(TaskManager::new());
    let service = StructureRunControlService::new(
        Arc::clone(&tasks),
        Arc::new(StructureRunCapabilityPort::ordinary()),
    );
    let first = service.plan(&active, &request).unwrap();
    let planned = record(&active, &first.reference.run_id);
    let job = planned.registration.job_id.clone().unwrap();
    assert_eq!(first.reference.state, RunState::Queued);
    assert_eq!(first.activity_count, 0);
    assert_eq!(first.target_count, 0);
    assert_eq!(
        first.plan.as_ref().unwrap().request_sha256,
        planned.registration.request.request_sha256
    );
    assert!(!format!("{:?}", first.plan).contains(fixture.root.path().to_str().unwrap()));
    assert_eq!(tasks.task_count(), 0);
    let repeated = service.plan(&active, &request).unwrap();
    assert_eq!(repeated.reference.run_id, first.reference.run_id);
    assert_eq!(repeated.reference.attempt_id, first.reference.attempt_id);
    assert_eq!(
        record(&active, &first.reference.run_id).registration,
        planned.registration
    );
    service
        .start(
            &active,
            &RunRequest {
                case_id: fixture.case_id.0.clone(),
                run_id: first.reference.run_id.clone(),
            },
        )
        .unwrap();
    assert_eq!(tasks.wait_task(&job, Duration::from_secs(30)), Some(Ok(())));
    let completed = record(&active, &first.reference.run_id);
    assert_eq!(
        completed.state,
        RunState::Succeeded,
        "persisted goals: {:?}",
        StructureRunRepo::new(&*active.write_session().unwrap())
            .goal_results(completed.key(), &completed.registration.owner.attempt_id)
            .unwrap()
    );
    let connection = active.write_session().unwrap();
    let targets = StructureRunRepo::new(&*connection)
        .list_targets(
            completed.key(),
            &completed.registration.owner.attempt_id,
            RunPageRequest::default(),
        )
        .unwrap();
    assert!(!targets.entries.is_empty());
    assert!(targets
        .entries
        .iter()
        .all(|target| target.status == TargetStatus::Verified));
    assert_eq!(
        JobRepo::new(&*connection)
            .find_by_id(&domain::JobId(job))
            .unwrap()
            .unwrap()
            .status,
        "completed"
    );
    drop(connection);
    assert_eq!(
        service.plan(&active, &request).unwrap().reference.state,
        RunState::Succeeded
    );
    assert_eq!(
        record(&active, &first.reference.run_id)
            .registration
            .request,
        planned.registration.request
    );
}

#[test]
fn cancel_before_start_creates_no_read_activities_and_retry_keeps_the_original_job() {
    let fixture = Fixture::new();
    let request = submission(&fixture, false);
    let active = active(&fixture);
    let tasks = Arc::new(TaskManager::new());
    let service = StructureRunControlService::new(
        Arc::clone(&tasks),
        Arc::new(StructureRunCapabilityPort::ordinary()),
    );
    let planned = service.plan(&active, &request).unwrap();
    let original = record(&active, &planned.reference.run_id);
    let job = original.registration.job_id.clone().unwrap();
    let cancelled = service
        .cancel(
            &active,
            &CancelRunRequest {
                case_id: fixture.case_id.0.clone(),
                run_id: planned.reference.run_id.clone(),
                scope: RunScope::Run,
            },
        )
        .unwrap();
    assert_eq!(cancelled.reference.state, RunState::Cancelled);
    assert_eq!(cancelled.activity_count, 0);
    let retry_request = RetryRunRequest {
        regenerate_attempt_id: None,
        case_id: fixture.case_id.0.clone(),
        run_id: planned.reference.run_id.clone(),
        scope: RunScope::Run,
        client_request_key: "retry-original-job".into(),
    };
    let retried = service.retry(&active, &retry_request).unwrap();
    assert_ne!(retried.attempt_id, planned.reference.attempt_id);
    assert_eq!(tasks.wait_task(&job, Duration::from_secs(30)), Some(Ok(())));
    let completed = record(&active, &planned.reference.run_id);
    assert_eq!(completed.state, RunState::Succeeded);
    assert_eq!(completed.attempt_number, 2);
    assert_eq!(completed.registration.job_id.as_deref(), Some(job.as_str()));
    assert_eq!(
        completed.registration.request,
        original.registration.request
    );
    let connection = active.write_session().unwrap();
    assert_eq!(
        StructureRunRepo::new(&*connection)
            .get_attempt(original.key(), &original.registration.owner.attempt_id)
            .unwrap()
            .unwrap()
            .state,
        RunState::Cancelled
    );
    assert_eq!(
        StructureRunControlRepo::new(&*connection)
            .snapshot(&completed.registration.owner)
            .unwrap()
            .retry_from,
        Some(original.registration.owner)
    );
    drop(connection);
    let replay = service.retry(&active, &retry_request).unwrap();
    assert_eq!(replay.attempt_id, retried.attempt_id);
    assert_eq!(replay.state, RunState::Succeeded);
    assert_eq!(tasks.task_count(), 0);
}

#[test]
fn target_retry_executes_only_the_selected_actual_range() {
    let fixture = Fixture::new();
    let request = submission(&fixture, true);
    let domain = &request.submission;
    let target_id = domain.targets[0].identity().unwrap();
    let other_id = domain.targets[1].identity().unwrap();
    let active = active(&fixture);
    let tasks = Arc::new(TaskManager::new());
    let service = StructureRunControlService::new(
        Arc::clone(&tasks),
        Arc::new(StructureRunCapabilityPort::ordinary()),
    );
    let planned = service.plan(&active, &request).unwrap();
    let original = record(&active, &planned.reference.run_id);
    service
        .cancel(
            &active,
            &CancelRunRequest {
                case_id: fixture.case_id.0.clone(),
                run_id: planned.reference.run_id.clone(),
                scope: RunScope::Run,
            },
        )
        .unwrap();
    let retry = service
        .retry(
            &active,
            &RetryRunRequest {
                regenerate_attempt_id: None,
                case_id: fixture.case_id.0.clone(),
                run_id: planned.reference.run_id.clone(),
                scope: RunScope::Targets {
                    target_ids: vec![target_id.clone()],
                },
                client_request_key: "only-first-range".into(),
            },
        )
        .unwrap();
    assert_eq!(
        tasks.wait_task(
            original.registration.job_id.as_ref().unwrap(),
            Duration::from_secs(30)
        ),
        Some(Ok(()))
    );
    let current = record(&active, &planned.reference.run_id);
    assert_eq!(current.state, RunState::Succeeded);
    assert_eq!(current.registration.owner.attempt_id, retry.attempt_id);
    let connection = active.write_session().unwrap();
    let results = StructureRunRepo::new(&*connection)
        .list_targets(current.key(), &retry.attempt_id, RunPageRequest::default())
        .unwrap();
    assert_eq!(results.entries.len(), 1);
    assert_eq!(results.entries[0].target_id, target_id);
    assert_eq!(results.entries[0].status, TargetStatus::Verified);
    assert!(StructureRunRepo::new(&*connection)
        .get_target(current.key(), &retry.attempt_id, &other_id)
        .unwrap()
        .is_none());
    assert_eq!(
        StructureRunControlRepo::new(&*connection)
            .snapshot(&current.registration.owner)
            .unwrap()
            .selection,
        Some(RunControlScope::Targets {
            target_ids: std::collections::BTreeSet::from([target_id])
        })
    );
}

#[test]
fn an_unknown_target_cancel_preserves_the_original_run_and_task_scope() {
    let fixture = Fixture::new();
    let request = submission(&fixture, true);
    let active = active(&fixture);
    let tasks = Arc::new(TaskManager::new());
    let service = StructureRunControlService::new(
        Arc::clone(&tasks),
        Arc::new(StructureRunCapabilityPort::ordinary()),
    );
    let planned = service.plan(&active, &request).unwrap();
    let original = record(&active, &planned.reference.run_id);
    let rejected = service.cancel(
        &active,
        &CancelRunRequest {
            case_id: fixture.case_id.0.clone(),
            run_id: planned.reference.run_id.clone(),
            scope: RunScope::Targets {
                target_ids: vec!["foreign-target".into()],
            },
        },
    );
    assert!(matches!(
        rejected,
        Err(StructureRunControlError::Control(
            persistence_sqlite::repositories::RunControlError::UnknownTarget
        ))
    ));
    assert_eq!(record(&active, &planned.reference.run_id), original);
    assert_eq!(tasks.task_count(), 0);
    assert_eq!(
        StructureRunQueryService::new()
            .get_run(
                &active,
                &RunRequest {
                    case_id: fixture.case_id.0.clone(),
                    run_id: planned.reference.run_id
                }
            )
            .unwrap()
            .reference
            .state,
        RunState::Queued
    );
}

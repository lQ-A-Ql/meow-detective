use std::{collections::BTreeSet, sync::Arc, time::Duration};

use app_services::import::StructureRunCapabilityPort;
use domain::structure_query::{CancelRunRequest, RunRequest, RunScope};
use domain::{
    structure::{
        canonical_identity, AcquisitionId, ActivityState, BootstrapActivityDefinition, ByteRange,
        CancellationScope, RunOwner, RunState, StructureBootstrapResult,
        StructureBootstrapSourceKind, StructureGoal, StructureGoalFailure, StructureInputRef,
        StructureIntakeRef, StructureSubmission, TargetCoverage, TargetFailure, TargetSelector,
        TargetStatus,
    },
    JobId,
};
use persistence_sqlite::repositories::JobRepo;
use persistence_sqlite::repositories::RunPageRequest;
use persistence_sqlite::repositories::StructureIntakeRepo;
use persistence_sqlite::repositories::StructureIntakeState;
use persistence_sqlite::repositories::StructureRunInputRepo;
use persistence_sqlite::repositories::StructureRunRepo;
use source_kernel::source_db::ActiveCase;
use source_kernel::task_runtime::TaskManager;
use structure_runtime::intake::prepare_structure_intake;
use structure_runtime::intake::PrepareStructureIntake;
use structure_runtime::runs::submit_structure_run;
use structure_runtime::runs::StructureRunControlService;
use structure_runtime::runs::STRUCTURE_ENGINE_VERSION;
use structure_runtime::runs::STRUCTURE_RUN_POLICY;

use super::{active, record, Fixture};

const RAW_INPUTS: [&[u8]; 2] = [b"cancelled RAW intake", b"independent RAW intake"];

struct PreparedIntakes {
    fixture: Fixture,
    submission: StructureSubmission,
    definitions: Vec<BootstrapActivityDefinition>,
    job: JobId,
    owner: RunOwner,
}

fn prepare_intakes() -> PreparedIntakes {
    let mut fixture = Fixture::new();
    let options = fixture.request(vec![]);
    let inputs = (0..2)
        .map(|index| StructureInputRef::Intake {
            intake: StructureIntakeRef {
                case_id: fixture.case_id.0.clone(),
                ticket_id: format!("cancel-intake-{index}"),
                source_id: format!("cancel-source-{index}"),
                acquisition_id: AcquisitionId::new(format!("cancel-acquisition-{index}")).unwrap(),
            },
        })
        .collect();
    let mut submission = StructureSubmission {
        case_id: fixture.case_id.0.clone(),
        inputs,
        targets: vec![],
        version_selection: options.version_selection,
        goals: options.goals,
        analysis_profiles: options.analysis_profiles,
        resource_policy: options.resource_policy,
        adapter_hints: options.adapter_hints,
        import_options: None,
    };
    submission.resource_policy.cpu = 1;
    submission.resource_policy.readers = 1;
    let mut definitions = Vec::new();
    for (index, content) in RAW_INPUTS.iter().enumerate() {
        let path = fixture
            .root
            .path()
            .join(format!("cancel-source-{index}.raw"));
        std::fs::write(&path, content).unwrap();
        let StructureInputRef::Intake { intake } = &submission.inputs[index] else {
            unreachable!()
        };
        let definition = prepare_structure_intake(PrepareStructureIntake {
            connection: &mut fixture.connection,
            active_case_id: &fixture.case_id,
            submission: &submission,
            input: intake,
            source_kind: StructureBootstrapSourceKind::RawFile,
            source_path: &path,
        })
        .unwrap();
        definitions.push(
            BootstrapActivityDefinition::new(
                definition,
                STRUCTURE_ENGINE_VERSION,
                STRUCTURE_RUN_POLICY,
                BTreeSet::new(),
            )
            .unwrap(),
        );
    }
    let job = JobRepo::new(&fixture.connection)
        .create(&fixture.case_id.0, "Independent RAW intake cancellation")
        .unwrap();
    let created = submit_structure_run(
        &fixture.connection,
        &fixture.case_id,
        &submission,
        "background-intake-target-cancel",
        Some(job.0.clone()),
    )
    .unwrap();
    PreparedIntakes {
        fixture,
        submission,
        definitions,
        job,
        owner: created.run.registration.owner,
    }
}

fn run_cancelled_targets(prepared: &PreparedIntakes, target_ids: Vec<String>) -> ActiveCase {
    let active = active(&prepared.fixture);
    let tasks = Arc::new(TaskManager::new());
    let service = StructureRunControlService::new(
        Arc::clone(&tasks),
        Arc::new(StructureRunCapabilityPort::ordinary()),
    );
    let cancelled = service
        .cancel(
            &active,
            &CancelRunRequest {
                case_id: prepared.fixture.case_id.0.clone(),
                run_id: prepared.owner.key.run_id.clone(),
                scope: RunScope::Targets { target_ids },
            },
        )
        .unwrap();
    assert_eq!(cancelled.reference.state, RunState::Queued);
    assert_eq!(tasks.task_count(), 0);
    service
        .start(
            &active,
            &RunRequest {
                case_id: prepared.fixture.case_id.0.clone(),
                run_id: prepared.owner.key.run_id.clone(),
            },
        )
        .unwrap();
    assert_eq!(
        tasks.wait_task(&prepared.job.0, Duration::from_secs(30)),
        Some(Ok(()))
    );
    active
}

#[test]
fn queued_intake_target_cancel_preserves_the_independent_background_raw_input() {
    let prepared = prepare_intakes();
    let cancelled_id = prepared.submission.inputs[0].identity().unwrap();
    let active = run_cancelled_targets(&prepared, vec![cancelled_id.clone()]);
    let PreparedIntakes {
        fixture,
        definitions,
        job,
        owner,
        ..
    } = prepared;
    let bytes = RAW_INPUTS;
    assert_eq!(record(&active, &owner.key.run_id).state, RunState::Partial);

    let connection = active.write_session().unwrap();
    let inputs = StructureRunInputRepo::new(&*connection);
    let failed = inputs
        .find(&owner, &definitions[0].bootstrap.input.ticket_id)
        .unwrap()
        .unwrap();
    let failure = TargetFailure::Cancelled {
        scope: CancellationScope::Source,
    };
    assert_eq!(
        failed.result,
        StructureBootstrapResult::Failed {
            definition: definitions[0].bootstrap.clone(),
            failure: failure.clone(),
        }
    );
    let intakes = StructureIntakeRepo::new(&*connection);
    let failed_intake = intakes
        .find(
            &fixture.case_id.0,
            &definitions[0].bootstrap.input.ticket_id,
        )
        .unwrap()
        .unwrap();
    assert_eq!(failed_intake.state, StructureIntakeState::Failed);
    assert_eq!(failed_intake.failure, Some(failure));
    assert!(failed_intake.capture.is_none());

    let independent = inputs
        .find(&owner, &definitions[1].bootstrap.input.ticket_id)
        .unwrap()
        .unwrap();
    let StructureBootstrapResult::Observed { receipt } = &independent.result else {
        panic!("independent background RAW intake has no observation receipt");
    };
    receipt.validate().unwrap();
    assert_eq!(receipt.definition, definitions[1].bootstrap);
    assert_eq!(receipt.content.logical_size, bytes[1].len() as u64);
    let independent_intake = intakes
        .find(
            &fixture.case_id.0,
            &definitions[1].bootstrap.input.ticket_id,
        )
        .unwrap()
        .unwrap();
    assert_eq!(independent_intake.state, StructureIntakeState::Observed);
    assert_eq!(independent_intake.capture.as_ref(), Some(&receipt.capture));
    assert!(independent_intake.failure.is_none());
    let statistics = inputs.current_attempt_statistics(&owner).unwrap();
    assert_eq!(statistics.failed, 1);
    assert_eq!(statistics.cancelled, 1);
    assert_eq!(statistics.observed, 1);
    assert_eq!(statistics.unrecorded, 0);

    let runs = StructureRunRepo::new(&*connection);
    let failed_activity = runs
        .get_activity(&owner.key, &owner.attempt_id, &failed.work_key)
        .unwrap()
        .unwrap();
    assert_eq!(
        failed_activity.registration.activity.state,
        ActivityState::Cancelled
    );
    assert!(failed_activity
        .registration
        .activity
        .output_receipt
        .is_none());
    let independent_activity = runs
        .get_activity(&owner.key, &owner.attempt_id, &independent.work_key)
        .unwrap()
        .unwrap();
    assert_eq!(
        independent_activity.registration.activity.state,
        ActivityState::Succeeded
    );
    assert_eq!(
        independent_activity
            .registration
            .activity
            .output_receipt
            .as_deref(),
        Some(receipt.id.as_str())
    );
    let targets = runs
        .list_targets(&owner.key, &owner.attempt_id, RunPageRequest::default())
        .unwrap();
    let range = ByteRange::new(0, bytes[1].len() as u64).unwrap();
    let target = TargetSelector::Block {
        view_id: canonical_identity("registered-source-view-v1", &receipt.capture).unwrap(),
        range,
    };
    assert_eq!(targets.entries.len(), 1);
    assert_eq!(targets.entries[0].target_id, target.identity().unwrap());
    assert_eq!(targets.entries[0].status, TargetStatus::Verified);
    assert!(targets.entries[0].error.is_none());
    assert!(!targets.entries[0].evidence_ids.is_empty());
    let TargetCoverage::Bytes(coverage) = &targets.entries[0].coverage else {
        panic!("independent RAW target has no verified byte coverage");
    };
    assert_eq!(coverage.verified, vec![range]);
    assert!(coverage.unknown.is_empty());

    let goals = runs.goal_results(&owner.key, &owner.attempt_id).unwrap();
    assert_eq!(goals.len(), 2);
    let cancelled_goal = goals
        .iter()
        .find(|goal| goal.consumer_id == cancelled_id)
        .unwrap();
    assert_eq!(cancelled_goal.goal, StructureGoal::Inventory);
    assert_eq!(cancelled_goal.status, TargetStatus::Cancelled);
    assert_eq!(
        cancelled_goal.error,
        Some(StructureGoalFailure::Target {
            failure: TargetFailure::Cancelled {
                scope: CancellationScope::Target,
            },
        })
    );
    assert!(cancelled_goal.evidence_ids.is_empty());
    let independent_id = canonical_identity("source-capture-v1", &receipt.capture).unwrap();
    let independent_goal = goals
        .iter()
        .find(|goal| goal.consumer_id == independent_id)
        .unwrap();
    assert_eq!(independent_goal.goal, StructureGoal::Inventory);
    assert_eq!(independent_goal.status, TargetStatus::Verified);
    assert!(independent_goal.error.is_none());
    assert!(!independent_goal.evidence_ids.is_empty());
    let saved_job = JobRepo::new(&*connection)
        .find_by_id(&job)
        .unwrap()
        .unwrap();
    assert_eq!(saved_job.status, "completed");
    assert!(saved_job.partial);
}

#[test]
fn all_queued_intake_targets_cancel_without_captures_preserves_target_goal_failures() {
    let prepared = prepare_intakes();
    let target_ids = prepared
        .submission
        .inputs
        .iter()
        .map(|input| input.identity().unwrap())
        .collect::<Vec<_>>();
    let active = run_cancelled_targets(&prepared, target_ids.clone());
    let owner = &prepared.owner;
    assert_eq!(record(&active, &owner.key.run_id).state, RunState::Failed);
    let connection = active.write_session().unwrap();
    let inputs = StructureRunInputRepo::new(&*connection);
    let intakes = StructureIntakeRepo::new(&*connection);
    let runs = StructureRunRepo::new(&*connection);
    let goals = runs.goal_results(&owner.key, &owner.attempt_id).unwrap();
    assert_eq!(goals.len(), 2);
    for (definition, target_id) in prepared.definitions.iter().zip(&target_ids) {
        let input = &definition.bootstrap.input;
        let saved = inputs.find(owner, &input.ticket_id).unwrap().unwrap();
        let failure = TargetFailure::Cancelled {
            scope: CancellationScope::Source,
        };
        assert_eq!(
            saved.result,
            StructureBootstrapResult::Failed {
                definition: definition.bootstrap.clone(),
                failure: failure.clone(),
            }
        );
        assert!(saved.result.capture().is_none());
        let intake = intakes
            .find(&input.case_id, &input.ticket_id)
            .unwrap()
            .unwrap();
        assert_eq!(intake.state, StructureIntakeState::Failed);
        assert_eq!(intake.failure, Some(failure));
        assert!(intake.capture.is_none());
        let activity = runs
            .get_activity(&owner.key, &owner.attempt_id, &saved.work_key)
            .unwrap()
            .unwrap();
        assert_eq!(
            activity.registration.activity.state,
            ActivityState::Cancelled
        );
        assert!(activity.registration.activity.output_receipt.is_none());
        let goal = goals
            .iter()
            .find(|goal| &goal.consumer_id == target_id)
            .unwrap();
        assert_eq!(goal.goal, StructureGoal::Inventory);
        assert_eq!(goal.status, TargetStatus::Cancelled);
        assert_eq!(
            goal.error,
            Some(StructureGoalFailure::Target {
                failure: TargetFailure::Cancelled {
                    scope: CancellationScope::Target,
                },
            })
        );
        assert_eq!(goal.work_keys, BTreeSet::from([saved.work_key]));
        assert!(goal.evidence_ids.is_empty());
    }
    let statistics = inputs.current_attempt_statistics(owner).unwrap();
    assert_eq!(statistics.failed, 2);
    assert_eq!(statistics.cancelled, 2);
    assert_eq!(statistics.observed, 0);
    assert_eq!(statistics.frozen, 0);
    assert_eq!(statistics.unrecorded, 0);
    let targets = runs
        .list_targets(&owner.key, &owner.attempt_id, RunPageRequest::default())
        .unwrap();
    assert!(targets.entries.is_empty());
    let saved_job = JobRepo::new(&*connection)
        .find_by_id(&prepared.job)
        .unwrap()
        .unwrap();
    assert_eq!(saved_job.status, "failed");
    assert!(!saved_job.partial);
}

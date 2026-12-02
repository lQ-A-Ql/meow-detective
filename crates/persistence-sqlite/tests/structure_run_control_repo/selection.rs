use domain::structure::{
    CancellationScope, CapabilityKind, TargetCoverage, TargetFailure, TargetResult, TargetStatus,
};
use persistence_sqlite::repositories::structure_run_control_repo::RunAttemptSelection;

use super::*;

fn plan(fixture: &Fixture, index: usize) -> RunAttemptSelection {
    let RunControlScope::Targets { target_ids } = fixture.target(index) else {
        unreachable!()
    };
    RunAttemptSelection {
        target_ids,
        work_keys: BTreeSet::new(),
        input_source_ids: BTreeSet::from(["control-source".into()]),
    }
}

#[test]
fn resolved_attempt_selection_has_fixed_targets_and_monotonic_needed_input_membership() {
    let fixture = Fixture::new();
    fixture.cancel_attempt();
    let owner = fixture.next("resolved");
    let controls = StructureRunControlRepo::new(&fixture.connection);
    controls
        .retry(
            &fixture.run.registration.owner,
            RunState::Cancelled,
            &owner,
            &fixture.target(0),
            "resolved-attempt",
        )
        .unwrap();
    assert!(matches!(
        controls.required_input_source_ids(&owner),
        Err(RunControlError::SelectionRequired)
    ));
    let selection = plan(&fixture, 0);
    assert!(controls
        .record_attempt_selection(&owner, &selection)
        .unwrap());
    assert!(!controls
        .record_attempt_selection(&owner, &selection)
        .unwrap());
    assert_eq!(
        controls.selected_target_ids(&owner).unwrap(),
        selection.target_ids
    );
    assert_eq!(
        controls.required_input_source_ids(&owner).unwrap(),
        selection.input_source_ids
    );
    let mut smaller = selection.clone();
    smaller.input_source_ids.clear();
    assert!(!controls.record_attempt_selection(&owner, &smaller).unwrap());
    assert_eq!(controls.attempt_selection(&owner).unwrap(), Some(selection));
    assert!(matches!(
        controls.record_attempt_selection(&owner, &plan(&fixture, 1)),
        Err(RunControlError::Conflict)
    ));
    let mut foreign = plan(&fixture, 0);
    foreign
        .input_source_ids
        .insert("another-case-source".into());
    assert!(matches!(
        controls.record_attempt_selection(&owner, &foreign),
        Err(RunControlError::UnknownTarget)
    ));
    assert_eq!(
        StructureRunRepo::new(&fixture.connection)
            .get(&owner.key)
            .unwrap()
            .unwrap()
            .registration
            .request,
        fixture.run.registration.request
    );
}

#[test]
fn explicit_target_retry_completion_requires_only_its_current_selected_result() {
    let fixture = Fixture::new();
    fixture.cancel_attempt();
    let owner = fixture.next("selected-completion");
    let controls = StructureRunControlRepo::new(&fixture.connection);
    controls
        .retry(
            &fixture.run.registration.owner,
            RunState::Cancelled,
            &owner,
            &fixture.target(0),
            "selected-completion",
        )
        .unwrap();
    let selected = plan(&fixture, 0);
    controls
        .record_attempt_selection(&owner, &selected)
        .unwrap();
    let runs = StructureRunRepo::new(&fixture.connection);
    runs.transition(&owner, RunState::Queued, RunState::Running)
        .unwrap();
    runs.record_target(
        &owner,
        &TargetResult {
            target_id: fixture.targets[0].identity().unwrap(),
            status: TargetStatus::Cancelled,
            coverage: TargetCoverage::Unresolved(fixture.targets[0].clone()),
            required_capabilities: BTreeSet::from([CapabilityKind::BlockRange]),
            evidence_ids: BTreeSet::new(),
            error: Some(TargetFailure::Cancelled {
                scope: CancellationScope::Target,
            }),
        },
    )
    .unwrap();
    runs.transition(&owner, RunState::Running, RunState::Failed)
        .unwrap();
    assert!(runs
        .get_target(
            &owner.key,
            &owner.attempt_id,
            &fixture.targets[1].identity().unwrap(),
        )
        .unwrap()
        .is_none());
    assert_eq!(
        runs.get(&owner.key).unwrap().unwrap().state,
        RunState::Failed
    );
}

#[test]
fn run_retry_completion_uses_the_recorded_failed_target_selection() {
    let fixture = Fixture::new();
    fixture.cancel_attempt();
    let owner = fixture.next("run-selection");
    let controls = StructureRunControlRepo::new(&fixture.connection);
    controls
        .retry(
            &fixture.run.registration.owner,
            RunState::Cancelled,
            &owner,
            &RunControlScope::Run,
            "run-selection",
        )
        .unwrap();
    assert!(matches!(
        controls.selected_target_ids(&owner),
        Err(RunControlError::SelectionRequired)
    ));
    let selection = plan(&fixture, 1);
    controls
        .record_attempt_selection(&owner, &selection)
        .unwrap();
    assert_eq!(
        controls.selected_target_ids(&owner).unwrap(),
        selection.target_ids
    );
    assert_eq!(
        controls.snapshot(&owner).unwrap().selection,
        Some(RunControlScope::Run)
    );
}

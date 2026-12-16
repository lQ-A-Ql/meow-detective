use std::collections::BTreeSet;

use domain::structure::{
    ConflictReason, RunState, StructureGoal, StructureGoalFailure, StructureInputRef, TargetFailure,
};
use domain::structure_query::RunEventPayload;
use persistence_sqlite::repositories::StructureRunInputRepo;
use persistence_sqlite::repositories::StructureRunRepo;

use super::active;
use super::activity_request;
use super::prepare;
use super::run;
use super::submission;
use super::Fixture;
use structure_runtime::runs::StructureRunQueryService;

#[test]
fn all_failed_bootstrap_inputs_keep_their_own_named_goal_failures() {
    let mut fixture = Fixture::new();
    let mut submission = submission(&fixture, &["missing-goals", "changed-goals"]);
    submission.goals.insert(StructureGoal::Analyze);
    submission
        .analysis_profiles
        .insert("native-artifacts".into());
    let paths = prepare(&mut fixture, &submission);
    std::fs::remove_file(&paths[0]).unwrap();
    std::fs::write(&paths[1], b"changed authorized evidence").unwrap();
    let (owner, state) = run(&mut fixture, &submission, "bootstrap-named-failures");
    assert_eq!(state, RunState::Failed);
    assert!(!fixture.connection.in_transaction());
    let repository = StructureRunRepo::new(&fixture.connection);
    let goals = repository
        .goal_results(&owner.key, &owner.attempt_id)
        .unwrap();
    assert_eq!(goals.len(), 4);
    for input in &submission.inputs {
        let StructureInputRef::Intake { intake } = input else {
            panic!("authorized intake input");
        };
        let saved = StructureRunInputRepo::new(&fixture.connection)
            .find(&owner, &intake.ticket_id)
            .unwrap()
            .unwrap();
        assert!(saved.result.capture().is_none());
        let expected = if intake.ticket_id == "ticket-missing-goals" {
            TargetFailure::IoUnavailable
        } else {
            TargetFailure::Conflicted {
                reason: ConflictReason::InputChanged,
            }
        };
        assert_eq!(saved.result.failure(), Some(&expected));
        let associated = goals
            .iter()
            .filter(|goal| goal.consumer_id == saved.definition.input_subject_id)
            .collect::<Vec<_>>();
        assert_eq!(associated.len(), 2);
        for goal in associated {
            assert_eq!(goal.work_keys, BTreeSet::from([saved.work_key.clone()]));
            assert!(goal.evidence_ids.is_empty());
            assert_eq!(
                goal.error,
                Some(StructureGoalFailure::Target {
                    failure: expected.clone(),
                })
            );
            assert_eq!(
                goal.profile_id.as_deref(),
                (goal.goal == StructureGoal::Analyze).then_some("native-artifacts")
            );
        }
    }
    let events = StructureRunQueryService::new()
        .list_events(
            &active(&fixture),
            &activity_request(&owner),
            transport::structure_runs::event_sizing(),
        )
        .unwrap();
    let recorded = events
        .entries
        .iter()
        .filter_map(|event| match &event.event {
            RunEventPayload::GoalResultRecorded { result } => Some(result),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(recorded.len(), 4);
    assert!(recorded.iter().all(|result| result.error.is_some()));
    for result in recorded {
        let stored = goals
            .iter()
            .find(|goal| {
                goal.consumer_id == result.consumer_id && goal.profile_id == result.profile_id
            })
            .unwrap();
        let failure = stored.error.as_ref().unwrap();
        assert_eq!(result.error.as_ref(), Some(failure));
    }
    assert_eq!(
        repository.get(&owner.key).unwrap().unwrap().state,
        RunState::Failed
    );
}

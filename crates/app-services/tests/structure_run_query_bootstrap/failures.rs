use std::collections::BTreeSet;

use domain::structure::{
    ConflictReason, RunState, StructureGoal, StructureGoalFailure, StructureInputRef, TargetFailure,
};
use persistence_sqlite::repositories::{
    structure_run_input_repo::StructureRunInputRepo, structure_run_repo::StructureRunRepo,
};
use transport::dto::StructureRunEventPayloadDto;

use super::{
    active, activity_request, prepare, run, submission, Fixture, StructureRunQueryService,
};

#[test]
fn all_failed_bootstrap_inputs_keep_their_own_named_goal_failures() {
    let fixture = Fixture::new();
    let mut submission = submission(&fixture, &["missing-goals", "changed-goals"]);
    submission.goals.insert(StructureGoal::Analyze);
    submission
        .analysis_profiles
        .insert("native-artifacts".into());
    let paths = prepare(&fixture, &submission);
    std::fs::remove_file(&paths[0]).unwrap();
    std::fs::write(&paths[1], b"changed authorized evidence").unwrap();
    let (owner, state) = run(&fixture, &submission, "bootstrap-named-failures");
    assert_eq!(state, RunState::Failed);
    assert!(fixture.connection.is_autocommit());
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
        .list_events(&active(&fixture), &activity_request(&owner))
        .unwrap();
    let recorded = events
        .entries
        .iter()
        .filter_map(|event| match &event.event {
            StructureRunEventPayloadDto::GoalResultRecorded { result } => Some(result),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(recorded.len(), 4);
    assert!(recorded.iter().all(|result| result.error_json.is_some()));
    for result in recorded {
        let stored = goals
            .iter()
            .find(|goal| {
                goal.consumer_id == result.consumer_id && goal.profile_id == result.profile_id
            })
            .unwrap();
        let failure = stored.error.as_ref().unwrap();
        assert_eq!(
            result.diagnostic,
            Some(
                structure_runtime::structure_run_query_service::goal_diagnostic::project(failure)
                    .unwrap()
            )
        );
        assert_eq!(
            result.error_json.as_deref(),
            Some(serde_json::to_string(failure).unwrap().as_str())
        );
    }
    assert_eq!(
        repository.get(&owner.key).unwrap().unwrap().state,
        RunState::Failed
    );
}

use std::{
    collections::BTreeSet,
    sync::{atomic::AtomicBool, Arc},
};

use app_services::import::StructureRunCapabilityPort;
use domain::structure::{
    ByteRange, RunState, StructureGoal, StructureGoalFailure, StructureSubmission, TargetSelector,
    TargetStatus,
};
use domain::structure_query::{RunEventPayload, RunPageRequest};
use persistence_sqlite::repositories::StructureRunRepo;
use structure_runtime::runs::execute_structure_run;
use structure_runtime::runs::submit_structure_run;
use structure_runtime::runs::StructureRunExecution;
use structure_runtime::structure_runtime::{registered_source_seed, source_scope_id};

use super::active_case;
use super::query;
use super::Fixture;
use super::INPUT;
use structure_runtime::runs::StructureRunQueryService;

#[test]
fn actual_mixed_range_and_analysis_query_keeps_the_verified_range_and_named_analysis_gap() {
    let mut fixture = Fixture::new();
    let capture = fixture.source("mixed-goal-query", INPUT);
    let mut request = fixture.request(vec![capture.clone()]);
    let seed = registered_source_seed(
        &fixture.connection,
        &capture,
        &source_scope_id(&request).unwrap(),
    )
    .unwrap();
    let selector = TargetSelector::Block {
        view_id: seed.capability.view_id,
        range: ByteRange::new(4, 8).unwrap(),
    };
    let target_id = selector.identity().unwrap();
    request.targets = vec![selector];
    request.goals = BTreeSet::from([StructureGoal::RangeRead, StructureGoal::Analyze]);
    request.analysis_profiles = BTreeSet::from(["native-artifacts".into()]);
    let submission = StructureSubmission::from_registered(&request).unwrap();
    let owner = submit_structure_run(
        &fixture.connection,
        &fixture.case_id,
        &submission,
        "mixed-range-analysis-query",
        None,
    )
    .unwrap()
    .run
    .registration
    .owner;
    assert_eq!(
        execute_structure_run(StructureRunExecution {
            connection: &mut fixture.connection,
            case_root: fixture.root.path(),
            active_case_id: &fixture.case_id,
            owner: &owner,
            cancel: &Arc::new(AtomicBool::new(false)),
            capabilities: &StructureRunCapabilityPort::ordinary(),
        })
        .unwrap(),
        RunState::Partial
    );
    let targets = query(&fixture, &owner);
    assert_eq!(targets.entries.len(), 1);
    assert_eq!(targets.entries[0].result.target_id, target_id);
    assert_eq!(targets.entries[0].result.status, TargetStatus::Verified);
    assert!(targets.entries[0].result.coverage.is_complete().unwrap());
    let events = StructureRunQueryService::new()
        .list_events(
            &active_case(&fixture),
            &RunPageRequest {
                case_id: owner.key.case_id.clone(),
                run_id: owner.key.run_id.clone(),
                cursor: None,
                limit: 128,
                page_bytes: 1024 * 1024,
            },
            transport::structure_runs::event_sizing(),
        )
        .unwrap();
    let analysis = events
        .entries
        .iter()
        .find_map(|event| match &event.event {
            RunEventPayload::GoalResultRecorded { result }
                if result.goal == StructureGoal::Analyze =>
            {
                Some(result)
            }
            _ => None,
        })
        .unwrap();
    assert_eq!(analysis.consumer_id, target_id);
    assert_eq!(analysis.profile_id.as_deref(), Some("native-artifacts"));
    assert_eq!(analysis.status, TargetStatus::UnsupportedFeature);
    assert_eq!(analysis.error, Some(StructureGoalFailure::UnsupportedScope));
    let repository = StructureRunRepo::new(&fixture.connection);
    let saved = repository
        .goal_results(&owner.key, &owner.attempt_id)
        .unwrap();
    assert_eq!(saved.len(), 2);
    assert_eq!(
        saved
            .iter()
            .filter(|goal| goal.status == TargetStatus::Verified)
            .count(),
        1
    );
    let supports = events
        .entries
        .iter()
        .filter_map(|event| match &event.event {
            RunEventPayload::GoalSupportRecorded { support }
                if support.goal == StructureGoal::RangeRead =>
            {
                Some(support)
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    assert!(!supports.is_empty());
    for support in supports {
        assert_eq!(support.consumer_id, target_id);
        let activity = repository
            .get_activity(&owner.key, &owner.attempt_id, &support.work_key)
            .unwrap()
            .unwrap();
        assert_eq!(
            activity.registration.activity.output_receipt,
            support.evidence_id
        );
    }
}

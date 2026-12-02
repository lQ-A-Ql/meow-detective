use std::{
    collections::BTreeSet,
    sync::{atomic::AtomicBool, Arc},
};

use app_services::structure_run_capabilities::StructureRunCapabilityPort;
use domain::structure::{
    ByteRange, RunState, StructureGoal, StructureGoalFailure, StructureSubmission, TargetSelector,
    TargetStatus,
};
use persistence_sqlite::repositories::structure_run_repo::StructureRunRepo;
use structure_runtime::structure_run_service::{
    execute_structure_run, submit_structure_run, StructureRunExecution,
};
use structure_runtime::structure_runtime::{registered_source_seed, source_scope_id};
use transport::dto::{
    StructureGoalDiagnosticDto, StructureRunEventPayloadDto, StructureRunPageRequestDto,
    StructureTargetStatusDto,
};

use super::{active_case, query, Fixture, StructureRunQueryService, INPUT};

#[test]
fn actual_mixed_range_and_analysis_query_keeps_the_verified_range_and_named_analysis_gap() {
    let fixture = Fixture::new();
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
            connection: &fixture.connection,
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
    assert_eq!(targets.entries[0].target_id, target_id);
    assert_eq!(
        targets.entries[0].status,
        StructureTargetStatusDto::Verified
    );
    assert!(targets.entries[0].coverage_summary.complete);
    let events = StructureRunQueryService::new()
        .list_events(
            &active_case(&fixture),
            &StructureRunPageRequestDto {
                run_id: owner.key.run_id.clone(),
                cursor: None,
                limit: 128,
                page_bytes: 1024 * 1024,
            },
        )
        .unwrap();
    let analysis = events
        .entries
        .iter()
        .find_map(|event| match &event.event {
            StructureRunEventPayloadDto::GoalResultRecorded { result }
                if result.goal == "analyze" =>
            {
                Some(result)
            }
            _ => None,
        })
        .unwrap();
    assert_eq!(analysis.consumer_id, target_id);
    assert_eq!(analysis.profile_id.as_deref(), Some("native-artifacts"));
    assert_eq!(
        analysis.status,
        StructureTargetStatusDto::UnsupportedFeature
    );
    assert_eq!(
        analysis.diagnostic,
        Some(StructureGoalDiagnosticDto::UnsupportedScope)
    );
    assert_eq!(
        analysis.error_json.as_deref(),
        Some(
            serde_json::to_string(&StructureGoalFailure::UnsupportedScope)
                .unwrap()
                .as_str()
        )
    );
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
            StructureRunEventPayloadDto::GoalSupportRecorded { support }
                if support.goal == "range_read" =>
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

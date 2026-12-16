use domain::structure::{
    ActivityState, RunState, StructureGoal, StructureGoalFailure, TargetStatus,
};
use persistence_sqlite::repositories::RunPageRequest;
use persistence_sqlite::repositories::RunRecord;
use persistence_sqlite::repositories::StructureRunRepo;
use serde_json::{json, Value};
use std::path::Path;

pub fn require_confirmed_completion(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    current: &RunRecord,
) -> Value {
    assert!(matches!(
        current.state,
        RunState::Succeeded | RunState::Partial
    ));
    let owner = &current.registration.owner;
    let repository = StructureRunRepo::new(connection);
    let mut cursor = None;
    let mut corrupted = 0;
    loop {
        let page = repository
            .list_activities(
                &owner.key,
                &owner.attempt_id,
                RunPageRequest {
                    cursor,
                    ..Default::default()
                },
            )
            .unwrap();
        for row in page.entries {
            let activity = row.registration.activity;
            assert_eq!(activity.state, ActivityState::Succeeded);
            if row.registration.definition["work"]["adapterId"] != "native-processing" {
                continue;
            }
            let definition: structure_runtime::structure_runtime::ActivityDefinition =
                serde_json::from_value(row.registration.definition).unwrap();
            let result = persistence_source::analysis_results::read_analysis_result(
                root,
                &definition.subject.source().unwrap().source,
                activity.output_receipt.as_deref().unwrap(),
            )
            .unwrap();
            let output: import_core::native_processing_service::NativeProcessingResult =
                serde_json::from_value(result.output).unwrap();
            assert_eq!(output.counts.retryable_failures, 0);
            if output.counts.failed_inputs > 0 {
                assert_eq!(
                    output.kind,
                    import_core::native_processing_service::NativeProcessingKind::Artifacts
                );
                let diagnostics: domain::analysis_query::AnalysisDiagnosticCountsDto =
                    serde_json::from_value(output.details["diagnosticCounts"].clone()).unwrap();
                assert_eq!(diagnostics.read_failures, 0);
                assert_eq!(output.counts.failed_inputs, diagnostics.corrupt_inputs);
                corrupted += diagnostics.corrupt_inputs;
            }
        }
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    let goals = repository
        .goal_results(&owner.key, &owner.attempt_id)
        .unwrap();
    for goal in &goals {
        if goal.status == TargetStatus::Partial {
            assert_eq!(goal.goal, StructureGoal::Analyze);
            assert_eq!(goal.error, Some(StructureGoalFailure::IncompleteOutput));
        } else {
            assert_eq!(goal.status, TargetStatus::Verified);
        }
    }
    assert_eq!(current.state == RunState::Partial, corrupted > 0);
    json!({"runState":current.state,"corruptInputs":corrupted,
        "readFailures":0,"retryableFailures":0,"goals":goals})
}

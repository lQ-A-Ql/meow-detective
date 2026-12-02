use std::collections::BTreeSet;

use domain::structure::{
    StructureGoal, StructureGoalFailure, StructureGoalReport, StructureGoalResult, TargetStatus,
};

fn missing() -> StructureGoalResult {
    StructureGoalResult {
        consumer_id: "selected-consumer".into(),
        goal: StructureGoal::Analyze,
        profile_id: Some("native-timeline".into()),
        status: TargetStatus::UnsupportedFeature,
        work_keys: BTreeSet::new(),
        evidence_ids: BTreeSet::new(),
        error: Some(StructureGoalFailure::MissingProducer {
            producer_id: "native-processing/process-timeline".into(),
        }),
    }
}

#[test]
fn named_missing_producer_metadata_round_trips_without_read_evidence() {
    let report = StructureGoalReport::new(vec![missing()]).unwrap();
    let json = serde_json::to_value(&report).unwrap();
    assert_eq!(
        serde_json::from_value::<StructureGoalReport>(json).unwrap(),
        report
    );
}

#[test]
fn report_rejects_duplicate_requirements_and_unknown_nested_fields() {
    assert!(StructureGoalReport::new(vec![missing(), missing()]).is_err());
    let report = StructureGoalReport::new(vec![missing()]).unwrap();
    let mut json = serde_json::to_value(report).unwrap();
    json["results"][0]["error"]["attemptId"] = "unrelated".into();
    assert!(serde_json::from_value::<StructureGoalReport>(json).is_err());
}

#[test]
fn analysis_metadata_requires_a_profile_and_proof_for_verified_status() {
    let mut result = missing();
    result.profile_id = None;
    assert!(result.validate().is_err());
    let mut result = missing();
    result.status = TargetStatus::Verified;
    result.error = None;
    assert!(result.validate().is_err());
}

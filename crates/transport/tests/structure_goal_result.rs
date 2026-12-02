use std::collections::BTreeSet;

use transport::dto::{StructureGoalResultDto, StructureTargetStatusDto};

#[test]
fn named_goal_failure_dto_round_trips_and_rejects_unbound_success() {
    let result = StructureGoalResultDto {
        consumer_id: "selected-consumer".into(),
        goal: "analyze".into(),
        profile_id: Some("native-artifacts".into()),
        status: StructureTargetStatusDto::UnsupportedFeature,
        work_keys: BTreeSet::new(),
        evidence_ids: BTreeSet::new(),
        error_json: Some(r#"{"kind":"unsupported_platform","platform":"unknown"}"#.into()),
        diagnostic: None,
    };
    let json = serde_json::to_value(&result).unwrap();
    assert_eq!(
        serde_json::from_value::<StructureGoalResultDto>(json.clone()).unwrap(),
        result
    );
    let mut unknown = json;
    unknown["attemptId"] = "other".into();
    assert!(serde_json::from_value::<StructureGoalResultDto>(unknown).is_err());
    let mut success = result;
    success.status = StructureTargetStatusDto::Verified;
    success.error_json = None;
    assert!(success.validate().is_err());
}

#[test]
fn segmented_goal_events_round_trip_and_preserve_typed_goal_identity() {
    use transport::dto::{
        StructureGoalMetadataDto, StructureGoalSupportDto, StructureRunEventPayloadDto,
    };
    let header = StructureRunEventPayloadDto::GoalResultRecorded {
        result: StructureGoalMetadataDto {
            consumer_id: "consumer".into(),
            goal: "analyze".into(),
            profile_id: Some("native-timeline".into()),
            status: StructureTargetStatusDto::Verified,
            error_json: None,
            diagnostic: None,
        },
    };
    let support = StructureRunEventPayloadDto::GoalSupportRecorded {
        support: StructureGoalSupportDto {
            consumer_id: "consumer".into(),
            goal: "analyze".into(),
            profile_id: Some("native-timeline".into()),
            work_key: "actual-work-reference".into(),
            evidence_id: Some("actual-receipt-reference".into()),
        },
    };
    for event in [header, support.clone()] {
        let json = serde_json::to_value(&event).unwrap();
        assert_eq!(
            serde_json::from_value::<StructureRunEventPayloadDto>(json).unwrap(),
            event
        );
    }
    let mut invalid = serde_json::to_value(support).unwrap();
    invalid["support"]["profileId"] = serde_json::Value::Null;
    assert!(serde_json::from_value::<StructureRunEventPayloadDto>(invalid).is_err());
}

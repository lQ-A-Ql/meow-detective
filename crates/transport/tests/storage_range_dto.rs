use serde_json::json;
use transport::dto::{StorageRangePlanDto, StorageRangePlanRequestDto};

#[test]
fn request_round_trip_retains_decimal_u64_text() {
    let wire = json!({
        "sourceId": "registered-source",
        "start": "9007199254740993",
        "length": "18446744073709551615"
    });
    let request: StorageRangePlanRequestDto = serde_json::from_value(wire.clone()).unwrap();
    assert_eq!(request.start.parse::<u64>().unwrap(), 9_007_199_254_740_993);
    assert_eq!(request.length.parse::<u64>().unwrap(), u64::MAX);
    assert_eq!(serde_json::to_value(&request).unwrap(), wire);
}

#[test]
fn response_round_trip_keeps_complete_plan_as_opaque_json_text() {
    let plan_json = r#"{"viewId":"view","targetId":"target","rootOperationId":"root","operations":[{"id":"root","viewId":"view","outputSpace":"physical_byte","outputRange":{"start":9007199254740993,"length":4096},"operation":{"kind":"read_backing_range","backing":{"capture":{"source":{"caseId":"case","sourceId":"registered-source","revision":18446744073709551615},"acquisitionId":"capture"},"instanceId":"instance","changeToken":"change"},"range":{"start":9007199254740993,"length":4096}}}]}"#;
    let response = StorageRangePlanDto {
        source_id: "registered-source".into(),
        source_revision: u64::MAX.to_string(),
        plan_json: plan_json.into(),
    };
    let wire = serde_json::to_value(&response).unwrap();
    assert_eq!(wire.as_object().unwrap().len(), 3);
    assert_eq!(wire["sourceRevision"], "18446744073709551615");
    assert_eq!(wire["planJson"], plan_json);
    let restored: StorageRangePlanDto = serde_json::from_value(wire).unwrap();
    assert_eq!(restored, response);
    assert_eq!(restored.plan_json, plan_json);
}

#[test]
fn request_rejects_json_numbers_and_additional_fields() {
    for wire in [
        json!({"sourceId": "source", "start": 0, "length": "1"}),
        json!({"sourceId": "source", "start": "0", "length": 1}),
        json!({"sourceId": "source", "start": "0", "length": "1", "sourceRevision": "2"}),
        json!({"sourceId": "source", "start": "0", "length": "1", "hostPath": "evidence.raw"}),
    ] {
        assert!(serde_json::from_value::<StorageRangePlanRequestDto>(wire).is_err());
    }
}

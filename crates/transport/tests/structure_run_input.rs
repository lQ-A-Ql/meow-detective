use serde_json::{json, Value};
use transport::dto::{
    StructureRunDtoError, StructureRunInputDto, StructureRunInputRequestDto,
    MAX_STRUCTURE_RUN_PAGE_BYTES,
};

const DEFINITION: &str = r#"{"kind":"source_bootstrap","schemaVersion":1,"stage":"source_freeze","bootstrap":{"schemaVersion":1,"input":{"caseId":"case","ticketId":"ticket","sourceId":"source","acquisitionId":"acquisition"},"requestSha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","sourceKind":"raw_file"},"inputSubjectId":"input","dependencies":[]}"#;
const FAILED: &str = r#"{"state":"failed","definition":{"schemaVersion":1,"input":{"caseId":"case","ticketId":"ticket","sourceId":"source","acquisitionId":"acquisition"},"requestSha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","sourceKind":"raw_file"},"failure":{"kind":"resource_limit","resource":"bytes","required":18446744073709551615,"limit":9007199254740993}}"#;

fn wire() -> Value {
    json!({
        "runId": "run",
        "attemptId": "attempt",
        "ticketId": "ticket",
        "workKey": "work",
        "inputSubjectId": "input",
        "definitionJson": DEFINITION,
        "resultJson": FAILED,
    })
}

#[test]
fn input_request_round_trips_only_logical_run_attempt_ticket_identifiers() {
    let value = json!({"runId": "run", "attemptId": "attempt", "ticketId": "ticket"});
    let request: StructureRunInputRequestDto = serde_json::from_value(value.clone()).unwrap();
    request.validate().unwrap();
    assert_eq!(serde_json::to_value(&request).unwrap(), value);
    let mut unknown = value.clone();
    unknown["sourcePath"] = "arbitrary-host-path".into();
    assert!(serde_json::from_value::<StructureRunInputRequestDto>(unknown).is_err());
    for name in ["runId", "attemptId", "ticketId"] {
        for invalid in [json!(""), json!(" "), json!("\u{0000}"), json!(17)] {
            let mut input = value.clone();
            input[name] = invalid;
            assert!(serde_json::from_value::<StructureRunInputRequestDto>(input).is_err());
        }
    }
    let mut longest = value.clone();
    longest["ticketId"] = "t".repeat(1024).into();
    assert!(serde_json::from_value::<StructureRunInputRequestDto>(longest).is_ok());
    let mut oversized = value;
    oversized["ticketId"] = "t".repeat(1025).into();
    assert!(serde_json::from_value::<StructureRunInputRequestDto>(oversized).is_err());
}

#[test]
fn input_result_preserves_domain_json_text_and_unsigned_integer_precision() {
    let value = wire();
    let result: StructureRunInputDto = serde_json::from_value(value.clone()).unwrap();
    result.validate().unwrap();
    assert_eq!(result.definition_json, DEFINITION);
    assert_eq!(result.result_json, FAILED);
    assert_eq!(serde_json::to_value(&result).unwrap(), value);
    let restored: StructureRunInputDto =
        serde_json::from_str(&serde_json::to_string(&result).unwrap()).unwrap();
    assert_eq!(restored, result);
    let body: Value = serde_json::from_str(&result.result_json).unwrap();
    assert_eq!(body["failure"]["required"].as_u64(), Some(u64::MAX));
    assert_eq!(
        body["failure"]["limit"].as_u64(),
        Some(9_007_199_254_740_993)
    );
}

#[test]
fn input_response_requires_bounded_json_text_and_complete_identifiers() {
    for field in ["definitionJson", "resultJson"] {
        for invalid in [
            json!(""),
            json!("{}"),
            json!("[]"),
            json!("null"),
            json!("malformed"),
            json!({"state": "failed"}),
            json!(format!(
                r#"{{"content":"{}"}}"#,
                "x".repeat(MAX_STRUCTURE_RUN_PAGE_BYTES as usize)
            )),
        ] {
            let mut input = wire();
            input[field] = invalid;
            assert!(serde_json::from_value::<StructureRunInputDto>(input).is_err());
        }
    }
    for field in [
        "runId",
        "attemptId",
        "ticketId",
        "workKey",
        "inputSubjectId",
    ] {
        let mut input = wire();
        input[field] = "".into();
        assert!(serde_json::from_value::<StructureRunInputDto>(input).is_err());
    }
    let mut input = wire();
    input["unexpected"] = true.into();
    assert!(serde_json::from_value::<StructureRunInputDto>(input).is_err());
    let mut input: StructureRunInputDto = serde_json::from_value(wire()).unwrap();
    input.work_key.clear();
    assert_eq!(
        input.validate(),
        Err(StructureRunDtoError::InvalidText("workKey"))
    );
}

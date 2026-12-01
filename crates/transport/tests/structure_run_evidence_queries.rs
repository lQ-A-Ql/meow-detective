use serde_json::{json, Value};
use transport::dto::{StructureReceiptDto, StructureReceiptRequestDto, StructureRunEventPageDto};

fn page() -> Value {
    json!({
        "runId": "run",
        "attemptId": "current",
        "queryVersion": "query",
        "eventSequence": "9007199254741000",
        "entries": [
            {"runId":"run","attemptId":"previous","sequence":"9007199254740993",
             "event":{"kind":"state_changed","state":"interrupted"}},
            {"runId":"run","attemptId":"current","sequence":"9007199254740994",
             "event":{"kind":"state_changed","state":"queued"}}
        ]
    })
}

#[test]
fn event_pages_preserve_exact_sequence_and_multiple_attempts() {
    let wire = page();
    let value: StructureRunEventPageDto = serde_json::from_value(wire.clone()).unwrap();
    value.validate().unwrap();
    assert_eq!(serde_json::to_value(value).unwrap(), wire);
}

#[test]
fn event_pages_reject_foreign_runs_reordering_and_values_after_the_snapshot() {
    for (path, changed) in [
        ("/entries/0/runId", json!("foreign")),
        ("/entries/1/sequence", json!("9007199254740993")),
        ("/entries/1/sequence", json!("9007199254741001")),
        ("/eventSequence", json!(9007199254741000_u64)),
        ("/queryVersion", json!("")),
    ] {
        let mut wire = page();
        *wire.pointer_mut(path).unwrap() = changed;
        assert!(serde_json::from_value::<StructureRunEventPageDto>(wire).is_err());
    }
}

fn receipt() -> Value {
    json!({
        "runId":"run","attemptId":"attempt","receiptId":"receipt",
        "receiptJson":r#"{"kind":"range","receipt":{"id":"receipt","attempt":{"attemptId":"attempt","owner":"owner"},"bytesVerified":18446744073709551615}}"#
    })
}

#[test]
fn receipt_query_and_result_preserve_native_json_as_text() {
    let request = json!({"runId":"run","attemptId":"attempt","receiptId":"receipt"});
    let query: StructureReceiptRequestDto = serde_json::from_value(request.clone()).unwrap();
    query.validate().unwrap();
    assert_eq!(serde_json::to_value(query).unwrap(), request);
    let wire = receipt();
    let value: StructureReceiptDto = serde_json::from_value(wire.clone()).unwrap();
    value.validate().unwrap();
    assert_eq!(serde_json::to_value(value).unwrap(), wire);
}

#[test]
fn receipt_outer_fields_must_match_the_embedded_id_and_attempt() {
    for (field, changed) in [
        ("receiptId", json!("other-receipt")),
        ("attemptId", json!("other-attempt")),
        ("runId", json!("")),
        ("receiptJson", json!(r#"{"kind":"unknown","receipt":{}}"#)),
        (
            "receiptJson",
            json!(r#"{"kind":"range","receipt":{"id":"receipt"}}"#),
        ),
    ] {
        let mut wire = receipt();
        wire[field] = changed;
        assert!(serde_json::from_value::<StructureReceiptDto>(wire).is_err());
    }
    let mut request = json!({"runId":"run","attemptId":"attempt","receiptId":"receipt"});
    request["sourcePath"] = json!("unauthorized");
    assert!(serde_json::from_value::<StructureReceiptRequestDto>(request).is_err());
}

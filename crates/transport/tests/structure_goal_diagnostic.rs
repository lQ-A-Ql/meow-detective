use serde_json::{json, Value};
use transport::dto::{StructureGoalResultDto, StructureRunEventDto};
use transport::errors::ApiErrorDto;
use transport::CommandError;

fn round_trip(diagnostic: Value, status: &str, error_json: &str) {
    let result = json!({
        "consumerId": "consumer",
        "goal": "analyze",
        "profileId": "native-artifacts",
        "status": status,
        "workKeys": [],
        "evidenceIds": [],
        "errorJson": error_json,
        "diagnostic": diagnostic,
    });
    let decoded: StructureGoalResultDto = serde_json::from_value(result.clone()).unwrap();
    decoded.validate().unwrap();
    assert_eq!(serde_json::to_value(&decoded).unwrap(), result);
    assert_eq!(
        serde_json::from_str::<StructureGoalResultDto>(&serde_json::to_string(&decoded).unwrap())
            .unwrap(),
        decoded
    );
    let mut metadata = result;
    metadata.as_object_mut().unwrap().remove("workKeys");
    metadata.as_object_mut().unwrap().remove("evidenceIds");
    let event = json!({
        "runId": "run",
        "attemptId": "attempt",
        "sequence": "18446744073709551615",
        "event": {"kind": "goal_result_recorded", "result": metadata},
    });
    let decoded: StructureRunEventDto = serde_json::from_value(event.clone()).unwrap();
    decoded.validate().unwrap();
    assert_eq!(serde_json::to_value(&decoded).unwrap(), event);
    assert_eq!(
        serde_json::from_str::<StructureRunEventDto>(&serde_json::to_string(&decoded).unwrap())
            .unwrap(),
        decoded
    );
}

#[test]
fn goal_diagnostic_variants_round_trip_in_results_and_events() {
    for diagnostic in [
        json!({"kind":"missing_producer","producerId":"native-processing/process-artifacts"}),
        json!({"kind":"unsupported_platform","platform":"unknown"}),
        json!({"kind":"unsupported_scope"}),
        json!({"kind":"unsupported_goal"}),
        json!({"kind":"incomplete_output"}),
    ] {
        let error = serde_json::to_string(&diagnostic).unwrap();
        round_trip(diagnostic, "needs_evidence", &error);
    }
}

#[test]
fn target_diagnostic_variants_round_trip_in_results_and_events() {
    let failures = [
        (
            "needs_evidence",
            json!({"kind":"missing_capabilities","capabilities":["block_range","namespace"]}),
        ),
        (
            "needs_evidence",
            json!({"kind":"missing_evidence","requirement":"backing_version"}),
        ),
        (
            "unsupported_feature",
            json!({"kind":"unsupported_feature","capability":"file_range"}),
        ),
        (
            "corrupt_metadata",
            json!({"kind":"corrupt_metadata","reason":"invalid_checksum"}),
        ),
        (
            "conflicted",
            json!({"kind":"conflicted","reason":"input_changed"}),
        ),
        ("cancelled", json!({"kind":"cancelled","scope":"source"})),
        ("failed", json!({"kind":"io_unavailable"})),
        ("failed", json!({"kind":"deadline_exceeded"})),
        (
            "needs_evidence",
            json!({"kind":"required_dependency_failed"}),
        ),
    ];
    for (status, failure) in failures {
        let diagnostic = json!({"kind":"target","failure":failure});
        let error = serde_json::to_string(&diagnostic).unwrap();
        round_trip(diagnostic, status, &error);
    }
}

#[test]
fn resource_diagnostics_preserve_u64_text_and_original_numeric_error_json() {
    for resource in [
        "bytes",
        "metadata",
        "readers",
        "handles",
        "workers",
        "cpu",
        "catalogs",
        "io_domains",
        "active_work",
        "dependency_depth",
        "mapping_nodes",
        "read_operations",
        "dependency_edges",
    ] {
        let error = format!(
            r#"{{"kind":"target","failure":{{"kind":"resource_limit","resource":"{resource}","required":18446744073709551615,"limit":9007199254740993}}}}"#
        );
        round_trip(
            json!({"kind":"target","failure":{
                "kind":"resource_limit","resource":resource,
                "required":"18446744073709551615","limit":"9007199254740993",
            }}),
            "failed",
            &error,
        );
        let native: Value = serde_json::from_str(&error).unwrap();
        assert_eq!(native["failure"]["required"].as_u64(), Some(u64::MAX));
        assert_eq!(
            native["failure"]["limit"].as_u64(),
            Some(9_007_199_254_740_993)
        );
    }
}

#[test]
fn resource_diagnostics_reject_numeric_or_noncanonical_u64_projection() {
    for invalid in [
        json!(9_007_199_254_740_993_u64),
        json!("01"),
        json!("+1"),
        json!("-1"),
        json!("18446744073709551616"),
    ] {
        let wire = json!({
            "consumerId":"consumer","goal":"analyze","profileId":"native-artifacts",
            "status":"failed","workKeys":[],"evidenceIds":[],
            "errorJson":r#"{"kind":"target","failure":{"kind":"resource_limit","resource":"bytes","required":18446744073709551615,"limit":0}}"#,
            "diagnostic":{"kind":"target","failure":{
                "kind":"resource_limit","resource":"bytes","required":invalid,"limit":"0",
            }},
        });
        assert!(serde_json::from_value::<StructureGoalResultDto>(wire).is_err());
    }
}

#[test]
fn public_command_errors_round_trip_through_the_existing_api_error_dto() {
    for (error, category) in [
        (
            CommandError::invalid_input("Invalid structure request"),
            "validation",
        ),
        (
            CommandError::unsupported("Unsupported structure goal"),
            "unsupported",
        ),
        (CommandError::io("Source unavailable"), "io"),
        (CommandError::parser("Invalid structure metadata"), "parser"),
        (CommandError::security("Source access denied"), "security"),
        (
            CommandError::external("External dependency unavailable"),
            "external",
        ),
        (
            CommandError::timeout("Structure request timed out"),
            "timeout",
        ),
        (
            CommandError::cancelled("Structure request cancelled"),
            "cancelled",
        ),
        (
            CommandError::internal("Structure invariant failed"),
            "internal",
        ),
    ] {
        let wire = serde_json::to_value(&error).unwrap();
        let decoded: ApiErrorDto =
            serde_json::from_str(&serde_json::to_string(&error).unwrap()).unwrap();
        assert_eq!(decoded.category.as_deref(), Some(category));
        assert_eq!(serde_json::to_value(decoded).unwrap(), wire);
    }
}

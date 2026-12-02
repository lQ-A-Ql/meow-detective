use std::fmt::Debug;

use serde::{de::DeserializeOwned, Serialize};
use serde_json::{json, Value};
use transport::dto::{
    StructureActivityDto, StructureActivityPageDto, StructureActivityStateDto,
    StructureRunCancelRequestDto, StructureRunDtoError, StructureRunEventDto,
    StructureRunEventPayloadDto, StructureRunPageRequestDto, StructureRunRequestDto,
    StructureRunRetryRequestDto, StructureRunScopeDto, StructureRunSubmissionDto,
    StructureRunSubmissionResultDto, StructureRunSummaryDto, StructureTargetDto,
    StructureTargetPageDto, StructureTargetStatusDto, MAX_STRUCTURE_RUN_CURSOR_BYTES,
    MAX_STRUCTURE_RUN_PAGE_BYTES, MAX_STRUCTURE_RUN_PAGE_LIMIT, MAX_STRUCTURE_RUN_SUBMISSION_BYTES,
    MAX_STRUCTURE_RUN_TARGETS,
};

const SUBMISSION: &str = r#"{
  "caseId":"case",
  "inputs":[{"kind":"registered","capture":{"source":{"caseId":"case","sourceId":"source","revision":18446744073709551615},"acquisitionId":"capture"}}],
  "targets":[{"kind":"block","viewId":"view","range":{"start":9007199254740993,"length":4096}}],
  "versionSelection":{"kind":"current"},
  "goals":["range_read"],
  "analysisProfiles":[],
  "resourcePolicy":{"bytes":18446744073709551615,"readers":1,"handles":2,"cpu":1,"ioDomains":1,"priority":"normal","activeWorkItems":32,"pageRows":512,"pageBytes":4096},
  "adapterHints":[]
}"#;
const COVERAGE: &str = r#"{"space":"bytes","coverage":{"targetSize":18446744073709551615,"requested":[{"start":9007199254740993,"length":4096}],"verified":[{"start":9007199254740993,"length":4096}],"nativeHoles":[],"unknown":[],"unreadable":[]}}"#;
const PLAN: &str = r#"{"viewId":"view","targetId":"target","rootOperationId":"root","operations":[{"id":"root","viewId":"view","outputSpace":"physical_byte","outputRange":{"start":9007199254740993,"length":4096},"operation":{"kind":"read_backing_range","backing":{"capture":{"source":{"caseId":"case","sourceId":"source","revision":18446744073709551615},"acquisitionId":"capture"},"instanceId":"instance","changeToken":"change"},"range":{"start":9007199254740993,"length":4096}}}]}"#;
const RESULT: &str = r#"{"targetId":"target","status":"verified","requiredCapabilities":["block_range"],"evidenceIds":["receipt"],"coverage":{"space":"bytes","coverage":{"targetSize":18446744073709551615,"requested":[{"start":9007199254740993,"length":4096}],"verified":[{"start":9007199254740993,"length":4096}],"nativeHoles":[],"unknown":[],"unreadable":[]}}}"#;

fn round_trip<T: DeserializeOwned + Serialize + PartialEq + Debug>(wire: Value) -> T {
    let value: T = serde_json::from_value(wire.clone()).unwrap();
    assert_eq!(serde_json::to_value(&value).unwrap(), wire);
    let restored: T = serde_json::from_str(&serde_json::to_string(&value).unwrap()).unwrap();
    assert_eq!(restored, value);
    value
}

fn reject_unknown<T: DeserializeOwned>(mut wire: Value) {
    wire["unexpected"] = json!(true);
    assert!(serde_json::from_value::<T>(wire).is_err());
}

fn reject_fields<T: DeserializeOwned>(wire: Value, field: &str, values: Vec<Value>) {
    assert!(serde_json::from_value::<T>(wire.clone()).is_ok());
    for value in values {
        let mut invalid = wire.clone();
        invalid[field] = value;
        assert!(serde_json::from_value::<T>(invalid).is_err());
    }
}

fn values(text: &str) -> Vec<Value> {
    serde_json::from_str(text).unwrap()
}

fn reject_target(target: StructureTargetDto, error: StructureRunDtoError) {
    assert_eq!(target.validate(), Err(error));
    let wire = serde_json::to_value(target).unwrap();
    let text = serde_json::to_string(&wire).unwrap();
    assert!(serde_json::from_str::<StructureTargetDto>(&text).is_err());
    assert!(serde_json::from_value::<StructureTargetDto>(wire.clone()).is_err());
    assert!(serde_json::from_value::<StructureTargetPageDto>(page(vec![wire])).is_err());
}

fn submission() -> Value {
    json!({"submissionJson": SUBMISSION, "clientRequestKey": "client-request"})
}

fn page_request() -> Value {
    json!({"runId": "run", "limit": 128, "pageBytes": 1048576})
}

fn summary() -> Value {
    json!({
        "runId": "run", "attemptId": "attempt", "state": "partial", "attemptNumber": 1,
        "eventSequence": "18446744073709551615", "queryVersion": "query-version",
        "targetCount": "9007199254740993", "activityCount": "18446744073709551615",
        "coverageJson": COVERAGE, "planJson": PLAN, "resultJson": RESULT
    })
}

fn target() -> Value {
    json!({
        "targetId": "target", "status": "verified",
        "coverageJson": COVERAGE, "resultJson": RESULT,
        "lineageSubjects": [],
        "sourceLineageSubjects": [],
        "coverageSummary": {
            "complete": true, "hasProvenPortion": true,
            "coverage": {
                "space": "bytes", "targetSize": "18446744073709551615",
                "requestedBytes": "4096", "verifiedBytes": "4096",
                "nativeHoleBytes": "0", "unknownBytes": "0", "unreadableBytes": "0",
                "requested": [{"start":"9007199254740993","length":"4096"}],
                "verified": [{"start":"9007199254740993","length":"4096"}],
                "nativeHoles": [], "unknown": [], "unreadable": []
            }
        }
    })
}

fn activity() -> Value {
    json!({
        "workKey": "work", "attemptId": "attempt", "targetId": "target", "state": "succeeded",
        "dependencies": ["parent"], "inputCapabilityIds": ["input"],
        "planJson": PLAN, "outputReceipt": "receipt", "resultJson": RESULT
    })
}

fn page(entries: Vec<Value>) -> Value {
    json!({
        "runId": "run", "attemptId": "attempt", "queryVersion": "query-version",
        "eventSequence": "18446744073709551615", "entries": entries,
        "nextCursor": "opaque_cursor-1"
    })
}

fn event(sequence: &str) -> Value {
    json!({
        "runId": "run", "attemptId": "attempt", "sequence": sequence,
        "event": {"kind": "target_recorded", "targetId": "target"}
    })
}

#[test]
fn submission_preserves_complete_domain_json_without_integer_conversion() {
    let request: StructureRunSubmissionDto = round_trip(submission());
    request.validate().unwrap();
    assert_eq!(request.submission_json, SUBMISSION);
    assert!(request.submission_json.contains("18446744073709551615"));
    assert!(request.submission_json.contains("9007199254740993"));
    reject_unknown::<StructureRunSubmissionDto>(submission());
}

#[test]
fn submission_requires_bounded_object_json_text_and_client_identity() {
    let mut invalid = values(
        r#"[""," ","{}","[]","null","{\"caseId\":}","{\"caseId\":\"case\"} trailing",{"caseId":"case"},0]"#,
    );
    let oversized = "a".repeat(MAX_STRUCTURE_RUN_SUBMISSION_BYTES);
    invalid.push(json!(format!(r#"{{"caseId":"{oversized}"}}"#)));
    reject_fields::<StructureRunSubmissionDto>(submission(), "submissionJson", invalid);
    let mut invalid = values(r#"[""," ","\n","client\u0000key"]"#);
    invalid.push(json!("a".repeat(513)));
    reject_fields::<StructureRunSubmissionDto>(submission(), "clientRequestKey", invalid);
    let mut request: StructureRunSubmissionDto = serde_json::from_value(submission()).unwrap();
    request.client_request_key.clear();
    assert!(request.validate().is_err());
}

#[test]
fn submission_result_and_run_query_round_trip_and_reject_unknown_fields() {
    let wire = json!({"runId": "run", "attemptId": "attempt", "state": "queued"});
    let result: StructureRunSubmissionResultDto = round_trip(wire.clone());
    result.validate().unwrap();
    reject_unknown::<StructureRunSubmissionResultDto>(wire);
    let wire = json!({"runId": "run"});
    let request: StructureRunRequestDto = round_trip(wire.clone());
    request.validate().unwrap();
    reject_unknown::<StructureRunRequestDto>(wire);
    for wire in [json!({}), json!({"runId": ""}), json!({"runId": 3})] {
        assert!(serde_json::from_value::<StructureRunRequestDto>(wire).is_err());
    }
}

#[test]
fn page_requests_validate_inclusive_row_and_byte_limits() {
    for (limit, bytes) in [
        (1, 1),
        (MAX_STRUCTURE_RUN_PAGE_LIMIT, MAX_STRUCTURE_RUN_PAGE_BYTES),
    ] {
        let request: StructureRunPageRequestDto = round_trip(json!({
            "runId": "run", "cursor": "opaque_cursor-1", "limit": limit, "pageBytes": bytes
        }));
        request.validate().unwrap();
    }
    reject_fields::<StructureRunPageRequestDto>(
        page_request(),
        "limit",
        values(r#"[0,513,-1,1.5,"1"]"#),
    );
    reject_fields::<StructureRunPageRequestDto>(
        page_request(),
        "pageBytes",
        values(r#"[0,4194305,-1,"4096"]"#),
    );
    let mut request: StructureRunPageRequestDto = round_trip(page_request());
    request.limit = 0;
    assert_eq!(request.validate(), Err(StructureRunDtoError::InvalidLimit));
    request.limit = 1;
    request.page_bytes = 0;
    assert_eq!(
        request.validate(),
        Err(StructureRunDtoError::InvalidPageBytes)
    );
    reject_unknown::<StructureRunPageRequestDto>(page_request());
}

#[test]
fn cursors_reject_empty_whitespace_control_non_ascii_and_oversized_tokens() {
    let mut invalid = values(r#"[""," ","a b","a\nb","中文",1,{}]"#);
    invalid.push(json!("a".repeat(MAX_STRUCTURE_RUN_CURSOR_BYTES + 1)));
    reject_fields::<StructureRunPageRequestDto>(page_request(), "cursor", invalid);
    let mut request: StructureRunPageRequestDto = round_trip(page_request());
    request.cursor = Some("\t".into());
    assert_eq!(request.validate(), Err(StructureRunDtoError::InvalidCursor));
    let wire = json!({
        "runId": "run", "cursor": "a".repeat(MAX_STRUCTURE_RUN_CURSOR_BYTES),
        "limit": 1, "pageBytes": 1
    });
    round_trip::<StructureRunPageRequestDto>(wire);
}

#[test]
fn cancellation_and_retry_require_explicit_run_or_targets_scope() {
    for scope in [
        json!({"kind": "run"}),
        json!({"kind": "targets", "targetIds": ["one", "two"]}),
    ] {
        round_trip::<StructureRunScopeDto>(scope.clone());
        let cancel = json!({"runId": "run", "scope": scope});
        round_trip::<StructureRunCancelRequestDto>(cancel.clone());
        reject_unknown::<StructureRunCancelRequestDto>(cancel);
        let retry = json!({"runId": "run", "scope": scope, "clientRequestKey": "retry-key"});
        round_trip::<StructureRunRetryRequestDto>(retry.clone());
        reject_unknown::<StructureRunRetryRequestDto>(retry);
    }
}

#[test]
fn invalid_scopes_reject_implicit_empty_duplicate_and_unknown_selections() {
    for scope in [
        json!({}),
        json!({"kind": "source"}),
        json!({"kind": "targets"}),
        json!({"kind": "targets", "targetIds": []}),
        json!({"kind": "targets", "targetIds": [""]}),
        json!({"kind": "targets", "targetIds": ["same", "same"]}),
        json!({"kind": "targets", "targetIds": ["one"], "caseId": "foreign"}),
        json!({"kind": "run", "targetIds": ["one"]}),
        json!({"kind": "run", "unexpected": true}),
    ] {
        assert!(serde_json::from_value::<StructureRunScopeDto>(scope.clone()).is_err());
        assert!(serde_json::from_value::<StructureRunCancelRequestDto>(
            json!({"runId": "run", "scope": scope})
        )
        .is_err());
        assert!(serde_json::from_value::<StructureRunRetryRequestDto>(
            json!({"runId": "run", "scope": scope, "clientRequestKey": "key"})
        )
        .is_err());
    }
    let scope = StructureRunScopeDto::Targets { target_ids: vec![] };
    assert_eq!(
        scope.validate(),
        Err(StructureRunDtoError::InvalidTargetScope)
    );
    let targets: Vec<_> = (0..=MAX_STRUCTURE_RUN_TARGETS)
        .map(|i| format!("target-{i}"))
        .collect();
    let scope = json!({"kind": "targets", "targetIds": targets});
    assert!(serde_json::from_value::<StructureRunScopeDto>(scope).is_err());
    for wire in [
        json!({"runId": "run", "scope": {"kind": "run"}}),
        json!({"runId": "run", "scope": {"kind": "run"}, "clientRequestKey": ""}),
    ] {
        assert!(serde_json::from_value::<StructureRunRetryRequestDto>(wire).is_err());
    }
}

#[test]
fn summary_retains_precise_counts_coverage_plan_and_result_text() {
    let summary: StructureRunSummaryDto = round_trip(summary());
    summary.validate().unwrap();
    assert_eq!(summary.event_sequence.parse::<u64>().unwrap(), u64::MAX);
    assert_eq!(summary.target_count, "9007199254740993");
    assert_eq!(summary.coverage_json.as_deref(), Some(COVERAGE));
    assert_eq!(summary.plan_json.as_deref(), Some(PLAN));
    assert_eq!(summary.result_json.as_deref(), Some(RESULT));
    reject_unknown::<StructureRunSummaryDto>(serde_json::to_value(summary).unwrap());
}

#[test]
fn decimal_fields_reject_numbers_signs_leading_zeros_and_u64_overflow() {
    let invalid = values(
        r#"[0,9007199254740993,"","-1","+1","00","01","1.0","1e3"," 1","1 ","١","18446744073709551616"]"#,
    );
    for field in ["eventSequence", "targetCount", "activityCount"] {
        reject_fields::<StructureRunSummaryDto>(summary(), field, invalid.clone());
    }
    reject_fields::<StructureRunEventDto>(event("1"), "sequence", invalid);
    let mut wire = summary();
    wire["eventSequence"] = json!("0");
    wire["targetCount"] = json!("0");
    wire["activityCount"] = json!("0");
    round_trip::<StructureRunSummaryDto>(wire);
}

#[test]
fn target_and_activity_pages_keep_native_json_text_and_snapshot_identifiers() {
    let target_page: StructureTargetPageDto = round_trip(page(vec![target()]));
    target_page.validate().unwrap();
    assert_eq!(target_page.entries[0].coverage_json, COVERAGE);
    assert_eq!(target_page.entries[0].result_json, RESULT);
    let activity_page: StructureActivityPageDto = round_trip(page(vec![activity()]));
    activity_page.validate().unwrap();
    assert_eq!(activity_page.entries[0].plan_json.as_deref(), Some(PLAN));
    assert_eq!(
        activity_page.entries[0].result_json.as_deref(),
        Some(RESULT)
    );
    assert_eq!(activity_page.entries[0].dependencies, ["parent"]);
    reject_unknown::<StructureTargetDto>(target());
    reject_unknown::<StructureTargetPageDto>(page(vec![target()]));
    reject_unknown::<StructureActivityDto>(activity());
    reject_unknown::<StructureActivityPageDto>(page(vec![activity()]));
}

#[test]
fn pages_allow_empty_results_and_reject_oversized_or_invalid_nested_entries() {
    round_trip::<StructureTargetPageDto>(page(vec![]));
    round_trip::<StructureActivityPageDto>(page(vec![]));
    let length = usize::from(MAX_STRUCTURE_RUN_PAGE_LIMIT) + 1;
    assert!(
        serde_json::from_value::<StructureTargetPageDto>(page(vec![target(); length])).is_err()
    );
    assert!(
        serde_json::from_value::<StructureActivityPageDto>(page(vec![activity(); length])).is_err()
    );
    let mut wire = page(vec![target()]);
    wire["entries"][0]["targetId"] = json!("");
    assert!(serde_json::from_value::<StructureTargetPageDto>(wire).is_err());
    let mut wire = page(vec![activity()]);
    wire["entries"][0]["dependencies"] = json!(["same", "same"]);
    assert!(serde_json::from_value::<StructureActivityPageDto>(wire).is_err());
    for wire in [page(vec![target()]), page(vec![activity()])] {
        let mut wire = wire;
        wire["nextCursor"] = json!("");
        assert!(serde_json::from_value::<StructureTargetPageDto>(wire.clone()).is_err());
        assert!(serde_json::from_value::<StructureActivityPageDto>(wire).is_err());
    }
}

#[test]
fn native_payload_fields_require_json_object_text() {
    let invalid = values(r#"["","{}","null","[]","{",{}]"#);
    for field in ["coverageJson", "planJson", "resultJson"] {
        reject_fields::<StructureRunSummaryDto>(summary(), field, invalid.clone());
    }
    for field in ["coverageJson", "resultJson"] {
        reject_fields::<StructureTargetDto>(target(), field, invalid.clone());
    }
    for field in ["planJson", "resultJson", "errorJson"] {
        reject_fields::<StructureActivityDto>(activity(), field, invalid.clone());
    }
}

#[test]
fn typed_event_payloads_round_trip_with_strict_variant_fields() {
    for payload in [
        json!({"kind": "state_changed", "state": "running"}),
        json!({"kind": "activity_registered", "workKey": "work"}),
        json!({"kind": "activity_state_changed", "workKey": "work", "state": "blocked"}),
        json!({"kind": "target_recorded", "targetId": "target"}),
        json!({"kind": "checkpoint_saved", "workKey": "work", "checkpointId": "checkpoint"}),
    ] {
        round_trip::<StructureRunEventPayloadDto>(payload.clone());
        reject_unknown::<StructureRunEventPayloadDto>(payload.clone());
        let mut wire = event("18446744073709551615");
        wire["event"] = payload;
        round_trip::<StructureRunEventDto>(wire.clone());
        reject_unknown::<StructureRunEventDto>(wire);
    }
}

#[test]
fn event_order_is_numeric_monotonic_across_attempts_and_scoped_to_run() {
    let previous: StructureRunEventDto = round_trip(event("9007199254740993"));
    let mut current: StructureRunEventDto = round_trip(event("9007199254740994"));
    current.attempt_id = "next-attempt".into();
    current.validate_after(&previous).unwrap();
    assert!(previous.validate_after(&current).is_err());
    assert!(current.validate_after(&current).is_err());
    current.run_id = "other-run".into();
    assert!(current.validate_after(&previous).is_err());
    assert!(serde_json::from_value::<StructureRunEventDto>(event("0")).is_err());
    let nine: StructureRunEventDto = round_trip(event("9"));
    let ten: StructureRunEventDto = round_trip(event("10"));
    ten.validate_after(&nine).unwrap();
}

#[test]
fn explicit_validation_rejects_invalid_programmatic_output_values() {
    let mut result: StructureRunSubmissionResultDto =
        serde_json::from_value(json!({"runId": "run", "attemptId": "attempt", "state": "queued"}))
            .unwrap();
    result.attempt_id.clear();
    assert!(result.validate().is_err());
    let mut wire = summary();
    wire["attemptNumber"] = json!(0);
    assert!(serde_json::from_value::<StructureRunSummaryDto>(wire).is_err());
    let mut run: StructureRunSummaryDto = serde_json::from_value(summary()).unwrap();
    run.event_sequence = "01".into();
    assert!(run.validate().is_err());
    let mut event: StructureRunEventDto = serde_json::from_value(event("1")).unwrap();
    event.sequence = "0".into();
    assert!(event.validate().is_err());
}

#[test]
fn activity_outcomes_validate_state_receipt_and_error_during_deserialization() {
    use StructureActivityStateDto::*;
    const IO: &str = r#"{"kind":"io_unavailable"}"#;
    const DEPENDENCY: &str = r#"{"kind":"required_dependency_failed"}"#;
    const CANCEL: &str = r#"{"kind":"cancelled","scope":"run"}"#;
    for (state, receipt, error, valid) in [
        (Pending, None, None, true),
        (Ready, None, None, true),
        (Admitted, None, None, true),
        (Running, None, None, true),
        (Succeeded, Some("receipt"), None, true),
        (Failed, None, Some(IO), true),
        (Blocked, None, Some(DEPENDENCY), true),
        (Cancelled, None, Some(CANCEL), true),
        (Pending, Some("receipt"), None, false),
        (Ready, Some("receipt"), None, false),
        (Admitted, Some("receipt"), None, false),
        (Running, Some("receipt"), None, false),
        (Running, None, Some(IO), false),
        (Succeeded, None, None, false),
        (Succeeded, Some(""), None, false),
        (Succeeded, Some("receipt"), Some(IO), false),
        (Failed, None, None, false),
        (Failed, Some("receipt"), Some(IO), false),
        (Blocked, None, None, false),
        (Blocked, Some("receipt"), Some(DEPENDENCY), false),
        (Cancelled, None, None, false),
        (Cancelled, Some("receipt"), Some(CANCEL), false),
    ] {
        let mut item: StructureActivityDto = serde_json::from_value(activity()).unwrap();
        item.state = state;
        item.output_receipt = receipt.map(str::to_owned);
        item.error_json = error.map(str::to_owned);
        item.result_json = None;
        assert_eq!(item.validate().is_ok(), valid, "{state:?}");
        let text = serde_json::to_string(&item).unwrap();
        assert_eq!(
            serde_json::from_str::<StructureActivityDto>(&text).is_ok(),
            valid
        );
        let wire = page(vec![serde_json::to_value(&item).unwrap()]);
        assert_eq!(
            serde_json::from_value::<StructureActivityPageDto>(wire).is_ok(),
            valid
        );
    }
}

#[test]
fn target_outcomes_validate_identity_status_and_exact_coverage_during_deserialization() {
    use StructureRunDtoError::TargetResultMismatch;
    let base: StructureTargetDto = serde_json::from_value(target()).unwrap();
    let mut item = base.clone();
    item.target_id = "different-target".into();
    reject_target(item, TargetResultMismatch("targetId"));
    let mut item = base.clone();
    item.status = StructureTargetStatusDto::Partial;
    reject_target(item, TargetResultMismatch("status"));
    let mut coverage: Value = serde_json::from_str(COVERAGE).unwrap();
    for field in ["requested", "verified"] {
        coverage["coverage"][field][0]["start"] = json!(9_007_199_254_740_992_u64);
    }
    let mut item = base.clone();
    item.coverage_json = serde_json::to_string(&coverage).unwrap();
    reject_target(item, TargetResultMismatch("coverageJson"));
    let mut item = base.clone();
    coverage = serde_json::from_str(COVERAGE).unwrap();
    coverage["coverage"]["targetSize"] = json!(u64::MAX - 1);
    item.coverage_json = serde_json::to_string(&coverage).unwrap();
    reject_target(item, TargetResultMismatch("coverageJson"));
    let mut item = base;
    item.coverage_json =
        serde_json::to_string_pretty(&serde_json::from_str::<Value>(COVERAGE).unwrap()).unwrap();
    assert_ne!(item.coverage_json, COVERAGE);
    round_trip::<StructureTargetDto>(serde_json::to_value(item).unwrap())
        .validate()
        .unwrap();
}

#[test]
fn target_lineage_reference_text_retains_generation_and_rejects_subject_substitution() {
    let mut wire = target();
    let reference = r#"{"kind":"target","generation":{"sourceRevision":{"caseId":"case","sourceId":"source","revision":18446744073709551615},"generation":"fixed-generation"},"targetId":"target"}"#;
    let source = r#"{"kind":"source_revision","sourceRevision":{"caseId":"case","sourceId":"source","revision":18446744073709551615}}"#;
    wire["lineageSubjects"] = json!([reference]);
    wire["sourceLineageSubjects"] = json!([source]);
    let restored: StructureTargetDto = round_trip(wire.clone());
    assert_eq!(restored.lineage_subjects, [reference]);
    assert_eq!(restored.source_lineage_subjects, [source]);
    wire["lineageSubjects"] = json!([source]);
    assert!(serde_json::from_value::<StructureTargetDto>(wire.clone()).is_err());
    wire["lineageSubjects"] =
        json!([reference.replace("\"targetId\":\"target\"", "\"targetId\":\"another\"")]);
    assert!(serde_json::from_value::<StructureTargetDto>(wire.clone()).is_err());
    wire["lineageSubjects"] = json!([reference]);
    wire["sourceLineageSubjects"] = json!([reference]);
    assert!(serde_json::from_value::<StructureTargetDto>(wire).is_err());
}

#[test]
fn target_projection_rejects_missing_fields_duplicate_identity_and_rounded_coverage() {
    for field in ["targetId", "status", "coverage"] {
        let mut result: Value = serde_json::from_str(RESULT).unwrap();
        result.as_object_mut().unwrap().remove(field);
        let mut item: StructureTargetDto = serde_json::from_value(target()).unwrap();
        item.result_json = serde_json::to_string(&result).unwrap();
        reject_target(item, StructureRunDtoError::InvalidJson("resultJson"));
    }
    let mut item: StructureTargetDto = serde_json::from_value(target()).unwrap();
    item.result_json = format!(r#"{{"targetId":"target",{}"#, &RESULT[1..]);
    reject_target(item, StructureRunDtoError::InvalidJson("resultJson"));
    let mut item: StructureTargetDto = serde_json::from_value(target()).unwrap();
    let mut coverage: Value = serde_json::from_str(COVERAGE).unwrap();
    coverage["coverage"]["targetSize"] = serde_json::from_str("18446744073709551616").unwrap();
    let mut result: Value = serde_json::from_str(RESULT).unwrap();
    result["coverage"] = coverage.clone();
    item.coverage_json = serde_json::to_string(&coverage).unwrap();
    item.result_json = serde_json::to_string(&result).unwrap();
    reject_target(item, StructureRunDtoError::InvalidJson("coverageJson"));
}

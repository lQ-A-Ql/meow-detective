use domain::structure::{
    RunKey, RunOwner, RunRequestEnvelope, RunState, StructureRunError, MAX_RUN_EVENT_SEQUENCE,
    MAX_RUN_REQUEST_BYTES,
};
use serde_json::json;

fn owner() -> RunOwner {
    RunOwner {
        key: RunKey {
            case_id: "case-a".into(),
            run_id: "run-a".into(),
        },
        attempt_id: "attempt-a".into(),
        owner_id: "process-a".into(),
    }
}

#[test]
fn run_state_transitions_distinguish_interruption_and_retry() {
    assert_eq!(
        RunState::Queued.transition(RunState::Running).unwrap(),
        RunState::Running
    );
    for state in [
        RunState::Succeeded,
        RunState::Partial,
        RunState::Failed,
        RunState::Cancelled,
        RunState::Interrupted,
    ] {
        RunState::Running.transition(state).unwrap();
        assert!(state.transition(RunState::Running).is_err());
        assert_eq!(state.is_terminal(), state != RunState::Interrupted);
        assert_eq!(state.allows_retry(), state != RunState::Succeeded);
    }
    assert!(!RunState::Queued.allows_retry());
    assert!(!RunState::Running.allows_retry());
    assert!(RunState::Queued.transition(RunState::Succeeded).is_err());
    assert!(RunState::Queued.transition(RunState::Partial).is_err());
    assert!(RunState::Queued.transition(RunState::Queued).is_err());
    RunState::Queued.transition(RunState::Interrupted).unwrap();
    RunState::Interrupted.transition(RunState::Queued).unwrap();
    for state in [
        RunState::Succeeded,
        RunState::Partial,
        RunState::Failed,
        RunState::Cancelled,
    ] {
        assert!(state.transition(RunState::Queued).is_err());
    }
}

#[test]
fn run_owner_identity_preserves_attempt_history_and_case_scope() {
    let original = owner();
    original.validate().unwrap();
    let identity = original.activity_run_id().unwrap();
    let mut changed = original.clone();
    changed.owner_id = "process-b".into();
    assert_eq!(identity, changed.activity_run_id().unwrap());
    changed.attempt_id = "attempt-b".into();
    assert_ne!(identity, changed.activity_run_id().unwrap());
    changed = original.clone();
    changed.key.case_id = "case-b".into();
    assert_ne!(identity, changed.activity_run_id().unwrap());
    let restored: RunOwner =
        serde_json::from_value(serde_json::to_value(original.clone()).unwrap()).unwrap();
    assert_eq!(restored, original);
    let mut encoded = serde_json::to_value(original).unwrap();
    encoded["attemptId"] = "\n".into();
    assert!(serde_json::from_value::<RunOwner>(encoded).is_err());
}

#[test]
fn invalid_identity_fields_fail_on_validate_and_deserialize() {
    for invalid in ["", "   ", "run\nid"] {
        let key = RunKey {
            case_id: "case".into(),
            run_id: invalid.into(),
        };
        assert!(key.validate().is_err());
        assert!(serde_json::from_value::<RunKey>(serde_json::to_value(key).unwrap()).is_err());
    }
    let mut owner = owner();
    owner.owner_id = "a".repeat(513);
    assert!(owner.validate().is_err());
    assert!(serde_json::from_value::<RunOwner>(json!({
        "key": {"caseId": "case", "runId": "run"}, "attemptId": "a", "ownerId": "b", "extra": 1
    }))
    .is_err());
}

#[test]
fn envelope_preserves_full_json_and_exact_integer_without_bootstrap_dependencies() {
    let payload = json!({
        "caseId": "case-a",
        "inputs": [{"kind": "intake", "ticketId": "ticket-a"}],
        "revision": u64::MAX,
        "resourcePolicy": {"bytes": 1536_u64 * 1024 * 1024}
    });
    let json = serde_json::to_string(&payload).unwrap();
    let envelope =
        RunRequestEnvelope::from_json("structure-submission-v1", "a".repeat(64), &json).unwrap();
    assert_eq!(envelope.payload, payload);
    assert_eq!(envelope.payload["revision"].as_u64(), Some(u64::MAX));
    envelope.require_case("case-a").unwrap();
    assert!(envelope.require_case("case-b").is_err());
    let encoded = serde_json::to_value(&envelope).unwrap();
    let restored: RunRequestEnvelope = serde_json::from_value(encoded).unwrap();
    assert_eq!(restored, envelope);
}

#[test]
fn envelope_rejects_invalid_json_digests_and_oversized_requests() {
    for json in ["{", "null", "[]", "\"text\""] {
        assert!(RunRequestEnvelope::from_json("request-v1", "a".repeat(64), json).is_err());
    }
    for digest in ["A".repeat(64), "a".repeat(63), "z".repeat(64)] {
        assert!(RunRequestEnvelope::from_json("request-v1", digest, "{}").is_err());
    }
    let excessive =
        serde_json::to_string(&json!({"data": "x".repeat(MAX_RUN_REQUEST_BYTES)})).unwrap();
    assert!(matches!(
        RunRequestEnvelope::from_json("request-v1", "a".repeat(64), &excessive),
        Err(StructureRunError::RequestTooLarge)
    ));
    assert_eq!(MAX_RUN_EVENT_SEQUENCE, i64::MAX as u64);
}

#[test]
fn envelope_deserialization_checks_shape_case_and_unknown_fields() {
    let valid = json!({"schema": "request-v1", "requestSha256": "a".repeat(64), "payload": {"caseId": "case-a"}});
    let envelope: RunRequestEnvelope = serde_json::from_value(valid.clone()).unwrap();
    envelope.require_case("case-a").unwrap();
    let mut changed = valid.clone();
    changed["payload"] = json!([]);
    assert!(serde_json::from_value::<RunRequestEnvelope>(changed).is_err());
    let mut changed = valid;
    changed["unexpected"] = true.into();
    assert!(serde_json::from_value::<RunRequestEnvelope>(changed).is_err());
    let envelope = RunRequestEnvelope::from_json("request-v1", "a".repeat(64), "{}").unwrap();
    assert!(envelope.require_case("case-a").is_err());
}

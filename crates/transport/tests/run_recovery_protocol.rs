use domain::{
    structure::{RunRecoveryCode, RunRecoveryFailure, RunRecoveryStage, RunReference, RunState},
    structure_query::RunSummary,
};
use prost::Message;
use transport::{
    proto::meow::structure::{query::v1 as wire, v1::RunState as WireRunState},
    structure_runs::summary_response,
};

fn summary(recovery_failure: Option<RunRecoveryFailure>) -> RunSummary {
    RunSummary {
        reference: RunReference {
            case_id: "case-a".into(),
            run_id: "original-run".into(),
            attempt_id: "original-attempt".into(),
            state: RunState::Succeeded,
        },
        attempt_number: 3,
        event_sequence: 9_007_199_254_740_993,
        query_version: "saved-recovery-version".into(),
        target_count: 2,
        activity_count: 5,
        discovery: None,
        plan: None,
        can_cancel: false,
        can_regenerate: false,
        recovery_failure,
    }
}

fn decode(summary: RunSummary) -> wire::RunSummary {
    let bytes = summary_response(Ok(summary));
    let response = wire::RunSummaryResponse::decode(bytes.as_slice()).unwrap();
    let Some(wire::run_summary_response::Result::Value(value)) = response.result else {
        panic!("a stored run summary must remain a successful typed response");
    };
    *value
}

#[test]
fn discovery_counters_are_present_only_for_discovery_runs() {
    let mut run = summary(None);
    assert!(decode(run.clone()).discovery.is_none());
    run.discovery = Some(domain::structure_query::DiscoveryUsage {
        steps: 21,
        step_limit: 16384,
        views: 4,
        view_limit: 4096,
        max_children: 2,
        child_limit: 256,
    });
    let usage = decode(run).discovery.unwrap();
    assert_eq!((usage.steps, usage.step_limit), (21, 16384));
    assert_eq!((usage.views, usage.view_limit), (4, 4096));
    assert_eq!((usage.max_children, usage.child_limit), (2, 256));
}

#[test]
fn recovery_failure_roundtrips_static_diagnostics_without_changing_the_original_run() {
    for (stage, code, expected_stage, expected_code, expected_message) in [
        (
            RunRecoveryStage::Preparation,
            RunRecoveryCode::ManifestMissing,
            "preparation",
            "manifest_missing",
            "The import manifest is missing; repair the evidence set and retry this run.",
        ),
        (
            RunRecoveryStage::Publication,
            RunRecoveryCode::ResultMissing,
            "publication",
            "result_missing",
            "A validated import result is missing; restore the result and retry publication.",
        ),
    ] {
        let result = decode(summary(Some(RunRecoveryFailure { stage, code })));
        let reference = result.reference.unwrap();
        assert_eq!(reference.case_id, "case-a");
        assert_eq!(reference.run_id, "original-run");
        assert_eq!(reference.attempt_id, "original-attempt");
        assert_eq!(reference.state, WireRunState::Succeeded as i32);
        assert_eq!(result.attempt_number, 3);
        assert_eq!(result.event_sequence, 9_007_199_254_740_993);
        assert_eq!(result.query_version, "saved-recovery-version");
        assert_eq!((result.target_count, result.activity_count), (2, 5));
        let failure = result.recovery_failure.unwrap();
        assert_eq!(failure.stage, expected_stage);
        assert_eq!(failure.code, expected_code);
        assert_eq!(failure.message, expected_message);
        assert!(failure.retryable);
    }
}

#[test]
fn a_summary_without_a_recovery_failure_does_not_create_one_during_encoding() {
    let result = decode(summary(None));
    assert!(result.recovery_failure.is_none());
    let reference = result.reference.unwrap();
    assert_eq!(reference.case_id, "case-a");
    assert_eq!(reference.run_id, "original-run");
    assert_eq!(reference.attempt_id, "original-attempt");
    assert_eq!(reference.state, WireRunState::Succeeded as i32);
    assert_eq!(result.event_sequence, 9_007_199_254_740_993);
}

#[test]
fn control_capabilities_roundtrip_without_inference_from_run_state_or_failure() {
    for allowed in [false, true] {
        let mut value = summary(None);
        value.can_cancel = allowed;
        value.can_regenerate = !allowed;
        let result = decode(value);
        assert_eq!(result.can_cancel, allowed);
        assert_eq!(result.can_regenerate, !allowed);
    }
}

#[test]
fn regeneration_request_roundtrips_and_rejects_target_scope() {
    use transport::{proto::meow::structure::v1 as control, structure_runs::retry_request};
    let mut wire = control::RetryRunRequest {
        case_id: "case-a".into(),
        run_id: "original-run".into(),
        scope: Some(control::RunScope {
            scope: Some(control::run_scope::Scope::Run(control::EntireRun {})),
        }),
        client_request_key: "same-regeneration".into(),
        regenerate_attempt_id: Some("original-attempt".into()),
    };
    let decoded = control::RetryRunRequest::decode(wire.encode_to_vec().as_slice()).unwrap();
    let request = retry_request(decoded).unwrap();
    assert_eq!(
        request.regenerate_attempt_id.as_deref(),
        Some("original-attempt")
    );
    assert_eq!(request.scope, domain::structure_query::RunScope::Run);
    wire.scope.as_mut().unwrap().scope =
        Some(control::run_scope::Scope::Targets(control::TargetScope {
            target_ids: vec!["target-a".into()],
        }));
    assert!(retry_request(wire).is_err());
}

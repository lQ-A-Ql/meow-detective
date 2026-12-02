use std::collections::BTreeSet;

use domain::structure::{
    ByteCoverage, CapabilityKind, EvidenceRequirement, OutcomeError, ResourceKind, TargetCoverage,
    TargetFailure, TargetResult, TargetStatus,
};

fn result(status: TargetStatus, error: Option<TargetFailure>) -> TargetResult {
    TargetResult {
        target_id: "empty-source-range".into(),
        status,
        required_capabilities: BTreeSet::from([CapabilityKind::BlockRange]),
        coverage: TargetCoverage::Bytes(ByteCoverage {
            target_size: 0,
            requested: vec![],
            verified: vec![],
            native_holes: vec![],
            unknown: vec![],
            unreadable: vec![],
        }),
        evidence_ids: BTreeSet::new(),
        error,
    }
}

#[test]
fn empty_byte_target_preserves_explicit_execution_failures() {
    for failure in [
        TargetFailure::IoUnavailable,
        TargetFailure::DeadlineExceeded,
        TargetFailure::ResourceLimit {
            resource: ResourceKind::Readers,
            required: 1,
            limit: 0,
        },
    ] {
        let value = result(TargetStatus::Failed, Some(failure));
        value.validate().unwrap();
        assert!(value.coverage.is_complete().unwrap());
        assert!(!value.coverage.has_proven_portion().unwrap());
        let json = serde_json::to_string(&value).unwrap();
        assert_eq!(serde_json::from_str::<TargetResult>(&json).unwrap(), value);
    }
}

#[test]
fn empty_byte_target_preserves_missing_evidence_and_failed_dependencies() {
    for failure in [
        TargetFailure::MissingCapabilities {
            capabilities: BTreeSet::from([CapabilityKind::BlockRange]),
        },
        TargetFailure::MissingEvidence {
            requirement: EvidenceRequirement::BackingVersion,
        },
        TargetFailure::RequiredDependencyFailed,
    ] {
        let value = result(TargetStatus::NeedsEvidence, Some(failure));
        value.validate().unwrap();
        let json = serde_json::to_string(&value).unwrap();
        assert_eq!(serde_json::from_str::<TargetResult>(&json).unwrap(), value);
    }
}

#[test]
fn verified_empty_byte_target_requires_a_real_receipt_reference() {
    let mut value = result(TargetStatus::Verified, None);
    assert_eq!(
        value.validate(),
        Err(OutcomeError::InconsistentTargetStatus)
    );
    value.evidence_ids.insert("receipt-empty-range".into());
    value.validate().unwrap();
    value.status = TargetStatus::Failed;
    value.error = Some(TargetFailure::IoUnavailable);
    assert_eq!(
        value.validate(),
        Err(OutcomeError::InconsistentTargetStatus)
    );
}

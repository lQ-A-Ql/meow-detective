use std::collections::BTreeSet;

use domain::evidence_lineage::{
    EvidenceScope, GenerationRef, ReceiptKind, ReceiptRef, VerificationClaim, VerificationKind,
};
use domain::structure::{
    CoverageContext, EventCoverage, EventOrdering, NamespaceCoverage, NativeSequenceRange,
    RuntimeComponent, RuntimeCoverage, SourceRevisionRef, TargetCoverage, VersionBoundary,
};

fn context() -> CoverageContext {
    CoverageContext {
        view_id: "native-view".into(),
        native_namespace: "native-namespace".into(),
        version: VersionBoundary::new(
            "native".into(),
            "generation".into(),
            "7".into(),
            "a".repeat(64),
        )
        .unwrap(),
    }
}

fn receipt() -> ReceiptRef {
    ReceiptRef::new(
        ReceiptKind::SourcePublication,
        GenerationRef::new(
            SourceRevisionRef {
                case_id: "case".into(),
                source_id: "source".into(),
                revision: 1,
            },
            "generation-7",
        )
        .unwrap(),
        "publication-receipt",
    )
    .unwrap()
}

fn rejects_substitution(
    original: &TargetCoverage,
    alternatives: Vec<TargetCoverage>,
    kind: VerificationKind,
) {
    let scope = EvidenceScope::for_coverage(original).unwrap();
    VerificationClaim::new(receipt(), kind, scope.clone(), Some(original.clone())).unwrap();
    for alternative in alternatives {
        alternative.validate().unwrap();
        assert_ne!(EvidenceScope::for_coverage(&alternative).unwrap(), scope);
        assert!(VerificationClaim::new(receipt(), kind, scope.clone(), Some(alternative)).is_err());
    }
}

#[test]
fn namespace_root_order_view_and_native_version_are_part_of_the_scope() {
    let original = NamespaceCoverage {
        manifest: None,
        context: context(),
        root_id: "root-a".into(),
        query_sha256: "b".repeat(64),
        ordering_id: "native-order".into(),
        pages: vec![],
    };
    let mut alternatives = vec![original.clone(); 4];
    alternatives[0].root_id = "root-b".into();
    alternatives[1].ordering_id = "different-order".into();
    alternatives[2].context.view_id = "another-view".into();
    alternatives[3].context.version.native_value = "8".into();
    rejects_substitution(
        &TargetCoverage::Namespace(original),
        alternatives
            .into_iter()
            .map(TargetCoverage::Namespace)
            .collect(),
        VerificationKind::NamespaceCoverage,
    );
}

#[test]
fn event_sequence_domain_and_native_order_are_part_of_the_scope() {
    let range = NativeSequenceRange {
        first: 1,
        last_inclusive: 8,
    };
    let original = EventCoverage {
        context: context(),
        sequence_domain: "boot-a".into(),
        native_ordering_id: "journal-sequence".into(),
        requested: vec![range],
        verified: vec![],
        native_gaps: vec![],
        unknown: vec![range],
        unreadable: vec![],
        ordering: EventOrdering::NativeSequence,
        event_clock: None,
        observation_clock: None,
        receipt_clock: None,
    };
    let mut alternatives = vec![original.clone(); 3];
    alternatives[0].sequence_domain = "boot-b".into();
    alternatives[1].native_ordering_id = "other-sequence".into();
    alternatives[2].context.version.native_value = "8".into();
    rejects_substitution(
        &TargetCoverage::Events(original),
        alternatives
            .into_iter()
            .map(TargetCoverage::Events)
            .collect(),
        VerificationKind::EventCoverage,
    );
}

#[test]
fn runtime_snapshot_and_native_view_cannot_be_substituted_in_a_verified_scope() {
    let component = RuntimeComponent::NativeState {
        native_kind: "captured-state".into(),
        native_id: "state-a".into(),
    };
    let original = RuntimeCoverage {
        context: context(),
        snapshot_id: "snapshot-a".into(),
        requested: BTreeSet::from([component.clone()]),
        captured: BTreeSet::new(),
        not_captured: BTreeSet::new(),
        unavailable: BTreeSet::new(),
        unknown: BTreeSet::from([component]),
    };
    let mut alternatives = vec![original.clone(); 2];
    alternatives[0].snapshot_id = "snapshot-b".into();
    alternatives[1].context.view_id = "other-view".into();
    rejects_substitution(
        &TargetCoverage::Runtime(original),
        alternatives
            .into_iter()
            .map(TargetCoverage::Runtime)
            .collect(),
        VerificationKind::RuntimeCoverage,
    );
}

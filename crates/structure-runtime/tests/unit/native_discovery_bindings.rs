use domain::structure::{
    AcquisitionId, ActivitySubject, ByteCoverage, ByteRange, CapabilityIntegrity, CapabilityKind,
    CapabilityRef, SourceCaptureRef, SourceRevisionRef, TargetCoverage,
};

use super::{
    output_capabilities, NativeInputBinding, NativeObservationKind, NativeObservationResult,
    BLUESTORE_CANDIDATE_ROLE, FILESYSTEM_CANDIDATE_ROLE, STORAGE_MEMBER_ROLE,
};

#[test]
fn probe_capabilities_preserve_input_coverage_and_distinguish_catalog_roles() {
    let capture = SourceCaptureRef::new(
        SourceRevisionRef {
            case_id: "case".into(),
            source_id: "disk".into(),
            revision: 7,
        },
        AcquisitionId("acquisition".into()),
    )
    .unwrap();
    let subject = ActivitySubject::Source {
        capture: capture.clone(),
    };
    let range = ByteRange::new(512, 512).unwrap();
    let capability = CapabilityRef::new(
        subject.identity().unwrap(),
        "disk-view".into(),
        CapabilityKind::AcquiredBytes,
        7,
        CapabilityIntegrity::NativeVerified {
            verifier_id: "native".into(),
            witness_digest: "a".repeat(64),
        },
        TargetCoverage::Bytes(ByteCoverage {
            target_size: 4096,
            requested: vec![range],
            verified: vec![range],
            native_holes: vec![],
            unknown: vec![],
            unreadable: vec![],
        }),
    )
    .unwrap();
    let input_ids = [capability.id.clone()].into();
    let mut result = NativeObservationResult {
        kind: NativeObservationKind::Probe,
        capture: capture.clone(),
        inputs: vec![NativeInputBinding {
            capture,
            capability,
        }],
        probe: serde_json::json!({
            "catalogCandidate": true, "lvmMembers": ["pv"], "btrfsDevices": []
        }),
        observations: vec![],
        plans: vec![],
    };
    for (kind, role) in [
        ("filesystem", FILESYSTEM_CANDIDATE_ROLE),
        ("bluestore_metadata", BLUESTORE_CANDIDATE_ROLE),
    ] {
        result.probe["catalogContent"] = kind.into();
        let entries = output_capabilities(&result, &subject, "scope").unwrap();
        result
            .validate_binding(&subject, &input_ids, &entries)
            .unwrap();
        assert_eq!(entries.len(), 2);
        assert!(entries[0].native_roles.contains(STORAGE_MEMBER_ROLE));
        assert!(entries[1].native_roles.contains(role));
        assert_eq!(
            entries[1].capability.coverage,
            result.inputs[0].capability.coverage
        );
    }
    result.probe["catalogRegistered"] = true.into();
    let entries = output_capabilities(&result, &subject, "scope").unwrap();
    assert_eq!(entries.len(), 1);
    assert!(entries[0].native_roles.contains(STORAGE_MEMBER_ROLE));
}

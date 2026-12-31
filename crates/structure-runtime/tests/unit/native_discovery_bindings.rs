use domain::structure::{
    AcquisitionId, ActivitySubject, ByteCoverage, ByteRange, CapabilityIntegrity, CapabilityKind,
    CapabilityRef, SourceCaptureRef, SourceRevisionRef, TargetCoverage,
};

use super::{
    output_capabilities, NativeInputBinding, NativeObservationKind, NativeObservationResult,
    BLUESTORE_CANDIDATE_ROLE, FILESYSTEM_CANDIDATE_ROLE, STORAGE_MEMBER_ROLE,
};

#[test]
fn indexed_lvm_parents_require_the_exact_capture_and_unique_capability() {
    let mut fixture = crate::tests::catalog_fixture::Fixture::new();
    let captures =
        crate::tests::discovery_fixture::images(&mut fixture, "lvm-native/shared-ext4", "pv", 2);
    let scope =
        crate::structure_runtime::source_scope_id(&fixture.request(captures.clone())).unwrap();
    let inputs = captures
        .into_iter()
        .map(|capture| NativeInputBinding {
            capability: super::native_source_seed(&fixture.connection, &capture, &scope)
                .unwrap()
                .capability,
            capture,
        })
        .collect::<Vec<_>>();
    let ids = inputs
        .iter()
        .map(|input| input.capability.id.clone())
        .collect();
    let index = super::validation::bindings(&inputs, &ids).unwrap();
    assert!(inputs.iter().all(|input| index.contains(input)));
    let mut changed = inputs[0].clone();
    changed.capture.acquisition_id = inputs[1].capture.acquisition_id.clone();
    assert!(!index.contains(&changed));
    let duplicate = [inputs[0].clone(), changed];
    assert!(super::NativeBindingIndex::new(&duplicate, &ids).is_err());
}

#[test]
fn plan_inputs_preserve_first_use_order_and_require_identical_authorized_windows() {
    use evidence_access::source_runtime::{CollectionInput, SourceContent, SourceSnapshot};
    use evidence_access::storage_pools::{
        LvmVolumePlan, LvmVolumeSourcePlan, LVM_ADAPTER_VERSION, LVM_POLICY_VERSION,
    };

    let directory = tempfile::tempdir().unwrap();
    let physical = |name: &str| {
        let path = directory.path().join(name);
        std::fs::write(&path, name.as_bytes()).unwrap();
        let path = path.canonicalize().unwrap();
        let snapshot = SourceSnapshot::capture(std::slice::from_ref(&path)).unwrap();
        SourceContent {
            source_path: path.to_str().unwrap().into(),
            source_kind: domain::DataSourceKind::Raw,
            logical_size: name.len() as u64,
            snapshot,
        }
    };
    let first = physical("z-member");
    let second = physical("a-member");
    let volume = |disk: &SourceContent, id: &str, start| LvmVolumeSourcePlan {
        source_path: disk.source_path.clone(),
        source_kind: disk.source_kind.clone(),
        pv_uuid: id.into(),
        offset: start,
        content: CollectionInput::Window {
            input: Box::new(disk.clone().into()),
            windows: vec![ByteRange::new(start, 4).unwrap()],
        },
    };
    let plan = |last| {
        super::NativeStoragePlan::Lvm(LvmVolumePlan {
            schema_version: LvmVolumePlan::schema_version(),
            vg_uuid: "vg".into(),
            vg_name: "group".into(),
            vg_seqno: 1,
            vg_extent_size_sectors: 8,
            lv_uuid: "lv".into(),
            lv_name: "volume".into(),
            logical_size: 8,
            segment_blake3: blake3::hash(b"segments").to_string(),
            sources: vec![
                volume(&first, "pv1", 0),
                volume(&second, "pv2", 0),
                volume(&first, "pv3", last),
            ],
            source_snapshot: SourceSnapshot::merged(&[
                first.snapshot.clone(),
                second.snapshot.clone(),
            ]),
            adapter_version: LVM_ADAPTER_VERSION.into(),
            policy_version: LVM_POLICY_VERSION.into(),
        })
    };
    let valid = plan(0);
    let inputs = super::inputs::distinct_inputs(&valid).unwrap();
    assert_eq!(inputs.len(), 2);
    assert_eq!(inputs[0].source_path(), first.source_path);
    assert_eq!(inputs[1].source_path(), second.source_path);
    assert!(super::inputs::distinct_inputs(&plan(4)).is_err());
}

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

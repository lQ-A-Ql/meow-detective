use domain::structure::{
    AcquisitionId, AddressSpace, BackingVersionRef, ByteRange, NativeAlgorithmRef,
    NativeMappingRef, OperationInput, OperationModelError, ReadOperation, ReadOperationNode,
    ReadOperationPlan, ReadVerification, SourceCaptureRef, SourceRevisionRef,
};

fn range() -> ByteRange {
    ByteRange::new(1024, 4).unwrap()
}

fn input(id: &str) -> OperationInput {
    OperationInput {
        operation_id: id.into(),
        role: "data".into(),
        range: range(),
    }
}

fn mapping(view_id: &str) -> NativeMappingRef {
    NativeMappingRef {
        view_id: view_id.into(),
        adapter_id: "native".into(),
        adapter_version: "1".into(),
        mapping_sha256: "a".repeat(64),
        version_witness_sha256: "b".repeat(64),
        object_version: domain::structure::ObjectVersionId("mapping-version".into()),
        native_versions: vec![domain::structure::NativeVersion::LvmLabel],
    }
}

fn algorithm() -> NativeAlgorithmRef {
    NativeAlgorithmRef {
        id: "native".into(),
        version: "1".into(),
        parameters_sha256: "c".repeat(64),
        version_witness_sha256: "b".repeat(64),
    }
}

fn window() -> ReadOperation {
    ReadOperation::Window {
        input: input("source"),
        output_range: range(),
        mapping: Some(mapping("derived-view")),
    }
}

fn plan(operation: ReadOperation) -> ReadOperationPlan {
    ReadOperationPlan {
        view_id: "derived-view".into(),
        target_id: "target".into(),
        root_operation_id: "derived".into(),
        operations: vec![
            ReadOperationNode {
                id: "source".into(),
                view_id: "source-view".into(),
                output_space: AddressSpace::PhysicalByte,
                output_range: range(),
                operation: ReadOperation::ReadBackingRange {
                    backing: BackingVersionRef::new(
                        SourceCaptureRef::new(
                            SourceRevisionRef {
                                case_id: "case".into(),
                                source_id: "source".into(),
                                revision: 1,
                            },
                            AcquisitionId("capture".into()),
                        )
                        .unwrap(),
                        "instance".into(),
                        None,
                        "change-token".into(),
                    )
                    .unwrap(),
                    range: range(),
                },
            },
            ReadOperationNode {
                id: "derived".into(),
                view_id: "derived-view".into(),
                output_space: AddressSpace::PhysicalByte,
                output_range: range(),
                operation,
            },
        ],
    }
}

fn assert_rejected(plan: &ReadOperationPlan) {
    assert!(plan.validate().is_err());
    assert!(
        serde_json::from_value::<ReadOperationPlan>(serde_json::to_value(plan).unwrap()).is_err()
    );
}

#[test]
fn explicit_window_map_and_resolve_mappings_can_translate_across_views() {
    for operation in [
        window(),
        ReadOperation::MapExtents {
            mapping: mapping("derived-view"),
            inputs: vec![input("source")],
        },
        ReadOperation::ResolveReference {
            mapping: mapping("derived-view"),
            inputs: vec![input("source")],
        },
    ] {
        let valid = plan(operation);
        valid.validate().unwrap();
        assert_eq!(valid.operations[0].view_id, "source-view");
        assert_eq!(
            serde_json::from_value::<ReadOperationPlan>(serde_json::to_value(&valid).unwrap())
                .unwrap(),
            valid
        );
    }
}

#[test]
fn cross_view_window_translates_bytes_with_its_own_native_mapping() {
    let mut valid = plan(window());
    valid.operations[1].output_space = AddressSpace::LogicalBlock;
    valid.operations[1].output_range = ByteRange::new(0, 4).unwrap();
    if let ReadOperation::Window { output_range, .. } = &mut valid.operations[1].operation {
        *output_range = ByteRange::new(0, 4).unwrap();
    }
    valid.validate().unwrap();
    if let ReadOperation::Window { mapping, .. } = &mut valid.operations[1].operation {
        *mapping = None;
    }
    assert!(matches!(
        valid.validate(),
        Err(OperationModelError::InputViewMismatch)
    ));
    assert_rejected(&valid);
}

#[test]
fn window_mapping_digests_and_ownership_are_checked_within_one_view_too() {
    let mut invalid = plan(window());
    invalid.operations[0].view_id = "derived-view".into();
    if let ReadOperation::Window { mapping, .. } = &mut invalid.operations[1].operation {
        mapping.as_mut().unwrap().view_id = "source-view".into();
    }
    assert!(matches!(
        invalid.validate(),
        Err(OperationModelError::MappingViewMismatch)
    ));
    assert_rejected(&invalid);
    if let ReadOperation::Window { mapping, .. } = &mut invalid.operations[1].operation {
        mapping.as_mut().unwrap().mapping_sha256.clear();
    }
    assert!(matches!(
        invalid.validate(),
        Err(OperationModelError::InvalidDigest)
    ));
    assert_rejected(&invalid);
}

#[test]
fn dependency_mappings_belong_to_the_dependency_view_and_preserve_parent_identity() {
    let mut valid = plan(window());
    let dependency = ReadOperationNode {
        id: "dependency".into(),
        view_id: "dependency-view".into(),
        output_space: AddressSpace::PhysicalByte,
        output_range: range(),
        operation: ReadOperation::MapExtents {
            mapping: mapping("dependency-view"),
            inputs: vec![input("source")],
        },
    };
    valid.operations.push(dependency);
    valid.operations[1].operation = ReadOperation::ResolveReference {
        mapping: mapping("derived-view"),
        inputs: vec![input("dependency")],
    };
    valid.validate().unwrap();
    assert_eq!(valid.operations[0].view_id, "source-view");
    assert_eq!(valid.operations[2].view_id, "dependency-view");
    if let ReadOperation::MapExtents { mapping, .. } = &mut valid.operations[2].operation {
        mapping.view_id = "derived-view".into();
    }
    assert!(matches!(
        valid.validate(),
        Err(OperationModelError::MappingViewMismatch)
    ));
    assert_rejected(&valid);
}

#[test]
fn unmapped_operations_cannot_consume_another_views_input() {
    for operation in [
        ReadOperation::Window {
            input: input("source"),
            output_range: range(),
            mapping: None,
        },
        ReadOperation::Interleave {
            mapping: mapping("derived-view"),
            inputs: vec![input("source")],
        },
        ReadOperation::SelectReplica {
            selected: input("source"),
            witness_sha256: "a".repeat(64),
        },
        ReadOperation::RecoverRange {
            helpers: vec![input("source")],
            algorithm: algorithm(),
        },
        ReadOperation::DecodeContent {
            inputs: vec![input("source")],
            codec: algorithm(),
            transform_identity: "decoded".into(),
        },
        ReadOperation::ApplyOverlay {
            ordered_layers: vec![input("source")],
            algorithm: algorithm(),
        },
        ReadOperation::LookupNamespace {
            namespace_snapshot: "snapshot".into(),
            native_id: "inode".into(),
            inputs: vec![input("source")],
        },
        ReadOperation::VerifyUnit {
            input: input("source"),
            method: ReadVerification::ContentDigest,
            expected_sha256: None,
        },
    ] {
        let invalid = plan(operation);
        assert!(matches!(
            invalid.validate(),
            Err(OperationModelError::InputViewMismatch)
        ));
        assert_rejected(&invalid);
    }
}

#[test]
fn native_mapping_does_not_authorize_untranslated_replica_or_recovery_inputs() {
    let mut replica = input("source");
    replica.role = "replica".into();
    let mut direct = input("source");
    direct.role = "direct".into();
    for operation in [
        ReadOperation::NativeReplicaComparison {
            mapping: mapping("derived-view"),
            copies: vec![replica],
            algorithm: algorithm(),
        },
        ReadOperation::NativeRecovery {
            mapping: mapping("derived-view"),
            direct: Some(direct),
            helpers: vec![input("source")],
            algorithm: algorithm(),
        },
    ] {
        let invalid = plan(operation);
        assert!(matches!(
            invalid.validate(),
            Err(OperationModelError::InputViewMismatch)
        ));
        assert_rejected(&invalid);
    }
}

#[test]
fn root_node_must_belong_to_the_plan_view_and_every_node_requires_a_view() {
    let mut invalid = plan(window());
    invalid.view_id = "other-view".into();
    assert!(matches!(
        invalid.validate(),
        Err(OperationModelError::RootViewMismatch)
    ));
    assert_rejected(&invalid);
    for index in [0, 1] {
        let mut invalid = plan(window());
        invalid.operations[index].view_id = " ".into();
        assert!(matches!(
            invalid.validate(),
            Err(OperationModelError::EmptyField("node_view_id"))
        ));
        assert_rejected(&invalid);
        let mut value = serde_json::to_value(plan(window())).unwrap();
        value["operations"][index]
            .as_object_mut()
            .unwrap()
            .remove("viewId");
        assert!(serde_json::from_value::<ReadOperationPlan>(value).is_err());
    }
}

#[test]
fn cross_view_mapping_does_not_bypass_parent_or_window_range_bounds() {
    for selected in [
        ByteRange::new(1023, 4).unwrap(),
        ByteRange::new(1025, 4).unwrap(),
    ] {
        let mut invalid = plan(window());
        if let ReadOperation::Window { input, .. } = &mut invalid.operations[1].operation {
            input.range = selected;
        }
        assert!(matches!(
            invalid.validate(),
            Err(OperationModelError::InvalidRange)
        ));
        assert_rejected(&invalid);
    }
    let mut invalid = plan(window());
    invalid.operations[1].output_range = ByteRange::new(0, 5).unwrap();
    if let ReadOperation::Window { output_range, .. } = &mut invalid.operations[1].operation {
        *output_range = ByteRange::new(0, 5).unwrap();
    }
    assert_rejected(&invalid);
}

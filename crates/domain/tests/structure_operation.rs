use domain::structure::{
    AcquisitionId, AddressSpace, BackingVersionRef, ByteRange, NativeAlgorithmRef,
    NativeMappingRef, OperationInput, OperationModelError, ReadOperation, ReadOperationNode,
    ReadOperationPlan, ReadVerification, SourceCaptureRef, SourceRevisionRef, ViewModelError,
};

fn range() -> ByteRange {
    ByteRange::new(0, 4096).unwrap()
}

fn input(id: &str) -> OperationInput {
    OperationInput {
        operation_id: id.into(),
        role: "data".into(),
        range: range(),
    }
}

fn backing() -> BackingVersionRef {
    BackingVersionRef::new(
        SourceCaptureRef::new(
            SourceRevisionRef {
                case_id: "case".into(),
                source_id: "source".into(),
                revision: u64::MAX,
            },
            AcquisitionId("capture".into()),
        )
        .unwrap(),
        "instance".into(),
        Some("a".repeat(64)),
        "change-token".into(),
    )
    .unwrap()
}

fn mapping() -> NativeMappingRef {
    NativeMappingRef {
        view_id: "view".into(),
        adapter_id: "adapter".into(),
        adapter_version: "1".into(),
        mapping_digest: "a".repeat(64),
        version_witness_blake3: "b".repeat(64),
        object_version: domain::structure::ObjectVersionId("mapping-version".into()),
        native_versions: vec![domain::structure::NativeVersion::LvmLabel],
    }
}

fn algorithm() -> NativeAlgorithmRef {
    NativeAlgorithmRef {
        id: "native-algorithm".into(),
        version: "1".into(),
        parameters_blake3: "a".repeat(64),
        version_witness_blake3: "b".repeat(64),
    }
}

#[test]
fn every_operation_round_trips_its_native_dependencies() {
    let operations = vec![
        ReadOperation::ReadBackingRange {
            backing: backing(),
            range: range(),
        },
        ReadOperation::Window {
            input: input("parent"),
            output_range: range(),
            mapping: None,
        },
        ReadOperation::MapExtents {
            mapping: mapping(),
            inputs: vec![input("parent")],
        },
        ReadOperation::Interleave {
            mapping: mapping(),
            inputs: vec![input("first"), input("second")],
        },
        ReadOperation::SelectReplica {
            selected: input("selected"),
            witness_sha256: "a".repeat(64),
        },
        ReadOperation::RecoverRange {
            helpers: vec![input("helper")],
            algorithm: algorithm(),
        },
        ReadOperation::ResolveReference {
            mapping: mapping(),
            inputs: vec![input("parent")],
        },
        ReadOperation::DecodeContent {
            inputs: vec![input("compressed")],
            codec: algorithm(),
            transform_identity: "transform".into(),
        },
        ReadOperation::ApplyOverlay {
            ordered_layers: vec![input("base"), input("delta")],
            algorithm: algorithm(),
        },
        ReadOperation::LookupNamespace {
            namespace_snapshot: "snapshot".into(),
            native_id: "inode".into(),
            inputs: vec![input("namespace")],
        },
        ReadOperation::VerifyUnit {
            input: input("data"),
            method: ReadVerification::ContentDigest,
            expected_sha256: Some("a".repeat(64)),
        },
    ];
    for operation in operations {
        operation.validate().unwrap();
        let encoded = serde_json::to_string(&operation).unwrap();
        assert_eq!(
            serde_json::from_str::<ReadOperation>(&encoded).unwrap(),
            operation
        );
    }
}

fn plan() -> ReadOperationPlan {
    ReadOperationPlan {
        view_id: "view".into(),
        target_id: "target".into(),
        root_operation_id: "window".into(),
        operations: vec![
            ReadOperationNode {
                id: "bytes".into(),
                view_id: "view".into(),
                output_space: AddressSpace::PhysicalByte,
                output_range: range(),
                operation: ReadOperation::ReadBackingRange {
                    backing: backing(),
                    range: range(),
                },
            },
            ReadOperationNode {
                id: "window".into(),
                view_id: "view".into(),
                output_space: AddressSpace::LogicalBlock,
                output_range: range(),
                operation: ReadOperation::Window {
                    input: input("bytes"),
                    output_range: range(),
                    mapping: None,
                },
            },
        ],
    }
}

#[test]
fn range_domains_separate_nested_replicas_and_group_parity_helpers_by_root() {
    use domain::structure::StorageRoot;
    let mut plan = plan();
    let mut roots = Vec::new();
    let node = |id: &str, operation| ReadOperationNode {
        id: id.into(),
        view_id: "view".into(),
        output_space: AddressSpace::PhysicalByte,
        output_range: range(),
        operation,
    };
    let leaf = |id: &str| {
        let mut backing = backing();
        backing.capture.source.source_id = id.into();
        backing.capture.acquisition_id = AcquisitionId(id.into());
        backing
    };
    let mirror = |a, b| ReadOperation::NativeReplicaComparison {
        mapping: mapping(),
        copies: [a, b]
            .into_iter()
            .map(|id| OperationInput {
                role: "replica".into(),
                ..input(id)
            })
            .collect(),
        algorithm: algorithm(),
    };
    plan.operations = vec![
        node("window", mirror("left", "right")),
        node("left", mirror("a", "b")),
        node("right", mirror("b", "c")),
    ];
    for id in ["a", "b", "c"] {
        let backing = leaf(id);
        roots.push(StorageRoot {
            capture: backing.capture.clone(),
            verified_container_sha256: None,
        });
        plan.operations.push(node(
            id,
            ReadOperation::ReadBackingRange {
                backing,
                range: range(),
            },
        ));
    }
    let domains = plan.range_domains(&roots, |_| None).unwrap().unwrap();
    assert_eq!(domains.shared_roots, ["b".into()].into());
    assert!(domains.lost_on_failure.is_empty());
    assert!(plan.range_domains(&roots[..2], |_| None).unwrap().is_none());
    plan.operations.drain(1..3);
    plan.operations[0].operation = ReadOperation::NativeRecovery {
        mapping: mapping(),
        algorithm: algorithm(),
        direct: Some(OperationInput {
            role: "direct".into(),
            ..input("a")
        }),
        helpers: vec![input("a"), input("b"), input("c")],
    };
    let domains = plan.range_domains(&roots, |_| Some(2)).unwrap().unwrap();
    assert!(domains.shared_roots.is_empty());
    assert!(domains.lost_on_failure.is_empty());
    roots[0].verified_container_sha256 = Some("d".repeat(64));
    roots[1].verified_container_sha256 = Some("d".repeat(64));
    let domains = plan.range_domains(&roots, |_| Some(2)).unwrap().unwrap();
    assert_eq!(domains.shared_roots, ["a".into(), "b".into()].into());
    assert_eq!(domains.lost_on_failure, domains.shared_roots);
}

#[test]
fn operation_plan_validates_dependencies_cycles_and_actual_input_bounds() {
    let valid = plan();
    valid.validate().unwrap();
    assert_eq!(
        serde_json::from_str::<ReadOperationPlan>(&serde_json::to_string(&valid).unwrap()).unwrap(),
        valid
    );
    let mut invalid = valid.clone();
    invalid.operations[1].operation = ReadOperation::Window {
        input: input("missing"),
        output_range: range(),
        mapping: None,
    };
    assert!(matches!(
        invalid.validate(),
        Err(OperationModelError::MissingDependency)
    ));
    invalid.operations[1].operation = ReadOperation::Window {
        input: input("window"),
        output_range: range(),
        mapping: None,
    };
    assert!(matches!(
        invalid.validate(),
        Err(OperationModelError::DependencyCycle)
    ));
    invalid = valid;
    invalid.operations[0].output_range = ByteRange::new(0, 1).unwrap();
    assert!(matches!(
        invalid.validate(),
        Err(OperationModelError::InvalidRange)
    ));
}

#[test]
fn invalid_serialized_byte_ranges_cannot_enter_operation_plans() {
    assert!(
        serde_json::from_str::<ByteRange>(r#"{"start":18446744073709551615,"length":1}"#).is_err()
    );
    assert!(serde_json::from_str::<domain::structure::ByteRangeSet>(
        r#"{"targetSize":16,"ranges":[{"start":15,"length":2}]}"#
    )
    .is_err());
}

#[test]
fn plan_deserialization_rejects_missing_dependencies_cycles_duplicates_and_unused_nodes() {
    let original = plan();
    let mut cases = vec![];
    let mut invalid = original.clone();
    invalid.operations[1].operation = ReadOperation::Window {
        input: input("missing"),
        output_range: range(),
        mapping: None,
    };
    cases.push(invalid);
    let mut invalid = original.clone();
    invalid.operations[1].operation = ReadOperation::Window {
        input: input("window"),
        output_range: range(),
        mapping: None,
    };
    cases.push(invalid);
    let mut invalid = original.clone();
    invalid.operations.push(invalid.operations[0].clone());
    cases.push(invalid);
    let mut invalid = original.clone();
    let mut unused = invalid.operations[0].clone();
    unused.id = "unused".into();
    invalid.operations.push(unused);
    cases.push(invalid);
    let mut invalid = original.clone();
    invalid.operations.clear();
    cases.push(invalid);
    let mut invalid = original;
    invalid.root_operation_id = "missing".into();
    cases.push(invalid);
    for invalid in cases {
        assert!(invalid.validate().is_err());
        assert_rejected_plan(&invalid);
    }
}

#[test]
fn plan_deserialization_rejects_unknown_and_required_missing_fields() {
    let mut serialized = serde_json::to_value(plan()).unwrap();
    serialized["unknownField"] = serde_json::json!(true);
    assert!(serde_json::from_value::<ReadOperationPlan>(serialized).is_err());
    for field in ["viewId", "targetId", "rootOperationId", "operations"] {
        let mut serialized = serde_json::to_value(plan()).unwrap();
        serialized.as_object_mut().unwrap().remove(field);
        assert!(serde_json::from_value::<ReadOperationPlan>(serialized).is_err());
    }
    for field in ["id", "viewId", "outputSpace", "outputRange", "operation"] {
        let mut serialized = serde_json::to_value(plan()).unwrap();
        serialized["operations"][0]
            .as_object_mut()
            .unwrap()
            .remove(field);
        assert!(serde_json::from_value::<ReadOperationPlan>(serialized).is_err());
    }
}

#[test]
fn backing_operation_uses_the_full_backing_version_validation() {
    let original = backing();
    let mut cases = vec![original; 4];
    cases[0].capture.source.revision = 0;
    cases[1].change_token = " ".into();
    cases[2].instance_id = " ".into();
    cases[3].content_manifest_blake3 = Some("A".repeat(64));
    for backing in cases {
        let operation = ReadOperation::ReadBackingRange {
            backing,
            range: range(),
        };
        assert!(matches!(
            operation.validate(),
            Err(OperationModelError::Backing(_))
        ));
    }
    let mut invalid = plan();
    if let ReadOperation::ReadBackingRange { backing, .. } = &mut invalid.operations[0].operation {
        backing.capture.source.revision = 0;
    }
    assert!(matches!(
        invalid.validate(),
        Err(OperationModelError::Backing(
            ViewModelError::UnregisteredRevision
        ))
    ));
    assert_rejected_plan(&invalid);
}

#[test]
fn backing_leaf_cannot_claim_bytes_outside_its_actual_read() {
    let mut leaf = plan();
    leaf.operations.pop();
    leaf.root_operation_id = "bytes".into();
    leaf.validate().unwrap();
    for claimed in [
        ByteRange::new(0, 4095).unwrap(),
        ByteRange::new(0, 4097).unwrap(),
        ByteRange::new(1, 4096).unwrap(),
    ] {
        let mut invalid = leaf.clone();
        invalid.operations[0].output_range = claimed;
        assert!(matches!(
            invalid.validate(),
            Err(OperationModelError::InvalidRange)
        ));
        assert_rejected_plan(&invalid);
    }
}

#[test]
fn backing_leaf_produces_bytes_in_its_physical_address_space() {
    for space in [
        AddressSpace::LogicalBlock,
        AddressSpace::File,
        AddressSpace::Object,
        AddressSpace::Key,
        AddressSpace::Namespace,
        AddressSpace::Event,
        AddressSpace::RuntimeState,
    ] {
        let mut invalid = plan();
        invalid.operations[0].output_space = space;
        assert!(matches!(
            invalid.validate(),
            Err(OperationModelError::InvalidOutputSpace)
        ));
        assert_rejected_plan(&invalid);
    }
}

#[test]
fn mapping_operations_cannot_reference_a_different_view() {
    for operation in [
        ReadOperation::MapExtents {
            mapping: mapping(),
            inputs: vec![input("bytes")],
        },
        ReadOperation::Interleave {
            mapping: mapping(),
            inputs: vec![input("bytes")],
        },
        ReadOperation::ResolveReference {
            mapping: mapping(),
            inputs: vec![input("bytes")],
        },
    ] {
        let mut valid = plan();
        valid.operations[1].operation = operation;
        valid.validate().unwrap();
        valid.operations[1].view_id = "other-view".into();
        valid.view_id = "other-view".into();
        assert!(matches!(
            valid.validate(),
            Err(OperationModelError::MappingViewMismatch)
        ));
        assert_rejected_plan(&valid);
    }
}

#[test]
fn identical_input_references_cannot_be_counted_twice() {
    for operation in [
        ReadOperation::MapExtents {
            mapping: mapping(),
            inputs: vec![input("bytes"), input("bytes")],
        },
        ReadOperation::Interleave {
            mapping: mapping(),
            inputs: vec![input("bytes"), input("bytes")],
        },
        ReadOperation::RecoverRange {
            algorithm: algorithm(),
            helpers: vec![input("bytes"), input("bytes")],
        },
        ReadOperation::ResolveReference {
            mapping: mapping(),
            inputs: vec![input("bytes"), input("bytes")],
        },
        ReadOperation::DecodeContent {
            codec: algorithm(),
            transform_identity: "transform".into(),
            inputs: vec![input("bytes"), input("bytes")],
        },
        ReadOperation::ApplyOverlay {
            algorithm: algorithm(),
            ordered_layers: vec![input("bytes"), input("bytes")],
        },
        ReadOperation::LookupNamespace {
            namespace_snapshot: "snapshot".into(),
            native_id: "inode".into(),
            inputs: vec![input("bytes"), input("bytes")],
        },
    ] {
        assert!(matches!(
            operation.validate(),
            Err(OperationModelError::DuplicateInput)
        ));
        let mut invalid = plan();
        invalid.operations[1].operation = operation;
        assert_rejected_plan(&invalid);
    }
}

#[test]
fn renaming_a_recovery_role_does_not_create_a_second_helper() {
    let mut repeated = input("bytes");
    repeated.role = "another-role".into();
    let operation = ReadOperation::RecoverRange {
        helpers: vec![input("bytes"), repeated],
        algorithm: algorithm(),
    };
    assert!(matches!(
        operation.validate(),
        Err(OperationModelError::DuplicateRecoveryHelper)
    ));
    let mut invalid = plan();
    invalid.operations[1].operation = operation;
    assert_rejected_plan(&invalid);
}

#[test]
fn one_parent_range_can_serve_different_explicit_nonrecovery_roles() {
    let mut valid = plan();
    let mut dictionary = input("bytes");
    dictionary.role = "dictionary".into();
    valid.operations[1].operation = ReadOperation::DecodeContent {
        inputs: vec![input("bytes"), dictionary],
        codec: algorithm(),
        transform_identity: "fixed-transform".into(),
    };
    valid.validate().unwrap();
    assert_eq!(
        serde_json::from_str::<ReadOperationPlan>(&serde_json::to_string(&valid).unwrap()).unwrap(),
        valid
    );
}

#[test]
fn distinct_helpers_can_share_a_native_role_without_invented_role_names() {
    let mut valid = plan();
    let mut second = valid.operations[0].clone();
    second.id = "second".into();
    if let ReadOperation::ReadBackingRange { backing, .. } = &mut second.operation {
        backing.instance_id = "second-instance".into();
    }
    valid.operations.push(second);
    valid.operations[1].operation = ReadOperation::RecoverRange {
        helpers: vec![input("bytes"), input("second")],
        algorithm: algorithm(),
    };
    valid.validate().unwrap();
    assert_eq!(
        serde_json::from_str::<ReadOperationPlan>(&serde_json::to_string(&valid).unwrap()).unwrap(),
        valid
    );
}

#[test]
fn overlay_layers_preserve_order_instead_of_becoming_an_input_set() {
    let operation = ReadOperation::ApplyOverlay {
        ordered_layers: vec![input("base"), input("delta")],
        algorithm: algorithm(),
    };
    let mut reversed = operation.clone();
    if let ReadOperation::ApplyOverlay { ordered_layers, .. } = &mut reversed {
        ordered_layers.reverse();
    }
    operation.validate().unwrap();
    reversed.validate().unwrap();
    assert_ne!(
        serde_json::to_value(operation).unwrap(),
        serde_json::to_value(reversed).unwrap()
    );
}

fn assert_rejected_plan(plan: &ReadOperationPlan) {
    let serialized = serde_json::to_string(plan).unwrap();
    assert!(serde_json::from_str::<ReadOperationPlan>(&serialized).is_err());
}

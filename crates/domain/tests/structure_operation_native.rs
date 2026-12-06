use domain::structure::{
    AcquisitionId, AddressSpace, BackingVersionRef, ByteRange, NativeAlgorithmRef,
    NativeMappingRef, OperationInput, OperationModelError, ReadOperation, ReadOperationNode,
    ReadOperationPlan, SourceCaptureRef, SourceRevisionRef,
};

fn range() -> ByteRange {
    ByteRange::new(0, 4).unwrap()
}

fn input(id: &str, role: &str) -> OperationInput {
    OperationInput {
        operation_id: id.into(),
        role: role.into(),
        range: range(),
    }
}

fn mapping() -> NativeMappingRef {
    NativeMappingRef {
        view_id: "view".into(),
        adapter_id: "native-md".into(),
        adapter_version: "1".into(),
        mapping_sha256: "a".repeat(64),
        version_witness_sha256: "b".repeat(64),
        object_version: domain::structure::ObjectVersionId("mapping-version".into()),
        native_versions: vec![domain::structure::NativeVersion::LvmLabel],
    }
}

fn algorithm() -> NativeAlgorithmRef {
    NativeAlgorithmRef {
        id: "native-md-algorithm".into(),
        version: "1".into(),
        parameters_sha256: "c".repeat(64),
        version_witness_sha256: "b".repeat(64),
    }
}

fn comparison() -> ReadOperation {
    ReadOperation::NativeReplicaComparison {
        mapping: mapping(),
        copies: vec![input("a", "replica"), input("b", "replica")],
        algorithm: algorithm(),
    }
}

fn recovery(direct: bool) -> ReadOperation {
    ReadOperation::NativeRecovery {
        mapping: mapping(),
        direct: direct.then(|| input("a", "direct")),
        helpers: vec![input("a", "data"), input("b", "p")],
        algorithm: algorithm(),
    }
}

fn zero() -> ReadOperation {
    ReadOperation::NativeZero {
        mapping: mapping(),
        range: range(),
        reason: serde_json::from_str("\"unmapped_thin_block\"").unwrap(),
        evidence_sha256: "d".repeat(64),
    }
}

fn plan(operation: ReadOperation) -> ReadOperationPlan {
    let mut operations = Vec::new();
    for (id, offset) in [("a", 1024), ("b", 2048)] {
        let physical = ByteRange::new(offset, 4).unwrap();
        let raw_id = format!("raw-{id}");
        operations.push(ReadOperationNode {
            id: raw_id.clone(),
            view_id: format!("member-{id}"),
            output_space: AddressSpace::PhysicalByte,
            output_range: physical,
            operation: ReadOperation::ReadBackingRange {
                backing: BackingVersionRef::new(
                    SourceCaptureRef::new(
                        SourceRevisionRef {
                            case_id: "case".into(),
                            source_id: id.into(),
                            revision: 1,
                        },
                        AcquisitionId(format!("capture-{id}")),
                    )
                    .unwrap(),
                    id.into(),
                    None,
                    "change-token".into(),
                )
                .unwrap(),
                range: physical,
            },
        });
        operations.push(ReadOperationNode {
            id: id.into(),
            view_id: "view".into(),
            output_space: AddressSpace::LogicalBlock,
            output_range: range(),
            operation: ReadOperation::Window {
                input: OperationInput {
                    operation_id: raw_id,
                    role: "data".into(),
                    range: physical,
                },
                output_range: range(),
                mapping: Some(mapping()),
            },
        });
    }
    operations.push(ReadOperationNode {
        id: "native".into(),
        view_id: "view".into(),
        output_space: AddressSpace::LogicalBlock,
        output_range: range(),
        operation,
    });
    ReadOperationPlan {
        view_id: "view".into(),
        target_id: "array".into(),
        root_operation_id: "native".into(),
        operations,
    }
}

fn zero_plan() -> ReadOperationPlan {
    let mut plan = plan(zero());
    plan.operations.drain(..4);
    plan
}

fn assert_rejected(plan: &ReadOperationPlan) {
    assert!(plan.validate().is_err());
    assert!(
        serde_json::from_value::<ReadOperationPlan>(serde_json::to_value(plan).unwrap()).is_err()
    );
}

#[test]
fn native_operations_and_plans_round_trip_with_explicit_view_and_mapping() {
    for plan in [
        plan(comparison()),
        plan(recovery(true)),
        plan(recovery(false)),
        zero_plan(),
    ] {
        plan.validate().unwrap();
        let operation = &plan.operations.last().unwrap().operation;
        assert_eq!(
            serde_json::from_value::<ReadOperation>(serde_json::to_value(operation).unwrap())
                .unwrap(),
            *operation
        );
        assert_eq!(
            serde_json::from_value::<ReadOperationPlan>(serde_json::to_value(&plan).unwrap())
                .unwrap(),
            plan
        );
    }
}

#[test]
fn replica_comparison_preserves_native_order_and_accepts_one_admitted_copy() {
    let original = comparison();
    let mut reversed = original.clone();
    if let ReadOperation::NativeReplicaComparison { copies, .. } = &mut reversed {
        copies.reverse();
    }
    assert_ne!(
        serde_json::to_value(original).unwrap(),
        serde_json::to_value(reversed).unwrap()
    );
    let mut single = comparison();
    if let ReadOperation::NativeReplicaComparison { copies, .. } = &mut single {
        copies.pop();
    }
    single.validate().unwrap();
}

#[test]
fn recovery_direct_is_optional_and_its_retry_is_an_explicit_helper() {
    let conditional = recovery(true);
    assert_eq!(conditional.inputs().len(), 3);
    let encoded = serde_json::to_value(&conditional).unwrap();
    assert_eq!(encoded["kind"], "native_recovery");
    assert_eq!(encoded["direct"]["operationId"], "a");
    assert_eq!(encoded["helpers"][0]["operationId"], "a");
    assert_eq!(encoded["direct"]["role"], "direct");
    assert_eq!(encoded["helpers"][0]["role"], "data");
    let unconditional = recovery(false);
    assert_eq!(unconditional.inputs().len(), 2);
    assert!(serde_json::to_value(unconditional).unwrap()["direct"].is_null());
    plan(conditional).validate().unwrap();
    let mut exact_retry = recovery(true);
    if let ReadOperation::NativeRecovery {
        direct, helpers, ..
    } = &mut exact_retry
    {
        *direct = Some(helpers[0].clone());
    }
    let exact_retry = plan(exact_retry);
    exact_retry.validate().unwrap();
    assert_eq!(
        serde_json::from_value::<ReadOperationPlan>(serde_json::to_value(&exact_retry).unwrap())
            .unwrap(),
        exact_retry
    );
}

#[test]
fn native_operations_require_nonempty_copies_and_helpers_even_with_direct() {
    for mut operation in [comparison(), recovery(true), recovery(false)] {
        match &mut operation {
            ReadOperation::NativeReplicaComparison { copies, .. } => copies.clear(),
            ReadOperation::NativeRecovery { helpers, .. } => helpers.clear(),
            _ => unreachable!(),
        }
        assert!(matches!(
            operation.validate(),
            Err(OperationModelError::MissingInputs)
        ));
        assert_rejected(&plan(operation));
    }
}

#[test]
fn native_roles_identify_replica_direct_and_recovery_helpers() {
    for mut operation in [comparison(), recovery(true), recovery(false)] {
        match &mut operation {
            ReadOperation::NativeReplicaComparison { copies, .. } => copies[0].role = "data".into(),
            ReadOperation::NativeRecovery {
                direct: Some(direct),
                ..
            } => direct.role = "p".into(),
            ReadOperation::NativeRecovery { helpers, .. } => helpers[0].role = "direct".into(),
            _ => unreachable!(),
        }
        assert!(matches!(
            operation.validate(),
            Err(OperationModelError::InvalidInputRole)
        ));
        assert_rejected(&plan(operation));
    }
}

#[test]
fn renaming_native_helpers_or_replicas_cannot_count_one_read_twice() {
    let mut operation = recovery(true);
    if let ReadOperation::NativeRecovery { helpers, .. } = &mut operation {
        helpers[1] = input("a", "p");
    }
    assert!(matches!(
        operation.validate(),
        Err(OperationModelError::DuplicateRecoveryHelper)
    ));
    assert_rejected(&plan(operation));
    let mut operation = comparison();
    if let ReadOperation::NativeReplicaComparison { copies, .. } = &mut operation {
        copies[1] = input("a", "renamed");
    }
    assert!(matches!(
        operation.validate(),
        Err(OperationModelError::DuplicateReplica)
    ));
    assert_rejected(&plan(operation));
}

#[test]
fn exact_duplicate_native_inputs_are_rejected() {
    for mut operation in [comparison(), recovery(true)] {
        match &mut operation {
            ReadOperation::NativeReplicaComparison { copies, .. } => copies[1] = copies[0].clone(),
            ReadOperation::NativeRecovery { helpers, .. } => helpers[1] = helpers[0].clone(),
            _ => unreachable!(),
        }
        assert!(matches!(
            operation.validate(),
            Err(OperationModelError::DuplicateInput)
        ));
        assert_rejected(&plan(operation));
    }
}

#[test]
fn distinct_native_data_helpers_can_share_the_same_role() {
    let mut operation = recovery(false);
    if let ReadOperation::NativeRecovery { helpers, .. } = &mut operation {
        helpers[1].role = "data".into();
    }
    plan(operation).validate().unwrap();
}

#[test]
fn native_inputs_cannot_change_the_number_of_output_bytes() {
    for mut operation in [comparison(), recovery(true), recovery(false)] {
        match &mut operation {
            ReadOperation::NativeReplicaComparison { copies, .. } => {
                copies[0].range = ByteRange::new(0, 3).unwrap();
            }
            ReadOperation::NativeRecovery {
                direct: Some(direct),
                ..
            } => {
                direct.range = ByteRange::new(0, 3).unwrap();
            }
            ReadOperation::NativeRecovery { helpers, .. } => {
                helpers[0].range = ByteRange::new(0, 3).unwrap();
            }
            _ => unreachable!(),
        }
        assert!(matches!(
            operation.validate(),
            Err(OperationModelError::InvalidRange)
        ));
        assert_rejected(&plan(operation));
    }
}

#[test]
fn native_input_coordinates_and_spaces_must_match_the_declared_output() {
    for operation in [comparison(), recovery(true)] {
        for claimed in [ByteRange::new(1, 4).unwrap(), ByteRange::new(0, 3).unwrap()] {
            let mut invalid = plan(operation.clone());
            invalid.operations.last_mut().unwrap().output_range = claimed;
            assert!(matches!(
                invalid.validate(),
                Err(OperationModelError::InvalidRange)
            ));
            assert_rejected(&invalid);
        }
        let mut invalid = plan(operation);
        invalid.operations.last_mut().unwrap().output_space = AddressSpace::File;
        assert!(matches!(
            invalid.validate(),
            Err(OperationModelError::InvalidOutputSpace)
        ));
        assert_rejected(&invalid);
    }
}

#[test]
fn native_output_is_limited_to_byte_address_spaces() {
    for space in [
        AddressSpace::Key,
        AddressSpace::Namespace,
        AddressSpace::Event,
        AddressSpace::RuntimeState,
    ] {
        let mut invalid = zero_plan();
        invalid.operations[0].output_space = space;
        assert!(matches!(
            invalid.validate(),
            Err(OperationModelError::InvalidOutputSpace)
        ));
        assert_rejected(&invalid);
    }
}

#[test]
fn native_zero_requires_native_hole_reason_evidence_and_exact_output_range() {
    let valid = zero_plan();
    assert!(valid.operations[0].operation.inputs().is_empty());
    let mut invalid = valid.clone();
    invalid.operations[0].output_range = ByteRange::new(1, 4).unwrap();
    assert!(matches!(
        invalid.validate(),
        Err(OperationModelError::InvalidRange)
    ));
    assert_rejected(&invalid);
    for field in ["reason", "evidenceSha256", "mapping", "range"] {
        let mut value = serde_json::to_value(&valid).unwrap();
        value["operations"][0]["operation"]
            .as_object_mut()
            .unwrap()
            .remove(field);
        assert!(serde_json::from_value::<ReadOperationPlan>(value).is_err());
    }
    let mut value = serde_json::to_value(&valid).unwrap();
    value["operations"][0]["operation"]["reason"] = serde_json::json!("unreadable_member");
    assert!(serde_json::from_value::<ReadOperationPlan>(value).is_err());
    let mut invalid = valid;
    if let ReadOperation::NativeZero {
        evidence_sha256, ..
    } = &mut invalid.operations[0].operation
    {
        *evidence_sha256 = "A".repeat(64);
    }
    assert!(matches!(
        invalid.validate(),
        Err(OperationModelError::InvalidDigest)
    ));
    assert_rejected(&invalid);
}

#[test]
fn every_native_mapping_belongs_to_its_node_view() {
    for mut plan in [plan(comparison()), plan(recovery(true)), zero_plan()] {
        plan.view_id = "different-view".into();
        plan.operations.last_mut().unwrap().view_id = "different-view".into();
        assert!(matches!(
            plan.validate(),
            Err(OperationModelError::MappingViewMismatch)
        ));
        assert_rejected(&plan);
    }
}

#[test]
fn conditional_direct_and_helpers_participate_in_cycle_and_reachability_checks() {
    let mut invalid = plan(recovery(true));
    if let ReadOperation::NativeRecovery { direct, .. } =
        &mut invalid.operations.last_mut().unwrap().operation
    {
        *direct = Some(input("native", "direct"));
    }
    assert!(matches!(
        invalid.validate(),
        Err(OperationModelError::DependencyCycle)
    ));
    assert_rejected(&invalid);
    let mut invalid = plan(recovery(false));
    invalid.operations.last_mut().unwrap().operation = zero();
    assert!(matches!(
        invalid.validate(),
        Err(OperationModelError::UnusedOperation)
    ));
    assert_rejected(&invalid);
}

#[test]
fn native_algorithm_and_mapping_digests_are_validated() {
    for mut operation in [comparison(), recovery(true)] {
        match &mut operation {
            ReadOperation::NativeReplicaComparison { algorithm, .. }
            | ReadOperation::NativeRecovery { algorithm, .. } => {
                algorithm.parameters_sha256 = "A".repeat(64);
            }
            _ => unreachable!(),
        }
        assert!(matches!(
            operation.validate(),
            Err(OperationModelError::InvalidDigest)
        ));
        assert_rejected(&plan(operation));
    }
    let mut invalid = zero_plan();
    if let ReadOperation::NativeZero { mapping, .. } = &mut invalid.operations[0].operation {
        mapping.version_witness_sha256.clear();
    }
    assert_rejected(&invalid);
}

#[test]
fn native_observations_preserve_sources_ranges_and_object_versions() {
    use domain::structure::{NativeObjectReadState, NativeReadObservation};
    let source = SourceRevisionRef {
        case_id: "native-case".into(),
        source_id: "physical-source".into(),
        revision: 1,
    };
    let records = [
        NativeReadObservation::Device {
            source: source.clone(),
            native_identity: "btrfs:fsid:1".into(),
            range: ByteRange::new(65536, 4096).unwrap(),
            bytes_read: 4096,
            error_kind: None,
        },
        NativeReadObservation::RbdObject {
            native_identity: "rbd:1:head:object".into(),
            range: ByteRange::new(0, 4096).unwrap(),
            state: NativeObjectReadState::Present,
            sources: vec![source],
            policy_sha256: "a".repeat(64),
            object_versions: vec!["b".repeat(64)],
        },
    ];
    for record in records {
        record.validate().unwrap();
        let restored: NativeReadObservation =
            serde_json::from_value(serde_json::to_value(&record).unwrap()).unwrap();
        assert_eq!(restored, record);
    }
    let sparse = NativeReadObservation::RbdObject {
        native_identity: "rbd:1:head:absent".into(),
        range: ByteRange::new(0, 4096).unwrap(),
        state: NativeObjectReadState::ProvenSparse,
        sources: vec![SourceRevisionRef {
            case_id: "native-case".into(),
            source_id: "physical-source".into(),
            revision: 1,
        }],
        policy_sha256: "a".repeat(64),
        object_versions: vec![],
    };
    sparse.validate().unwrap();
    let mut invalid = sparse;
    if let NativeReadObservation::RbdObject { state, .. } = &mut invalid {
        *state = NativeObjectReadState::Present;
    }
    assert!(invalid.validate().is_err());
}

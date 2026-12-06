use domain::structure::{
    AcquisitionId, AddressSpace, BackingVersionRef, ByteRange, NativeMappingRef, OperationInput,
    OperationModelError, ReadOperation, ReadOperationNode, ReadOperationPlan, ReadVerification,
    SourceCaptureRef, SourceRevisionRef,
};
use sha2::{Digest, Sha256};

fn input(id: &str) -> OperationInput {
    OperationInput {
        operation_id: id.into(),
        role: "data".into(),
        range: ByteRange::new(0, 4096).unwrap(),
    }
}

fn mapping() -> NativeMappingRef {
    NativeMappingRef {
        view_id: "view".into(),
        adapter_id: "adapter".into(),
        adapter_version: "1".into(),
        mapping_sha256: "a".repeat(64),
        version_witness_sha256: "b".repeat(64),
        object_version: domain::structure::ObjectVersionId("mapping-version".into()),
        native_versions: vec![domain::structure::NativeVersion::LvmLabel],
    }
}

fn translated_window_plan() -> ReadOperationPlan {
    let physical = ByteRange::new(1024, 8).unwrap();
    let logical = ByteRange::new(0, 4).unwrap();
    let backing = BackingVersionRef::new(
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
    .unwrap();
    ReadOperationPlan {
        view_id: "view".into(),
        target_id: "target".into(),
        root_operation_id: "window".into(),
        operations: vec![
            ReadOperationNode {
                id: "bytes".into(),
                view_id: "view".into(),
                output_space: AddressSpace::PhysicalByte,
                output_range: physical,
                operation: ReadOperation::ReadBackingRange {
                    backing,
                    range: physical,
                },
            },
            ReadOperationNode {
                id: "window".into(),
                view_id: "view".into(),
                output_space: AddressSpace::File,
                output_range: logical,
                operation: ReadOperation::Window {
                    input: OperationInput {
                        range: ByteRange::new(1026, 4).unwrap(),
                        ..input("bytes")
                    },
                    output_range: logical,
                    mapping: None,
                },
            },
        ],
    }
}

fn assert_rejected_plan(plan: &ReadOperationPlan) {
    let serialized = serde_json::to_string(plan).unwrap();
    assert!(serde_json::from_str::<ReadOperationPlan>(&serialized).is_err());
}

#[test]
fn window_range_translation_matches_an_independent_eight_byte_example() {
    let physical_bytes = *b"ABCDEFGH";
    let original = translated_window_plan();
    original.validate().unwrap();
    assert_eq!(
        serde_json::from_str::<ReadOperationPlan>(&serde_json::to_string(&original).unwrap())
            .unwrap(),
        original
    );
    let selected = &original.operations[1];
    assert_eq!(selected.output_range, ByteRange::new(0, 4).unwrap());
    if let ReadOperation::Window {
        input,
        output_range,
        ..
    } = &selected.operation
    {
        assert_eq!(input.range, ByteRange::new(1026, 4).unwrap());
        assert_eq!(*output_range, ByteRange::new(0, 4).unwrap());
        let parent_start = original.operations[0].output_range.start();
        let start = usize::try_from(input.range.start() - parent_start).unwrap();
        let end = usize::try_from(input.range.end() - parent_start).unwrap();
        assert_eq!(&physical_bytes[start..end], b"CDEF");
        assert_eq!(output_range.length(), 4);
    } else {
        panic!("expected the window operation");
    }
}

#[test]
fn window_declared_output_cannot_create_or_discard_input_bytes() {
    for length in [3, 5] {
        let mut invalid = translated_window_plan();
        let claimed = ByteRange::new(0, length).unwrap();
        invalid.operations[1].output_range = claimed;
        if let ReadOperation::Window { output_range, .. } = &mut invalid.operations[1].operation {
            *output_range = claimed;
        }
        assert!(matches!(
            invalid.validate(),
            Err(OperationModelError::InvalidRange)
        ));
        assert_rejected_plan(&invalid);
    }
}

#[test]
fn window_node_cannot_override_the_declared_translated_output() {
    let original = translated_window_plan();
    for claimed in [
        ByteRange::new(0, 5).unwrap(),
        ByteRange::new(0, 3).unwrap(),
        ByteRange::new(1, 4).unwrap(),
    ] {
        let mut invalid = original.clone();
        invalid.operations[1].output_range = claimed;
        assert!(matches!(
            invalid.validate(),
            Err(OperationModelError::InvalidRange)
        ));
        assert_rejected_plan(&invalid);
    }
}

#[test]
fn window_translation_checks_both_ends_of_the_selected_parent_range() {
    for selected in [
        ByteRange::new(1023, 4).unwrap(),
        ByteRange::new(1029, 4).unwrap(),
    ] {
        let mut invalid = translated_window_plan();
        if let ReadOperation::Window { input, .. } = &mut invalid.operations[1].operation {
            input.range = selected;
        }
        assert!(matches!(
            invalid.validate(),
            Err(OperationModelError::InvalidRange)
        ));
        assert_rejected_plan(&invalid);
    }
}

#[test]
fn window_translation_preserves_exact_u64_endpoints_and_empty_boundary_ranges() {
    for (start, length) in [(u64::MAX - 4, 4), (u64::MAX, 0)] {
        let physical = ByteRange::new(start, length).unwrap();
        let logical = ByteRange::new(0, length).unwrap();
        let mut valid = translated_window_plan();
        valid.operations[0].output_range = physical;
        if let ReadOperation::ReadBackingRange { range, .. } = &mut valid.operations[0].operation {
            *range = physical;
        }
        valid.operations[1].output_range = logical;
        valid.operations[1].operation = ReadOperation::Window {
            input: OperationInput {
                range: physical,
                ..input("bytes")
            },
            output_range: logical,
            mapping: None,
        };
        valid.validate().unwrap();
        assert_eq!(
            serde_json::from_str::<ReadOperationPlan>(&serde_json::to_string(&valid).unwrap())
                .unwrap(),
            valid
        );
    }
}

#[test]
fn verification_and_replica_selection_preserve_the_selected_input_coordinates() {
    for operation in [
        ReadOperation::VerifyUnit {
            input: OperationInput {
                range: ByteRange::new(1026, 4).unwrap(),
                ..input("bytes")
            },
            method: ReadVerification::ContentDigest,
            expected_sha256: Some(hex::encode(Sha256::digest(b"CDEF"))),
        },
        ReadOperation::SelectReplica {
            selected: OperationInput {
                range: ByteRange::new(1026, 4).unwrap(),
                ..input("bytes")
            },
            witness_sha256: "a".repeat(64),
        },
    ] {
        let mut valid = translated_window_plan();
        valid.operations[1].operation = operation;
        valid.operations[1].output_space = AddressSpace::PhysicalByte;
        valid.operations[1].output_range = ByteRange::new(1026, 4).unwrap();
        valid.validate().unwrap();
        assert_eq!(
            serde_json::from_str::<ReadOperationPlan>(&serde_json::to_string(&valid).unwrap())
                .unwrap(),
            valid
        );
        for claimed in [
            ByteRange::new(0, 4).unwrap(),
            ByteRange::new(1026, 3).unwrap(),
            ByteRange::new(1026, 5).unwrap(),
        ] {
            let mut invalid = valid.clone();
            invalid.operations[1].output_range = claimed;
            assert!(matches!(
                invalid.validate(),
                Err(OperationModelError::InvalidRange)
            ));
            assert_rejected_plan(&invalid);
        }
        let mut invalid = valid;
        invalid.operations[1].output_space = AddressSpace::File;
        assert!(matches!(
            invalid.validate(),
            Err(OperationModelError::InvalidOutputSpace)
        ));
        assert_rejected_plan(&invalid);
    }
}

#[test]
fn disjoint_ranges_from_one_parent_can_share_the_same_input_role() {
    let mut valid = translated_window_plan();
    valid.operations[1].operation = ReadOperation::MapExtents {
        mapping: mapping(),
        inputs: vec![
            OperationInput {
                range: ByteRange::new(1024, 2).unwrap(),
                ..input("bytes")
            },
            OperationInput {
                range: ByteRange::new(1030, 2).unwrap(),
                ..input("bytes")
            },
        ],
    };
    valid.validate().unwrap();
    assert_eq!(
        serde_json::from_str::<ReadOperationPlan>(&serde_json::to_string(&valid).unwrap()).unwrap(),
        valid
    );
}

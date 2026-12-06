use domain::structure::{
    AddressSpace, ByteRange, NativeMappingRef, OperationInput, OperationModelError, ReadOperation,
    ReadOperationNode, ReadOperationPlan,
};

fn range() -> ByteRange {
    ByteRange::new(0, 16_385).unwrap()
}

fn mapping() -> NativeMappingRef {
    NativeMappingRef {
        view_id: "view".into(),
        adapter_id: "native".into(),
        adapter_version: "1".into(),
        mapping_sha256: "a".repeat(64),
        version_witness_sha256: "b".repeat(64),
        object_version: domain::structure::ObjectVersionId("mapping-version".into()),
        native_versions: vec![domain::structure::NativeVersion::LvmLabel],
    }
}

fn leaf() -> ReadOperationNode {
    ReadOperationNode {
        id: "leaf".into(),
        view_id: "view".into(),
        output_space: AddressSpace::LogicalBlock,
        output_range: range(),
        operation: ReadOperation::NativeZero {
            mapping: mapping(),
            range: range(),
            reason: serde_json::from_str("\"unmapped_thin_block\"").unwrap(),
            evidence_sha256: "c".repeat(64),
        },
    }
}

fn plan(root: &str, operations: Vec<ReadOperationNode>) -> ReadOperationPlan {
    ReadOperationPlan {
        view_id: "view".into(),
        target_id: "target".into(),
        root_operation_id: root.into(),
        operations,
    }
}

fn inputs(count: u64) -> Vec<OperationInput> {
    (0..count)
        .map(|start| OperationInput {
            operation_id: "leaf".into(),
            role: "data".into(),
            range: ByteRange::new(start, 1).unwrap(),
        })
        .collect()
}

fn mapped(id: &str, inputs: Vec<OperationInput>) -> ReadOperationNode {
    let length = inputs.iter().map(|input| input.range.length()).sum();
    ReadOperationNode {
        id: id.into(),
        output_range: ByteRange::new(0, length).unwrap(),
        operation: ReadOperation::MapExtents {
            mapping: mapping(),
            inputs,
        },
        ..leaf()
    }
}

fn assert_limit(plan: ReadOperationPlan) {
    assert!(matches!(
        plan.validate(),
        Err(OperationModelError::PlanLimit)
    ));
    assert!(
        serde_json::from_value::<ReadOperationPlan>(serde_json::to_value(plan).unwrap()).is_err()
    );
}

#[test]
fn node_budget_accepts_4096_reachable_nodes_and_rejects_the_next_node() {
    let mut operations = vec![leaf()];
    let mut parent = "leaf".to_owned();
    for index in 1..4096 {
        let id = format!("window-{index}");
        operations.push(ReadOperationNode {
            id: id.clone(),
            operation: ReadOperation::Window {
                input: OperationInput {
                    operation_id: parent,
                    role: "data".into(),
                    range: range(),
                },
                output_range: range(),
                mapping: None,
            },
            ..leaf()
        });
        parent = id;
    }
    let valid = plan(&parent, operations);
    valid.validate().unwrap();
    let mut invalid = valid;
    invalid.operations.push(leaf());
    assert_limit(invalid);
}

#[test]
fn input_budget_is_checked_for_each_operation() {
    assert_limit(plan(
        "mapped",
        vec![leaf(), mapped("mapped", inputs(16_385))],
    ));
}

#[test]
fn aggregate_dependency_budget_counts_edges_from_all_nodes() {
    let mut root_inputs = vec![
        OperationInput {
            operation_id: "a".into(),
            role: "data".into(),
            range: ByteRange::new(0, 8192).unwrap(),
        },
        OperationInput {
            operation_id: "b".into(),
            role: "data".into(),
            range: ByteRange::new(0, 8192).unwrap(),
        },
    ];
    let root = mapped("root", root_inputs.clone());
    assert_limit(plan(
        "root",
        vec![
            leaf(),
            mapped("a", inputs(8192)),
            mapped("b", inputs(8192)),
            root,
        ],
    ));
    root_inputs.pop();
    root_inputs[0].range = ByteRange::new(0, 16_383).unwrap();
    let valid = plan(
        "root",
        vec![
            leaf(),
            mapped("a", inputs(16_383)),
            mapped("root", root_inputs),
        ],
    );
    valid.validate().unwrap();
}

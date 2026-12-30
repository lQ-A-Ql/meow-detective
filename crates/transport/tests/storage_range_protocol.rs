use domain::{
    storage_range::StorageRangePlan,
    structure::{
        AcquisitionId, AddressSpace, BackingVersionRef, ByteRange, ReadOperation,
        ReadOperationNode, ReadOperationPlan, SourceCaptureRef, SourceRevisionRef,
    },
};
use prost::Message;
use transport::{
    proto::meow::{
        infrastructure::v1 as wire, structure::operations::v1::read_operation::Operation,
    },
    storage_range,
};

const LARGE_OFFSET: u64 = 9_007_199_254_740_993;

fn source() -> SourceRevisionRef {
    SourceRevisionRef {
        case_id: "case".into(),
        source_id: "source".into(),
        revision: u64::MAX,
    }
}

fn plan() -> StorageRangePlan {
    let source = source();
    let range = ByteRange::new(LARGE_OFFSET, 4096).unwrap();
    let backing = BackingVersionRef::new(
        SourceCaptureRef::new(source.clone(), AcquisitionId("capture".into())).unwrap(),
        "instance".into(),
        Some("a".repeat(64)),
        "change-token".into(),
    )
    .unwrap();
    let plan = ReadOperationPlan {
        view_id: "view".into(),
        target_id: "target".into(),
        root_operation_id: "root".into(),
        operations: vec![ReadOperationNode {
            id: "root".into(),
            view_id: "view".into(),
            output_space: AddressSpace::PhysicalByte,
            output_range: range,
            operation: ReadOperation::ReadBackingRange { backing, range },
        }],
    };
    plan.validate().unwrap();
    let roots = [domain::structure::StorageRoot {
        capture: backing_capture(&plan.operations[0]),
        verified_container_sha256: None,
    }];
    let domains = plan.range_domains(&roots, |_| None).unwrap();
    StorageRangePlan {
        source,
        plan,
        domains,
    }
}

fn backing_capture(node: &ReadOperationNode) -> SourceCaptureRef {
    let ReadOperation::ReadBackingRange { backing, .. } = &node.operation else {
        panic!("expected physical backing");
    };
    backing.capture.clone()
}

#[test]
fn storage_windows_are_sorted_bound_to_sources_and_never_widen_an_empty_selection() {
    use domain::structure::{StoragePublication, VersionSelection};
    use transport::proto::meow::structure::primitives::v1 as primitive;
    use transport::structure_runs::storage_selection;
    let range = |start, length| primitive::ByteRange { start, length };
    let input = |ranges| primitive::StorageWindow {
        source_id: "disk".into(),
        ranges,
    };
    let request = |windows| primitive::StorageSelection {
        windows,
        publication: Some(primitive::storage_selection::Publication::Inspect(
            primitive::Empty {},
        )),
    };
    let selection = storage_selection(request(vec![input(vec![
        range(LARGE_OFFSET, 1024),
        range(1, 7),
    ])]))
    .unwrap();
    assert_eq!(selection.publication, StoragePublication::Inspect);
    assert_eq!(selection.windows["disk"][0].start(), 1);
    assert_eq!(selection.windows["disk"][1].start(), LARGE_OFFSET);
    let version = VersionSelection::Storage { selection };
    assert_eq!(
        serde_json::from_value::<VersionSelection>(serde_json::to_value(&version).unwrap())
            .unwrap(),
        version
    );
    for windows in [
        vec![input(vec![])],
        vec![input(vec![range(1, 0)])],
        vec![input(vec![range(u64::MAX, 1)])],
        vec![input(vec![range(3, 8), range(1, 3)])],
        vec![input(vec![range(0, 1)]), input(vec![range(2, 1)])],
    ] {
        assert!(storage_selection(request(windows)).is_err());
    }
}

#[test]
fn binary_request_keeps_large_ranges_and_rejects_overflow_before_execution() {
    let request = wire::GetStorageRangePlanRequest {
        case_id: "case".into(),
        source_id: "source".into(),
        revision: 7,
        start: LARGE_OFFSET,
        length: 4096,
    };
    let decoded =
        wire::GetStorageRangePlanRequest::decode(request.encode_to_vec().as_slice()).unwrap();
    let model = storage_range::request(decoded, "case").unwrap();
    assert_eq!(model.range, ByteRange::new(LARGE_OFFSET, 4096).unwrap());
    assert_eq!(model.source_id.0, "source");
    assert_eq!(model.revision, 7);
    assert!(storage_range::request(
        wire::GetStorageRangePlanRequest {
            revision: 0,
            ..request.clone()
        },
        "case",
    )
    .is_err());
    assert_eq!(
        storage_range::request(request.clone(), "another-case")
            .unwrap_err()
            .category,
        "validation"
    );
    for (start, length) in [(u64::MAX, 1), (0, 0)] {
        assert!(storage_range::request(
            wire::GetStorageRangePlanRequest {
                start,
                length,
                ..request.clone()
            },
            "case",
        )
        .is_err());
    }
    let full = storage_range::request(
        wire::GetStorageRangePlanRequest {
            start: 0,
            length: u64::MAX,
            ..request
        },
        "case",
    )
    .unwrap();
    assert_eq!(full.range.length(), u64::MAX);
}

#[test]
fn binary_plan_preserves_complete_backing_identity_and_precise_ranges() {
    let bytes = storage_range::response(Ok(plan()));
    let decoded = wire::GetStorageRangePlanResponse::decode(bytes.as_slice()).unwrap();
    let Some(wire::get_storage_range_plan_response::Result::Value(value)) = decoded.result else {
        panic!("expected storage range plan");
    };
    let reference = value.source.unwrap();
    assert_eq!(reference.case_id, "case");
    assert_eq!(reference.source_id, "source");
    assert_eq!(reference.revision, u64::MAX);
    let domains = value.domains.unwrap();
    assert_eq!(domains.roots, ["source"]);
    assert_eq!(domains.lost_on_failure, ["source"]);
    assert!(domains.shared_roots.is_empty());
    let value = value.plan.unwrap();
    assert_eq!(value.root_operation_id, "root");
    assert_eq!(value.operations.len(), 1);
    let operation = &value.operations[0];
    assert_eq!(operation.output_range.as_ref().unwrap().start, LARGE_OFFSET);
    let Some(Operation::ReadBackingRange(read)) = &operation.operation else {
        panic!("expected backing read");
    };
    assert_eq!(read.range.as_ref().unwrap().length, 4096);
    let backing = read.backing.as_ref().unwrap();
    assert_eq!(backing.instance_id, "instance");
    assert_eq!(backing.change_token, "change-token");
    assert_eq!(backing.content_manifest_blake3, Some("a".repeat(64)));
    let capture = backing.capture.as_ref().unwrap();
    assert_eq!(capture.acquisition_id, "capture");
    assert_eq!(capture.source.as_ref().unwrap().revision, u64::MAX);
}

#[test]
fn binary_failure_has_no_successful_plan() {
    let bytes = storage_range::response(Err(transport::CommandError::cancelled(
        "The operation was cancelled",
    )));
    let decoded = wire::GetStorageRangePlanResponse::decode(bytes.as_slice()).unwrap();
    assert!(matches!(
        decoded.result,
        Some(wire::get_storage_range_plan_response::Result::Error(_))
    ));
}

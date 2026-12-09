use domain::structure::{
    canonical_identity, canonical_identity_digest, AddressSpace, ByteRange, NativeMappingRef,
    ReadOperation, ReadOperationNode, ReadOperationPlan, TargetSelector,
};

use crate::{
    source_runtime::collection_input::MappedCollectionInput,
    structure_access::{version_block_view_id, RegisteredMappingError},
};

pub(super) fn validate_page(
    selected: &ReadOperationNode,
    page: &ReadOperationPlan,
) -> Result<(), RegisteredMappingError> {
    let ReadOperation::NativeRange {
        mapping: expected, ..
    } = &selected.operation
    else {
        return Err(RegisteredMappingError::Changed);
    };
    let actual = page
        .operations
        .iter()
        .find(|node| node.id == page.root_operation_id)
        .and_then(|node| node.operation.mapping())
        .ok_or(RegisteredMappingError::MissingInput)?;
    if page.view_id != selected.view_id
        || actual.view_id != expected.view_id
        || actual.adapter_id != expected.adapter_id
        || actual.adapter_version != expected.adapter_version
        || actual.mapping_sha256 != expected.mapping_sha256
        || actual.object_version != expected.object_version
        || actual.native_versions != expected.native_versions
    {
        return Err(RegisteredMappingError::Changed);
    }
    Ok(())
}

pub(super) fn entry(
    input: &MappedCollectionInput,
    range: ByteRange,
) -> Result<ReadOperationPlan, RegisteredMappingError> {
    let view_id = version_block_view_id(&input.capture.source, &input.version, &input.source_kind)?;
    let (adapter_id, adapter_version) = match input.source_kind {
        domain::DataSourceKind::MdRaid => ("fs-lvm/mdraid", "native-md-range/1"),
        domain::DataSourceKind::LvmLogicalVolume => ("fs-lvm", "native-lv-range/1"),
        _ => return Err(RegisteredMappingError::Unsupported),
    };
    let operation = ReadOperation::NativeRange {
        capture: input.capture.clone(),
        mapping: NativeMappingRef {
            view_id: view_id.clone(),
            adapter_id: adapter_id.into(),
            adapter_version: adapter_version.into(),
            mapping_sha256: input.version.mapping_sha256.clone(),
            version_witness_sha256: canonical_identity_digest(
                "registered-native-plan-version-v1",
                &(&input.capture, &input.version),
            )?,
            object_version: input.version.id.clone(),
            native_versions: input.version.native_versions.clone(),
        },
        range,
        page_bytes: super::NATIVE_OPERATION_PAGE_BYTES,
    };
    let root_operation_id =
        canonical_identity("native-read-operation-v1", &(&view_id, range, &operation))?;
    let plan = ReadOperationPlan {
        target_id: TargetSelector::Block {
            view_id: view_id.clone(),
            range,
        }
        .identity()
        .map_err(|_| RegisteredMappingError::Changed)?,
        root_operation_id: root_operation_id.clone(),
        operations: vec![ReadOperationNode {
            id: root_operation_id,
            view_id: view_id.clone(),
            output_space: AddressSpace::LogicalBlock,
            output_range: range,
            operation,
        }],
        view_id,
    };
    plan.validate()?;
    Ok(plan)
}

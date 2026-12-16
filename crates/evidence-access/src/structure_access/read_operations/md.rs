use domain::structure::{
    canonical_identity_digest, ByteRange, NativeAlgorithmRef, NativeMappingRef, OperationInput,
    ReadOperation,
};
use fs_lvm::mdraid::MdHelperRole;
use fs_lvm::mdraid::MdReadLeaf;
use fs_lvm::mdraid::MdReadOperation;
use fs_lvm::mdraid::MdReadStep;

use super::{lvm, BlockMappingNode, Projection, RegisteredMappingError};
use crate::structure_access::RegisteredMdMapping;

pub(super) fn project(
    owner: &mut Projection<'_>,
    node: &BlockMappingNode,
    native: &RegisteredMdMapping,
) -> Result<String, RegisteredMappingError> {
    let mapping = owner.witness(
        node,
        &native.view_id,
        ("fs-lvm/mdraid", "native-md-range/1"),
        &native.mapping_sha256,
        &native.native,
    )?;
    let mut inputs = Vec::new();
    for step in &native.native.steps {
        let output = ByteRange::new(step.logical_start, step.length)?;
        let id = step_operation(owner, node, native, step, &mapping)?;
        inputs.push(OperationInput {
            operation_id: id,
            role: "stripe".into(),
            range: output,
        });
    }
    owner.insert(
        &native.view_id,
        node.requested,
        ReadOperation::Interleave { mapping, inputs },
    )
}

fn step_operation(
    owner: &mut Projection<'_>,
    node: &BlockMappingNode,
    native: &RegisteredMdMapping,
    step: &MdReadStep,
    mapping: &NativeMappingRef,
) -> Result<String, RegisteredMappingError> {
    let output = ByteRange::new(step.logical_start, step.length)?;
    let operation = match &step.operation {
        MdReadOperation::Direct { input } => {
            return leaf(owner, node, native, input, output, mapping);
        }
        MdReadOperation::CompareReadableReplicas {
            copies,
            preferred_slot,
        } => {
            let copies = copies
                .iter()
                .map(|input| {
                    Ok(OperationInput {
                        operation_id: leaf(owner, node, native, input, output, mapping)?,
                        role: "replica".into(),
                        range: output,
                    })
                })
                .collect::<Result<Vec<_>, RegisteredMappingError>>()?;
            ReadOperation::NativeReplicaComparison {
                mapping: mapping.clone(),
                copies,
                algorithm: algorithm(
                    "md-readable-replica-compare",
                    mapping,
                    &(preferred_slot, step),
                )?,
            }
        }
        MdReadOperation::Parity { target, recovery } => {
            let direct = target
                .as_ref()
                .map(|input| -> Result<OperationInput, RegisteredMappingError> {
                    Ok(OperationInput {
                        operation_id: leaf(owner, node, native, input, output, mapping)?,
                        role: "direct".into(),
                        range: output,
                    })
                })
                .transpose()?;
            let helpers = recovery
                .helpers
                .iter()
                .map(|helper| {
                    let role = match helper.role {
                        MdHelperRole::Data { .. } => "data",
                        MdHelperRole::P => "p",
                        MdHelperRole::Q => "q",
                    };
                    Ok(OperationInput {
                        operation_id: leaf(owner, node, native, &helper.input, output, mapping)?,
                        role: role.into(),
                        range: output,
                    })
                })
                .collect::<Result<Vec<_>, RegisteredMappingError>>()?;
            let id = match recovery.algorithm {
                fs_lvm::mdraid::MdRecoveryAlgorithm::Xor => "md-xor",
                fs_lvm::mdraid::MdRecoveryAlgorithm::Raid6Pq => "md-raid6-pq",
            };
            ReadOperation::NativeRecovery {
                mapping: mapping.clone(),
                direct,
                helpers,
                algorithm: algorithm(id, mapping, recovery)?,
            }
        }
    };
    owner.insert(&native.view_id, output, operation)
}

fn leaf(
    owner: &mut Projection<'_>,
    node: &BlockMappingNode,
    mapping: &RegisteredMdMapping,
    input: &MdReadLeaf,
    output: ByteRange,
    md_witness: &NativeMappingRef,
) -> Result<String, RegisteredMappingError> {
    let range = ByteRange::new(input.source_offset, input.length)?;
    let member = mapping
        .members
        .iter()
        .find(|member| {
            member.slot == input.slot
                && member.requested.start() <= range.start()
                && member.requested.end() >= range.end()
        })
        .ok_or(RegisteredMappingError::MissingInput)?;
    let mut lv_witness = NativeMappingRef {
        view_id: member.layer_view_id.clone(),
        adapter_id: "fs-lvm/member".into(),
        adapter_version: "native-member-range/1".into(),
        version_witness_sha256: canonical_identity_digest("native-mapping-witness-v1", member)?,
        ..md_witness.clone()
    };
    lv_witness
        .native_versions
        .extend(member.native_version.clone());
    let layers = lvm::LvLayers::new(node, &lv_witness, &member.spans)?;
    let mut inputs = Vec::new();
    for span in &member.spans {
        let start = span.logical_range.start().max(range.start());
        let end = span.logical_range.end().min(range.end());
        if start >= end {
            continue;
        }
        // The dependency uses the committed complete member span; Window selects
        // only the bytes required by this native step.
        let id = lvm::span_operation(owner, node, span, &layers, member.thin_witness.as_ref())?;
        inputs.push(OperationInput {
            operation_id: id,
            role: "extent".into(),
            range: ByteRange::new(start, end - start)?,
        });
    }
    inputs.extend(lvm::metadata_inputs(
        owner,
        node,
        &member.metadata_spans,
        &layers,
        member.thin_witness.as_ref(),
    )?);
    let member_id = owner.insert(
        &member.layer_view_id,
        range,
        ReadOperation::MapExtents {
            mapping: lv_witness,
            inputs,
        },
    )?;
    lvm::window(
        owner,
        OperationInput {
            operation_id: member_id,
            role: "member".into(),
            range,
        },
        output,
        md_witness,
    )
}

fn algorithm<T: serde::Serialize + ?Sized>(
    id: &str,
    mapping: &NativeMappingRef,
    parameters: &T,
) -> Result<NativeAlgorithmRef, RegisteredMappingError> {
    Ok(NativeAlgorithmRef {
        id: id.into(),
        version: "1".into(),
        parameters_sha256: canonical_identity_digest("native-md-algorithm-v1", parameters)?,
        version_witness_sha256: mapping.version_witness_sha256.clone(),
    })
}

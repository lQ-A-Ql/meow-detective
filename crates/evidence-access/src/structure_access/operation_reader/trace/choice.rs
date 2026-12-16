use std::io;

use domain::structure::{ByteRange, NativeAlgorithmRef, ReadOperationNode};
use fs_lvm::mdraid::MdReadLeaf;
use fs_lvm::mdraid::MdReadOperation;

use super::NativeBranch;
use crate::structure_access::{NativeBlockMapping, RegisteredBlockMapping};

pub(in crate::structure_access::operation_reader) enum NativeBranchKind {
    Direct,
    Replica(usize),
    Helper(usize),
}

pub(in crate::structure_access::operation_reader) fn native_branch(
    mapping: &RegisteredBlockMapping,
    node: &ReadOperationNode,
    selected: ByteRange,
    kind: NativeBranchKind,
    role: &str,
    algorithm: Option<&NativeAlgorithmRef>,
) -> io::Result<Option<NativeBranch>> {
    let Some(witness) = node.operation.mapping() else {
        return Ok(None);
    };
    if witness.adapter_id != "fs-lvm/mdraid" {
        return Ok(None);
    }
    let native = mapping
        .nodes
        .iter()
        .filter_map(|node| match &node.mapping {
            NativeBlockMapping::Md(native) if native.view_id == witness.view_id => Some(native),
            _ => None,
        })
        .find(|native| native.mapping_sha256 == witness.mapping_sha256)
        .ok_or_else(|| invalid("native trace MD mapping witness is missing"))?;
    let step = native
        .native
        .steps
        .iter()
        .find(|step| {
            step.logical_start <= selected.start()
                && step
                    .logical_start
                    .checked_add(step.length)
                    .is_some_and(|end| end >= selected.end())
        })
        .ok_or_else(|| invalid("native trace MD step is missing"))?;
    let input = match (&step.operation, kind) {
        (MdReadOperation::Direct { input }, NativeBranchKind::Direct) => input,
        (
            MdReadOperation::CompareReadableReplicas { copies, .. },
            NativeBranchKind::Replica(index),
        ) => copies
            .get(index)
            .ok_or_else(|| invalid("native trace replica is missing"))?,
        (MdReadOperation::Parity { target, .. }, NativeBranchKind::Direct) => target
            .as_ref()
            .ok_or_else(|| invalid("native trace direct member is missing"))?,
        (MdReadOperation::Parity { recovery, .. }, NativeBranchKind::Helper(index)) => {
            &recovery
                .helpers
                .get(index)
                .ok_or_else(|| invalid("native trace helper is missing"))?
                .input
        }
        _ => {
            return Err(invalid(
                "native trace selected branch differs from its native step",
            ))
        }
    };
    Ok(Some(branch(input, &witness.view_id, role, algorithm)))
}

fn branch(
    input: &MdReadLeaf,
    view_id: &str,
    role: &str,
    algorithm: Option<&NativeAlgorithmRef>,
) -> NativeBranch {
    NativeBranch {
        view_id: view_id.into(),
        role: role.into(),
        slot: Some(input.slot),
        algorithm: algorithm.cloned(),
    }
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

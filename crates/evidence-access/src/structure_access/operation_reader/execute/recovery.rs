use std::{io, sync::Arc};

use domain::structure::{
    canonical_identity_digest, ByteRange, NativeAlgorithmRef, OperationInput, ReadOperationNode,
};
use fs_lvm::mdraid::read_plan::MdReadOperation;

use super::{invalid, limit, recoverable, Executor};
use crate::structure_access::NativeBlockMapping;

impl Executor<'_> {
    pub(super) fn recover(
        &mut self,
        node: &ReadOperationNode,
        selected: ByteRange,
        helpers: &[OperationInput],
        algorithm: &NativeAlgorithmRef,
    ) -> io::Result<Arc<Vec<u8>>> {
        let mut recovery = self
            .mapping
            .nodes
            .iter()
            .filter_map(|node| match &node.mapping {
                NativeBlockMapping::Md(mapping) => Some(mapping),
                _ => None,
            })
            .flat_map(|mapping| &mapping.native.steps)
            .find_map(|step| match &step.operation {
                MdReadOperation::Parity { recovery, .. }
                    if canonical_identity_digest("native-md-algorithm-v1", recovery)
                        .is_ok_and(|digest| digest == algorithm.parameters_sha256) =>
                {
                    Some(recovery.clone())
                }
                _ => None,
            })
            .ok_or_else(|| invalid("native recovery parameters are absent"))?;
        if recovery.helpers.len() != helpers.len() {
            return Err(invalid("native recovery helper list changed"));
        }
        let mut buffers = Vec::new();
        let mut selected_inputs = Vec::new();
        for (index, input) in helpers.iter().enumerate() {
            let branch = self.branch(
                node,
                selected,
                super::super::trace::NativeBranchKind::Helper(index),
                &input.role,
                Some(algorithm),
            )?;
            match self.selected_input(input, selected, branch) {
                Ok((bytes, input)) => {
                    buffers.push(Some(bytes));
                    selected_inputs.push(input);
                }
                Err(error) if recoverable(&error) => {
                    buffers.push(None);
                    selected_inputs.push(None);
                }
                Err(error) => return Err(error),
            }
        }
        let delta = selected.start() - node.output_range.start();
        recovery.parameters.within_chunk = recovery
            .parameters
            .within_chunk
            .checked_add(delta)
            .ok_or_else(|| invalid("native recovery offset overflows"))?;
        for helper in &mut recovery.helpers {
            helper.input.source_offset = helper
                .input
                .source_offset
                .checked_add(delta)
                .ok_or_else(|| invalid("native helper offset overflows"))?;
            helper.input.length = selected.length();
        }
        let work = selected
            .length()
            .checked_mul((helpers.len() as u64).saturating_mul(5) + 4)
            .ok_or_else(|| limit("native recovery workspace size overflows"))?;
        self.charge(work)?;
        let inputs = recovery
            .helpers
            .iter()
            .zip(&buffers)
            .map(|(helper, bytes)| {
                (
                    helper.input.slot,
                    bytes.as_ref().map(|value| value.as_ref().clone()),
                )
            })
            .collect::<Vec<_>>();
        let mut output = vec![0; selected.length() as usize];
        let result =
            fs_lvm::mdraid::recovery::recover_range_with_selection(&recovery, &inputs, &mut output);
        drop(inputs);
        self.used_bytes -= work as usize;
        self.select_recovery(result?, &recovery.helpers, &selected_inputs)?;
        self.charge(selected.length())?;
        Ok(Arc::new(output))
    }
}

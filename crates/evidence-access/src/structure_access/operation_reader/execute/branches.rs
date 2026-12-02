use std::{io, sync::Arc};

use domain::structure::{
    ByteRange, NativeAlgorithmRef, NativeReadSelectionBranch, OperationInput, ReadOperationNode,
};

use super::{invalid, recoverable, Executor, NativeBranchKind};

impl Executor<'_> {
    pub(super) fn compare_replicas(
        &mut self,
        node: &ReadOperationNode,
        selected: ByteRange,
        copies: &[OperationInput],
        algorithm: &NativeAlgorithmRef,
    ) -> io::Result<Arc<Vec<u8>>> {
        let mut value = None;
        let mut last = None;
        let mut selected_inputs = Vec::new();
        for (index, input) in copies.iter().enumerate() {
            let branch = self.branch(
                node,
                selected,
                NativeBranchKind::Replica(index),
                &input.role,
                Some(algorithm),
            )?;
            match self.selected_input(input, selected, branch) {
                Ok((bytes, _)) if value.as_ref().is_some_and(|prior| prior != &bytes) => {
                    return Err(invalid("native readable replicas disagree"))
                }
                Ok((bytes, input)) => {
                    value = Some(bytes);
                    selected_inputs.extend(input);
                }
                Err(error) if recoverable(&error) => last = Some(error),
                Err(error) => return Err(error),
            }
        }
        let value = value
            .ok_or_else(|| last.unwrap_or_else(|| invalid("native view has no readable copy")))?;
        self.trace.select(
            NativeReadSelectionBranch::ReplicaComparison,
            selected_inputs,
        )?;
        Ok(value)
    }

    pub(super) fn recover_or_direct(
        &mut self,
        node: &ReadOperationNode,
        selected: ByteRange,
        direct: Option<&OperationInput>,
        helpers: &[OperationInput],
        algorithm: &NativeAlgorithmRef,
    ) -> io::Result<Arc<Vec<u8>>> {
        if let Some(input) = direct {
            let branch =
                self.branch(node, selected, NativeBranchKind::Direct, &input.role, None)?;
            match self.selected_input(input, selected, branch) {
                Ok((bytes, input)) => {
                    self.trace.select(
                        NativeReadSelectionBranch::Direct,
                        input.into_iter().collect(),
                    )?;
                    return Ok(bytes);
                }
                Err(error) if recoverable(&error) => {}
                Err(error) => return Err(error),
            }
        }
        self.recover(node, selected, helpers, algorithm)
    }
}

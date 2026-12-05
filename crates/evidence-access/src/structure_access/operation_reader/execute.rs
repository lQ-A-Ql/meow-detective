use std::{io, sync::Arc};

use domain::structure::{
    ByteRange, NativeReadTraceKind, OperationInput, ReadOperation, ReadOperationNode,
};

use super::{
    invalid,
    trace::{native_branch, NativeBranch, NativeBranchKind},
    Executor,
};

mod branches;
mod leaf;
mod recovery;
mod selection;

impl Executor<'_> {
    pub(super) fn evaluate(&mut self, id: &str, selected: ByteRange) -> io::Result<Arc<Vec<u8>>> {
        self.evaluate_edge(id, selected, "output", None)
    }

    fn evaluate_edge(
        &mut self,
        id: &str,
        selected: ByteRange,
        role: &str,
        branch: Option<NativeBranch>,
    ) -> io::Result<Arc<Vec<u8>>> {
        evidence_core::reader::check_read_control(self.cancel, self.deadline)?;
        if self.depth >= 512 {
            return Err(limit("native operation depth limit exceeded"));
        }
        let key = (id.to_owned(), selected);
        if let Some(bytes) = self.buffers.get(&key).cloned() {
            let attempt = self.trace.begin(
                id,
                selected,
                role,
                branch,
                NativeReadTraceKind::CacheReuse,
                None,
            )?;
            let result = Ok(bytes);
            self.trace.finish(
                attempt,
                &result,
                0,
                self.buffer_sequences.get(&key).copied(),
                super::trace::TraceControl {
                    cancel: self.cancel,
                    deadline: self.deadline,
                },
            )?;
            return result;
        }
        let node = self
            .nodes
            .get(id)
            .copied()
            .ok_or_else(|| invalid("native operation is absent"))?;
        if selected.start() < node.output_range.start() || selected.end() > node.output_range.end()
        {
            return Err(invalid("native operation selection exceeds its output"));
        }
        let attempt = self.trace.begin(
            id,
            selected,
            role,
            branch,
            NativeReadTraceKind::Operation,
            None,
        )?;
        self.depth += 1;
        let result = self.evaluate_node(node, selected);
        self.depth -= 1;
        let result = result.and_then(|bytes| {
            if bytes.len() as u64 != selected.length() {
                Err(invalid("native operation output length changed"))
            } else {
                Ok(bytes)
            }
        });
        let sequence = self.trace.finish(
            attempt,
            &result,
            0,
            None,
            super::trace::TraceControl {
                cancel: self.cancel,
                deadline: self.deadline,
            },
        )?;
        let bytes = result?;
        if let Some(sequence) = sequence {
            self.buffer_sequences.insert(key.clone(), sequence);
        }
        self.buffers.insert(key, bytes.clone());
        Ok(bytes)
    }

    fn evaluate_node(
        &mut self,
        node: &ReadOperationNode,
        selected: ByteRange,
    ) -> io::Result<Arc<Vec<u8>>> {
        match &node.operation {
            ReadOperation::ReadBackingRange { backing, .. } => {
                self.read_leaf(node, backing, selected)
            }
            ReadOperation::Window { input, .. } => {
                let start = input
                    .range
                    .start()
                    .checked_add(selected.start() - node.output_range.start())
                    .ok_or_else(|| invalid("native window position overflows"))?;
                let branch =
                    self.branch(node, selected, NativeBranchKind::Direct, "direct", None)?;
                let tracked = branch.is_some();
                let (bytes, input) = self.selected_input(
                    input,
                    ByteRange::new(start, selected.length()).map_err(io::Error::other)?,
                    branch,
                )?;
                if tracked {
                    self.trace.select(
                        domain::structure::NativeReadSelectionBranch::Direct,
                        input.into_iter().collect(),
                    )?;
                }
                Ok(bytes)
            }
            ReadOperation::MapExtents { inputs, .. } | ReadOperation::Interleave { inputs, .. } => {
                self.assemble(selected, inputs)
            }
            ReadOperation::NativeZero { .. } => {
                self.charge(selected.length())?;
                Ok(Arc::new(vec![0; selected.length() as usize]))
            }
            ReadOperation::NativeReplicaComparison {
                copies, algorithm, ..
            } => self.compare_replicas(node, selected, copies, algorithm),
            ReadOperation::NativeRecovery {
                direct,
                helpers,
                algorithm,
                ..
            } => self.recover_or_direct(node, selected, direct.as_ref(), helpers, algorithm),
            _ => Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "native operation has no admitted executor",
            )),
        }
    }

    fn input(&mut self, input: &OperationInput, selected: ByteRange) -> io::Result<Arc<Vec<u8>>> {
        self.input_with_branch(input, selected, None)
    }

    fn input_with_branch(
        &mut self,
        input: &OperationInput,
        selected: ByteRange,
        branch: Option<NativeBranch>,
    ) -> io::Result<Arc<Vec<u8>>> {
        if selected.start() < input.range.start() || selected.end() > input.range.end() {
            return Err(invalid("native selected input exceeds its declared range"));
        }
        self.evaluate_edge(&input.operation_id, selected, &input.role, branch)
    }

    fn branch(
        &self,
        node: &ReadOperationNode,
        selected: ByteRange,
        kind: NativeBranchKind,
        role: &str,
        algorithm: Option<&domain::structure::NativeAlgorithmRef>,
    ) -> io::Result<Option<NativeBranch>> {
        if !self.trace.enabled()
            || node
                .operation
                .mapping()
                .is_some_and(|mapping| self.trace.has_native_branch(&mapping.view_id))
        {
            return Ok(None);
        }
        native_branch(self.mapping, node, selected, kind, role, algorithm)
    }

    fn assemble(
        &mut self,
        selected: ByteRange,
        inputs: &[OperationInput],
    ) -> io::Result<Arc<Vec<u8>>> {
        for input in inputs.iter().filter(|input| input.role == "metadata") {
            self.input(input, input.range)?;
        }
        let mut parts = Vec::new();
        let mut position = selected.start();
        for input in inputs.iter().filter(|input| input.role != "metadata") {
            let start = input.range.start().max(selected.start());
            let end = input.range.end().min(selected.end());
            if start >= end {
                continue;
            }
            if position != start {
                return Err(invalid("native output contains a gap or overlap"));
            }
            parts.push(self.input(
                input,
                ByteRange::new(start, end - start).map_err(io::Error::other)?,
            )?);
            position = end;
        }
        if position != selected.end() {
            return Err(invalid("native output is incomplete"));
        }
        if parts.len() == 1 {
            return Ok(parts.pop().expect("one native input"));
        }
        self.charge(selected.length())?;
        let mut output = Vec::with_capacity(selected.length() as usize);
        for part in parts {
            output.extend_from_slice(&part);
        }
        Ok(Arc::new(output))
    }

    fn charge(&mut self, bytes: u64) -> io::Result<()> {
        let bytes =
            usize::try_from(bytes).map_err(|_| limit("native allocation exceeds host size"))?;
        self.used_bytes = self
            .used_bytes
            .checked_add(bytes)
            .filter(|used| *used <= self.max_bytes)
            .ok_or_else(|| limit("native page allocations exceed their reservation"))?;
        Ok(())
    }
}

#[derive(Debug, thiserror::Error)]
#[error("native member read failed: {0}")]
struct MemberReadFailure(#[source] io::Error);

fn recoverable(error: &io::Error) -> bool {
    error
        .get_ref()
        .is_some_and(|cause| cause.is::<MemberReadFailure>())
}
fn limit(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::OutOfMemory, message)
}

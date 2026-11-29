use std::{io, sync::Arc};

use domain::structure::{ByteRange, OperationInput, ReadOperation, ReadOperationNode};

use super::{invalid, Executor};

mod leaf;
mod recovery;

impl Executor<'_> {
    pub(super) fn evaluate(&mut self, id: &str, selected: ByteRange) -> io::Result<Arc<Vec<u8>>> {
        evidence_core::reader::check_read_control(self.cancel, self.deadline)?;
        if self.depth >= 512 {
            return Err(limit("native operation depth limit exceeded"));
        }
        let key = (id.to_owned(), selected);
        if let Some(bytes) = self.buffers.get(&key) {
            return Ok(bytes.clone());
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
        self.depth += 1;
        let result = self.evaluate_node(node, selected);
        self.depth -= 1;
        let bytes = result?;
        if bytes.len() as u64 != selected.length() {
            return Err(invalid("native operation output length changed"));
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
            ReadOperation::ReadBackingRange { backing, .. } => self.read_leaf(backing, selected),
            ReadOperation::Window { input, .. } => {
                let start = input
                    .range
                    .start()
                    .checked_add(selected.start() - node.output_range.start())
                    .ok_or_else(|| invalid("native window position overflows"))?;
                self.input(
                    input,
                    ByteRange::new(start, selected.length()).map_err(io::Error::other)?,
                )
            }
            ReadOperation::MapExtents { inputs, .. } | ReadOperation::Interleave { inputs, .. } => {
                self.assemble(selected, inputs)
            }
            ReadOperation::NativeZero { .. } => {
                self.charge(selected.length())?;
                Ok(Arc::new(vec![0; selected.length() as usize]))
            }
            ReadOperation::NativeReplicaComparison { copies, .. } => {
                let mut value = None;
                let mut last = None;
                for input in copies {
                    match self.input(input, selected) {
                        Ok(bytes) if value.as_ref().is_some_and(|prior| prior != &bytes) => {
                            return Err(invalid("native readable replicas disagree"))
                        }
                        Ok(bytes) => value = Some(bytes),
                        Err(error) if recoverable(&error) => last = Some(error),
                        Err(error) => return Err(error),
                    }
                }
                value.ok_or_else(|| {
                    last.unwrap_or_else(|| invalid("native view has no readable copy"))
                })
            }
            ReadOperation::NativeRecovery {
                direct,
                helpers,
                algorithm,
                ..
            } => {
                if let Some(input) = direct {
                    match self.input(input, selected) {
                        Ok(bytes) => return Ok(bytes),
                        Err(error) if recoverable(&error) => {}
                        Err(error) => return Err(error),
                    }
                }
                self.recover(node, selected, helpers, algorithm)
            }
            _ => Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "native operation has no admitted executor",
            )),
        }
    }

    fn input(&mut self, input: &OperationInput, selected: ByteRange) -> io::Result<Arc<Vec<u8>>> {
        if selected.start() < input.range.start() || selected.end() > input.range.end() {
            return Err(invalid("native selected input exceeds its declared range"));
        }
        self.evaluate(&input.operation_id, selected)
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

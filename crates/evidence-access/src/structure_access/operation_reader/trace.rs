use std::{
    io,
    sync::{atomic::AtomicBool, Arc, Weak},
};

use domain::structure::{
    canonical_identity_digest, BackingVersionRef, ByteRange, NativeAlgorithmRef,
    NativeReadPlanExpansion, NativeReadSelection, NativeReadService, NativeReadTraceAttempt,
    NativeReadTraceKind, NativeReadTraceSuccess, ReadOperationPlan, ReadPriority,
};
use evidence_core::reader::{NativeReadTraceFailure, NativeReadTraceSink};
use source_kernel::source_runtime::read_scope::SourceReadScope;

mod choice;
mod selection;
pub(super) use choice::{native_branch, NativeBranchKind};

#[derive(Clone)]
pub(in crate::structure_access) struct NativeBranch {
    view_id: String,
    pub role: String,
    pub slot: Option<u32>,
    pub algorithm: Option<NativeAlgorithmRef>,
}

struct Frame {
    sequence: u64,
    branch: Option<NativeBranch>,
    metadata: bool,
    selection: Option<NativeReadSelection>,
}

struct HashedOutput {
    buffer: Weak<Vec<u8>>,
    sha256: String,
}

struct TraceOutput<'a> {
    bytes: Result<&'a [u8], &'a io::Error>,
    buffer: Option<&'a Arc<Vec<u8>>>,
}

pub(in crate::structure_access) struct Trace {
    sink: Option<Arc<dyn NativeReadTraceSink>>,
    plan_sha256: String,
    next_sequence: u64,
    last_completed: Option<u64>,
    frames: Vec<Frame>,
    selected_recorded: bool,
    priority: ReadPriority,
    hashed_output: Option<HashedOutput>,
    _reservation: Option<source_kernel::resource_budget::ResourcePermit>,
}

#[derive(Clone, Copy)]
pub(in crate::structure_access) struct TraceControl<'a> {
    pub cancel: &'a AtomicBool,
    pub deadline: Option<u64>,
}

impl Trace {
    pub(in crate::structure_access) fn enabled(&self) -> bool {
        self.sink.is_some()
    }

    pub(super) fn has_native_branch(&self, view_id: &str) -> bool {
        self.frames
            .last()
            .and_then(|frame| frame.branch.as_ref())
            .is_some_and(|branch| branch.view_id == view_id)
    }

    pub(in crate::structure_access) fn new(priority: ReadPriority) -> Self {
        Self {
            sink: None,
            plan_sha256: String::new(),
            next_sequence: 0,
            last_completed: None,
            frames: vec![],
            selected_recorded: false,
            priority,
            hashed_output: None,
            _reservation: None,
        }
    }

    pub(in crate::structure_access) fn bind(
        &mut self,
        sink: Arc<dyn NativeReadTraceSink>,
        scope: &SourceReadScope,
        size: u64,
        selected: &ReadOperationPlan,
    ) -> io::Result<bool> {
        let binding = sink.binding();
        binding.validate().map_err(io::Error::other)?;
        scope.validate_full()?;
        if self.sink.is_some()
            || self.next_sequence != 0
            || binding.source_revision != *scope.source()
            || binding.dependency_revisions != scope.dependencies()
            || binding.scope_fingerprint != scope.fingerprint()
            || binding.generation_identity != scope.generation_identity()
            || binding.ranges.target_size() != size
            || binding.selected_plan
                != crate::structure_access::read_operations::selected::reference(selected)
                    .map_err(io::Error::other)?
        {
            return Err(invalid(
                "native read trace binding differs from its source scope",
            ));
        }
        self._reservation = Some(
            source_kernel::resource_budget::current_pool()
                .acquire(
                    source_kernel::resource_budget::Resources {
                        bytes: 1024 * 1024,
                        metadata: 1024 * 1024,
                        ..Default::default()
                    },
                    None,
                )
                .map_err(source_kernel::resource_budget::ResourceError::into_io)?,
        );
        self.sink = Some(sink);
        Ok(true)
    }

    pub(in crate::structure_access) fn plan(
        &mut self,
        plan: &ReadOperationPlan,
        range: ByteRange,
    ) -> io::Result<()> {
        let Some(sink) = &self.sink else {
            return Ok(());
        };
        if !self.frames.is_empty()
            || !sink.binding().ranges.ranges().iter().any(|requested| {
                requested.start() <= range.start() && requested.end() >= range.end()
            })
        {
            return Err(invalid(
                "native trace page exceeds the verification request",
            ));
        }
        if sink.binding().selected_plan.root_operation_id != plan.root_operation_id {
            return Err(invalid("native trace selected plan changed"));
        }
        self.plan_sha256 = sink.binding().selected_plan.sha256.clone();
        if !self.selected_recorded {
            sink.plan(&self.plan_sha256, plan)?;
            self.selected_recorded = true;
        }
        Ok(())
    }

    pub(super) fn expansion(
        &mut self,
        expansion: &NativeReadPlanExpansion,
        plan: &ReadOperationPlan,
    ) -> io::Result<()> {
        let Some(sink) = &self.sink else {
            return Ok(());
        };
        if !self.selected_recorded || expansion.selected != sink.binding().selected_plan {
            return Err(invalid("native page has no matching selected plan"));
        }
        let sha256 = canonical_identity_digest("native-executed-read-plan-v1", plan)
            .map_err(io::Error::other)?;
        sink.expanded_plan(expansion, &sha256, plan)?;
        self.plan_sha256 = sha256;
        Ok(())
    }

    pub(in crate::structure_access) fn begin(
        &mut self,
        operation: &str,
        range: ByteRange,
        role: &str,
        branch: Option<NativeBranch>,
        kind: NativeReadTraceKind,
        backing: Option<&BackingVersionRef>,
    ) -> io::Result<Option<NativeReadTraceAttempt>> {
        if self.sink.is_none() {
            return Ok(None);
        }
        if backing.is_some_and(|backing| {
            !self
                .sink
                .as_ref()
                .expect("bound native trace")
                .binding()
                .dependency_revisions
                .contains(&backing.capture.source)
        }) {
            return Err(invalid(
                "native trace backing is outside the bound source dependencies",
            ));
        }
        if self.frames.len() >= 513 || self.plan_sha256.is_empty() {
            return Err(invalid("native trace evaluation depth exceeds its bound"));
        }
        let previous = self.frames.last();
        let parent_sequence = previous.map(|frame| frame.sequence);
        let branch = branch.or_else(|| previous.and_then(|frame| frame.branch.clone()));
        let metadata = role == "metadata" || previous.is_some_and(|frame| frame.metadata);
        let sequence = self.next_sequence;
        self.next_sequence = sequence
            .checked_add(1)
            .ok_or_else(|| invalid("native trace sequence overflows"))?;
        let leaf_role = if metadata {
            "metadata"
        } else {
            branch.as_ref().map_or(role, |branch| branch.role.as_str())
        };
        let attempt = NativeReadTraceAttempt {
            plan_sha256: self.plan_sha256.clone(),
            sequence,
            parent_sequence,
            operation_id: operation.into(),
            range,
            role: if backing.is_some() { leaf_role } else { role }.into(),
            slot: branch.as_ref().and_then(|branch| branch.slot),
            algorithm: branch.as_ref().and_then(|branch| branch.algorithm.clone()),
            backing: backing.cloned(),
            kind,
            native_reads: None,
        };
        self.frames.push(Frame {
            sequence,
            branch,
            metadata,
            selection: None,
        });
        Ok(Some(attempt))
    }

    pub(in crate::structure_access) fn finish(
        &mut self,
        attempt: Option<NativeReadTraceAttempt>,
        result: &io::Result<Arc<Vec<u8>>>,
        bytes_read: u64,
        cached_from: Option<u64>,
        control: TraceControl<'_>,
    ) -> io::Result<Option<u64>> {
        self.finish_record(
            attempt,
            TraceOutput {
                bytes: result.as_ref().map(|bytes| bytes.as_slice()),
                buffer: result.as_ref().ok(),
            },
            bytes_read,
            cached_from,
            None,
            control,
        )
    }

    pub(in crate::structure_access) fn finish_bytes_with_service(
        &mut self,
        attempt: Option<NativeReadTraceAttempt>,
        result: Result<&[u8], &io::Error>,
        bytes_read: u64,
        cached_from: Option<u64>,
        service: Option<&NativeReadService>,
        control: TraceControl<'_>,
    ) -> io::Result<Option<u64>> {
        self.finish_record(
            attempt,
            TraceOutput {
                bytes: result,
                buffer: None,
            },
            bytes_read,
            cached_from,
            service,
            control,
        )
    }

    fn finish_record(
        &mut self,
        attempt: Option<NativeReadTraceAttempt>,
        output: TraceOutput<'_>,
        bytes_read: u64,
        cached_from: Option<u64>,
        service: Option<&NativeReadService>,
        control: TraceControl<'_>,
    ) -> io::Result<Option<u64>> {
        let Some(attempt) = attempt else {
            return Ok(None);
        };
        let frame = self
            .frames
            .pop()
            .ok_or_else(|| invalid("native trace frame is missing"))?;
        if frame.sequence != attempt.sequence {
            return Err(invalid(
                "native trace completion differs from its active operation",
            ));
        }
        let sequence = attempt.sequence;
        let result = output.bytes;
        let cached = self.hashed_output.as_ref().filter(|previous| {
            output
                .buffer
                .is_some_and(|bytes| std::ptr::eq(previous.buffer.as_ptr(), Arc::as_ptr(bytes)))
        });
        let digest = result.as_ref().ok().map(|bytes| match cached {
            Some(previous) => {
                evidence_core::reader::check_read_control(control.cancel, control.deadline)?;
                Ok(previous.sha256.clone())
            }
            None => self.digest(bytes, control),
        });
        let outcome = match (result, digest.as_ref()) {
            (Ok(_), Some(Ok(digest))) => Ok(NativeReadTraceSuccess {
                bytes_read,
                output_sha256: digest.clone(),
                cached_from,
                service: service.cloned(),
                selection: frame.selection,
            }),
            (Err(error), _) | (Ok(_), Some(Err(error))) => Err(NativeReadTraceFailure {
                bytes_read,
                error,
                service,
            }),
            (Ok(_), None) => unreachable!("successful trace output has a digest attempt"),
        };
        self.sink
            .as_ref()
            .ok_or_else(|| invalid("native trace sink is missing"))?
            .complete(attempt, outcome)?;
        self.hashed_output = output
            .buffer
            .zip(digest.transpose()?)
            .map(|(buffer, sha256)| HashedOutput {
                // A weak reference prevents mutation in place without retaining the bytes.
                buffer: Arc::downgrade(buffer),
                sha256,
            });
        self.last_completed = result.is_ok().then_some(sequence);
        Ok(Some(sequence))
    }

    fn digest(&self, bytes: &[u8], control: TraceControl<'_>) -> io::Result<String> {
        use sha2::{Digest, Sha256};
        let _cpu = source_kernel::source_runtime::work_admission::global_admission().acquire(
            self.priority,
            control.cancel,
            control.deadline,
        )?;
        Ok(hex::encode(Sha256::digest(bytes)))
    }

    pub(super) fn reuse_page(
        &mut self,
        operation: &str,
        producer: u64,
        start: u64,
        bytes: &[u8],
        control: TraceControl<'_>,
    ) -> io::Result<()> {
        let range = ByteRange::new(start, bytes.len() as u64).map_err(io::Error::other)?;
        let attempt = self.begin(
            operation,
            range,
            "page-cache",
            None,
            NativeReadTraceKind::CacheReuse,
            None,
        )?;
        self.finish_bytes_with_service(attempt, Ok(bytes), 0, Some(producer), None, control)?;
        Ok(())
    }
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

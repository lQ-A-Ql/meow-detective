use std::{
    path::PathBuf,
    sync::{atomic::AtomicBool, Arc, Mutex, MutexGuard},
};

use domain::structure::{
    NativeReadPlanExpansion, NativeReadTraceAttempt, NativeReadTraceBinding, NativeReadTraceRef,
    NativeReadTraceSuccess, ReadOperationPlan, StructureResourcePolicy,
};
use evidence_core::reader::{
    NativeReadTraceFactory as TraceFactoryPort, NativeReadTraceFailure, NativeReadTraceSession,
    NativeReadTraceSink,
};

use source_kernel::resources::current_pool;
use source_kernel::resources::ResourcePermit;
use source_kernel::resources::Resources;

use super::{
    records::{NativeTraceOutcome, NativeTraceRecord},
    storage, NativeTraceError, Result,
};

mod page;
mod state;
use state::WriterState;

#[derive(Clone)]
pub(crate) struct NativeTraceConfiguration {
    pub root: PathBuf,
    pub policy: StructureResourcePolicy,
}

pub struct NativeTraceFactory {
    configuration: NativeTraceConfiguration,
}

impl NativeTraceFactory {
    pub fn new(root: &std::path::Path, policy: &StructureResourcePolicy) -> Result<Self> {
        policy.validate().map_err(|_| NativeTraceError::Binding)?;
        Ok(Self {
            configuration: NativeTraceConfiguration {
                root: root.into(),
                policy: policy.clone(),
            },
        })
    }
}

impl TraceFactoryPort for NativeTraceFactory {
    fn begin(
        &self,
        binding: NativeReadTraceBinding,
        cancel: &AtomicBool,
    ) -> std::io::Result<Arc<dyn NativeReadTraceSession>> {
        NativeTraceWriter::new(self.configuration.clone(), binding, cancel)
            .map(|writer| Arc::new(writer) as Arc<dyn NativeReadTraceSession>)
            .map_err(NativeTraceError::into_io)
    }
}

pub(crate) struct NativeTraceWriter {
    binding: NativeReadTraceBinding,
    configuration: NativeTraceConfiguration,
    storage_identity: String,
    trace_id: String,
    state: Mutex<WriterState>,
    _reservation: ResourcePermit,
}

impl NativeReadTraceSession for NativeTraceWriter {
    fn finish(&self, output_sha256: &str) -> std::io::Result<NativeReadTraceRef> {
        NativeTraceWriter::finish(self, output_sha256).map_err(NativeTraceError::into_io)
    }
}

impl NativeTraceWriter {
    pub(crate) fn new(
        configuration: NativeTraceConfiguration,
        binding: NativeReadTraceBinding,
        cancel: &AtomicBool,
    ) -> Result<Self> {
        binding.validate()?;
        configuration
            .policy
            .validate()
            .map_err(|_| NativeTraceError::Binding)?;
        let bytes = configuration
            .policy
            .page_bytes
            .checked_mul(3)
            .ok_or(NativeTraceError::Binding)?;
        let reservation = current_pool().try_acquire(
            Resources {
                bytes,
                metadata: bytes,
                ..Default::default()
            },
            Some(cancel),
        )?;
        let storage_identity =
            storage::store_identity(&binding.source_revision, &binding.generation_identity)?;
        let trace_id = uuid::Uuid::new_v4().to_string();
        let state = WriterState::new(&binding, &trace_id)?;
        Ok(Self {
            binding,
            configuration,
            storage_identity,
            trace_id,
            state: Mutex::new(state),
            _reservation: reservation,
        })
    }

    pub(crate) fn finish(&self, output_sha256: &str) -> Result<NativeReadTraceRef> {
        let mut state = self.lock()?;
        state.finish(self, output_sha256)
    }

    fn lock(&self) -> Result<MutexGuard<'_, WriterState>> {
        self.state.lock().map_err(|_| NativeTraceError::Lock)
    }
}

impl NativeReadTraceSink for NativeTraceWriter {
    fn binding(&self) -> &NativeReadTraceBinding {
        &self.binding
    }

    fn plan(&self, sha256: &str, plan: &ReadOperationPlan) -> std::io::Result<()> {
        self.lock()
            .and_then(|mut state| state.record_plan(self, sha256, plan, None))
            .map_err(NativeTraceError::into_io)
    }

    fn expanded_plan(
        &self,
        expansion: &NativeReadPlanExpansion,
        sha256: &str,
        plan: &ReadOperationPlan,
    ) -> std::io::Result<()> {
        self.lock()
            .and_then(|mut state| state.record_plan(self, sha256, plan, Some(expansion)))
            .map_err(NativeTraceError::into_io)
    }

    fn complete(
        &self,
        attempt: NativeReadTraceAttempt,
        outcome: std::result::Result<NativeReadTraceSuccess, NativeReadTraceFailure<'_>>,
    ) -> std::io::Result<()> {
        let outcome = match outcome {
            Ok(result) => NativeTraceOutcome::Succeeded { result },
            Err(failure) => NativeTraceOutcome::Failed {
                bytes_read: failure.bytes_read,
                error_kind: format!("{:?}", failure.error.kind()),
                os_code: failure.error.raw_os_error(),
                service: failure.service.cloned(),
            },
        };
        self.lock()
            .and_then(|mut state| {
                state.record(
                    self,
                    NativeTraceRecord {
                        attempt,
                        outcome,
                        plan_record_sha256: String::new(),
                    },
                )
            })
            .map_err(NativeTraceError::into_io)
    }
}

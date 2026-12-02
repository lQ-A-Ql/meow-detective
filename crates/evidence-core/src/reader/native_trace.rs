use std::io;
use std::sync::{atomic::AtomicBool, Arc};

use domain::structure::{
    NativeReadPlanExpansion, NativeReadService, NativeReadTraceAttempt, NativeReadTraceBinding,
    NativeReadTraceRef, NativeReadTraceSuccess, ReadOperationPlan,
};

pub struct NativeReadTraceFailure<'a> {
    pub bytes_read: u64,
    pub error: &'a io::Error,
    pub service: Option<&'a NativeReadService>,
}

/// A synchronous observer of the operations used by this evidence reader.
pub trait NativeReadTraceSink: Send + Sync {
    fn binding(&self) -> &NativeReadTraceBinding;

    fn plan(&self, sha256: &str, plan: &ReadOperationPlan) -> io::Result<()>;

    fn expanded_plan(
        &self,
        expansion: &NativeReadPlanExpansion,
        sha256: &str,
        plan: &ReadOperationPlan,
    ) -> io::Result<()>;

    fn complete(
        &self,
        attempt: NativeReadTraceAttempt,
        outcome: Result<NativeReadTraceSuccess, NativeReadTraceFailure<'_>>,
    ) -> io::Result<()>;
}

pub trait NativeReadTraceSession: NativeReadTraceSink {
    fn finish(&self, output_sha256: &str) -> io::Result<NativeReadTraceRef>;
}

pub trait NativeReadTraceFactory: Send + Sync {
    fn begin(
        &self,
        binding: NativeReadTraceBinding,
        cancel: &AtomicBool,
    ) -> io::Result<Arc<dyn NativeReadTraceSession>>;
}

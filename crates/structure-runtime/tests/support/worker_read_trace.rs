use std::{
    io,
    path::Path,
    sync::{atomic::AtomicBool, Arc},
    time::Duration,
};

use crossbeam_channel::{bounded, Receiver, Sender};
use domain::structure::{
    NativeReadPlanExpansion, NativeReadServiceKind, NativeReadTraceAttempt, NativeReadTraceBinding,
    NativeReadTraceKind, NativeReadTraceRef, NativeReadTraceSuccess, ReadOperationPlan,
    StructureResourcePolicy,
};
use evidence_core::reader::{
    NativeReadTraceFactory, NativeReadTraceFailure, NativeReadTraceSession, NativeReadTraceSink,
};

use crate::structure_runtime::native_read_trace::NativeTraceFactory;

pub struct CompletedRead {
    pub thread_name: String,
    pub bytes_read: u64,
    pub stored_bytes: u64,
}

pub fn pause_after_leaf_read(
    root: &Path,
    policy: &StructureResourcePolicy,
) -> (
    Arc<dyn NativeReadTraceFactory>,
    Receiver<CompletedRead>,
    Sender<()>,
) {
    let (started, observed) = bounded(1);
    let (resume, released) = bounded(1);
    (
        Arc::new(ObservedFactory {
            inner: NativeTraceFactory::new(root, policy).unwrap(),
            started,
            released,
        }),
        observed,
        resume,
    )
}

struct ObservedFactory {
    inner: NativeTraceFactory,
    started: Sender<CompletedRead>,
    released: Receiver<()>,
}

impl NativeReadTraceFactory for ObservedFactory {
    fn begin(
        &self,
        binding: NativeReadTraceBinding,
        cancel: &AtomicBool,
    ) -> io::Result<Arc<dyn NativeReadTraceSession>> {
        Ok(Arc::new(ObservedSession {
            inner: self.inner.begin(binding, cancel)?,
            started: self.started.clone(),
            released: self.released.clone(),
        }))
    }
}

struct ObservedSession {
    inner: Arc<dyn NativeReadTraceSession>,
    started: Sender<CompletedRead>,
    released: Receiver<()>,
}

impl NativeReadTraceSink for ObservedSession {
    fn binding(&self) -> &NativeReadTraceBinding {
        self.inner.binding()
    }

    fn plan(&self, sha256: &str, plan: &ReadOperationPlan) -> io::Result<()> {
        self.inner.plan(sha256, plan)
    }

    fn expanded_plan(
        &self,
        expansion: &NativeReadPlanExpansion,
        sha256: &str,
        plan: &ReadOperationPlan,
    ) -> io::Result<()> {
        self.inner.expanded_plan(expansion, sha256, plan)
    }

    fn complete(
        &self,
        attempt: NativeReadTraceAttempt,
        outcome: Result<NativeReadTraceSuccess, NativeReadTraceFailure<'_>>,
    ) -> io::Result<()> {
        let observed = outcome.as_ref().ok().and_then(|result| {
            result.service.as_ref().and_then(|service| {
                (attempt.kind == NativeReadTraceKind::Leaf
                    && service.kind == NativeReadServiceKind::Loaded)
                    .then(|| CompletedRead {
                        thread_name: std::thread::current().name().unwrap().into(),
                        bytes_read: result.bytes_read,
                        stored_bytes: service.stored_bytes,
                    })
            })
        });
        self.inner.complete(attempt, outcome)?;
        if let Some(observed) = observed {
            self.started.send(observed).map_err(io::Error::other)?;
            self.released
                .recv_timeout(Duration::from_secs(20))
                .map_err(io::Error::other)?;
        }
        Ok(())
    }
}

impl NativeReadTraceSession for ObservedSession {
    fn finish(&self, output_sha256: &str) -> io::Result<NativeReadTraceRef> {
        self.inner.finish(output_sha256)
    }
}

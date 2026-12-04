mod reader;
mod source_scope;

use std::{
    collections::BTreeMap,
    sync::{atomic::AtomicBool, Arc, Mutex},
};

use domain::structure::{ByteRange, StructureResourcePolicy};
use evidence_core::reader::ReaderAllocationScope;
use source_kernel::{
    resource_budget::{
        global_pool, ResourceError, ResourcePool, ResourceScope, Resources, Workspace,
    },
    source_runtime::{
        leaf_admission::{global_leaf_admission, LeafAdmissionError, LeafIoPermit},
        leaf_schedule::{HostIoDomainId, LeafConsumer, LeafReadKey},
    },
};

#[derive(Debug, thiserror::Error)]
pub enum RunResourceError {
    #[error("structure run resource policy is invalid")]
    InvalidPolicy,
    #[error(transparent)]
    Admission(#[from] ResourceError),
}

/// The existing pool hierarchy owns run accounting and every outstanding permit.
pub struct RunResources {
    workspace: Workspace,
    page_bytes: u64,
    deadline_unix_ms: Option<u64>,
    source_scopes: Mutex<
        BTreeMap<(String, String, u64), source_kernel::source_runtime::read_scope::SourceReadScope>,
    >,
    analysis_scopes: Mutex<
        BTreeMap<(String, String, u64), source_kernel::source_runtime::read_scope::SourceReadScope>,
    >,
}

impl RunResources {
    pub fn new(policy: &StructureResourcePolicy) -> Result<Self, RunResourceError> {
        policy
            .validate()
            .map_err(|_| RunResourceError::InvalidPolicy)?;
        Ok(Self {
            workspace: global_pool().bounded_scope(
                Resources {
                    bytes: policy.bytes,
                    metadata: policy.bytes,
                    readers: u64::from(policy.readers),
                    handles: u64::from(policy.handles),
                    workers: u64::from(policy.cpu),
                    cpu: u64::from(policy.cpu),
                    catalogs: u64::from(policy.active_work_items),
                    io_domains: u64::from(policy.io_domains),
                },
                policy.deadline_unix_ms,
            )?,
            page_bytes: policy.page_bytes,
            deadline_unix_ms: policy.deadline_unix_ms,
            source_scopes: Mutex::default(),
            analysis_scopes: Mutex::default(),
        })
    }

    pub fn pool(&self) -> ResourcePool {
        self.workspace.pool()
    }

    pub fn enter(&self) -> ResourceScope {
        self.pool().enter()
    }

    pub fn reader_scope(&self, cancel: &Arc<AtomicBool>) -> Arc<dyn ReaderAllocationScope> {
        Arc::new(reader::RunReaderScope {
            pool: self.pool(),
            cancel: Arc::clone(cancel),
        })
    }

    /// The coordinator retains the output page floor through the completion message.
    /// CPU and readers are acquired by their actual inner operations.
    pub fn try_activity(&self, cancel: &AtomicBool) -> Result<Workspace, ResourceError> {
        self.pool().try_workspace(
            Resources {
                bytes: self.page_bytes,
                ..Default::default()
            },
            cancel,
        )
    }

    /// Uses the existing shared host-domain scheduler and the same hierarchical pool.
    pub fn acquire_leaf<'cancel>(
        &self,
        key: LeafReadKey,
        range: ByteRange,
        consumer: LeafConsumer,
        domain: HostIoDomainId,
        resources: Resources,
        cancel: &'cancel AtomicBool,
    ) -> Result<LeafIoPermit<'cancel>, LeafAdmissionError> {
        let _scope = self.enter();
        global_leaf_admission().acquire(
            key,
            range,
            consumer,
            domain,
            cancel,
            self.deadline_unix_ms,
            resources,
            || Ok(()),
        )
    }
}

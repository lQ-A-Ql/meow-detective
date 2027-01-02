mod reader;
mod source_scope;

use std::{
    collections::BTreeMap,
    sync::{atomic::AtomicBool, Arc, Mutex},
};

use domain::structure::StructureResourcePolicy;
use evidence_core::reader::ReaderAllocationScope;
use source_kernel::resources::global_pool;
use source_kernel::resources::ResourceError;
use source_kernel::resources::ResourcePermit;
use source_kernel::resources::ResourcePool;
use source_kernel::resources::ResourceScope;
use source_kernel::resources::Resources;
use source_kernel::resources::Workspace;

#[derive(Debug, thiserror::Error)]
pub enum RunResourceError {
    #[error("structure run resource policy is invalid")]
    InvalidPolicy,
    #[error("{0}")]
    Admission(#[from] ResourceError),
}

/// The existing pool hierarchy owns run accounting and every outstanding permit.
pub struct RunResources {
    pub(super) timeline_digests: crate::native_processing_service::TimelineDigests,
    workspace: Workspace,
    page_bytes: u64,
    source_scopes:
        Mutex<BTreeMap<(String, String, u64), source_kernel::source_runtime::SourceReadScope>>,
    analysis_scopes:
        Mutex<BTreeMap<(String, String, u64), source_kernel::source_runtime::SourceReadScope>>,
}

impl RunResources {
    pub fn new(policy: &StructureResourcePolicy) -> Result<Self, RunResourceError> {
        Self::with_pool(global_pool(), policy)
    }

    pub fn with_pool(
        root_pool: &ResourcePool,
        policy: &StructureResourcePolicy,
    ) -> Result<Self, RunResourceError> {
        policy
            .validate()
            .map_err(|_| RunResourceError::InvalidPolicy)?;
        source_kernel::resources::ensure_storage_reclaimers_registered();
        Ok(Self {
            timeline_digests: Default::default(),
            workspace: root_pool.bounded_scope(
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

    pub(super) fn projection_memory(
        &self,
        cancel: &AtomicBool,
    ) -> Result<Option<ResourcePermit>, ResourceError> {
        if cancel.load(std::sync::atomic::Ordering::Acquire) {
            return Ok(None);
        }
        self.pool()
            .try_acquire(
                Resources {
                    bytes: self.page_bytes,
                    ..Default::default()
                },
                None,
            )
            .map(Some)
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
        self.try_activity_with_floor(Resources::default(), cancel)
    }

    pub fn try_activity_with_floor(
        &self,
        mut floor: Resources,
        cancel: &AtomicBool,
    ) -> Result<Workspace, ResourceError> {
        // Inner operations consume this reservation through the same workspace.
        floor.bytes = floor.bytes.saturating_add(self.page_bytes);
        self.pool().try_workspace(floor, cancel)
    }

    /// A live run retains a projection page across every dispatch. Waiting for
    /// other workers cannot release it, even when the worker queue is empty.
    pub(super) fn check_projection_capacity(
        &self,
        mut floor: Resources,
    ) -> Result<(), ResourceError> {
        floor.bytes = floor.bytes.saturating_add(self.page_bytes);
        match floor.limit_violation(self.pool().static_limits()) {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
}

use source_kernel::resources::{
    ResourceError, ResourceKind, ResourcePermit, ResourcePool, Resources,
};
use std::sync::{Arc, Mutex};

const SEQUENCE_BYTES: u64 = 1024;

#[derive(Debug, thiserror::Error)]
pub(in crate::analysis_service::extraction) enum PayloadAdmissionError {
    #[error(transparent)]
    Resource(#[from] ResourceError),
    #[error("analysis payload fits alone, but the current parallel window is full")]
    WindowFull,
}

impl PayloadAdmissionError {
    pub(in crate::analysis_service::extraction) fn into_io(self) -> std::io::Error {
        match self {
            Self::Resource(error) => error.into_io(),
            Self::WindowFull => std::io::Error::other(self),
        }
    }
}

pub(super) struct PayloadBudget {
    pool: ResourcePool,
    current: Mutex<usize>,
    limit: usize,
}

impl PayloadBudget {
    pub(super) fn new(pool: ResourcePool, limit: usize) -> Arc<Self> {
        Arc::new(Self {
            pool,
            current: Mutex::new(0),
            limit: limit.max(1),
        })
    }

    pub(super) fn current(&self) -> usize {
        *self.current.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub(super) fn root_can_stage(&self, estimated_bytes: usize) -> bool {
        self.pool.available().bytes >= (estimated_bytes as u64).saturating_add(SEQUENCE_BYTES)
    }

    pub(super) fn acquire(
        self: &Arc<Self>,
        bytes: usize,
    ) -> Result<PayloadLease, PayloadAdmissionError> {
        let mut lease = PayloadLease {
            budget: self.clone(),
            permits: Vec::new(),
            bytes: 0,
        };
        lease.grow(bytes)?;
        // Sequence credit bounds channel/reorder bookkeeping separately from
        // payload bytes. Its finite envelope is also charged to the same root.
        lease.permits.push(self.pool.try_acquire(
            Resources {
                bytes: SEQUENCE_BYTES,
                ..Resources::default()
            },
            None,
        )?);
        Ok(lease)
    }
}

/// Covers only scheduler-owned allocations, not reader/cache/Fjall buffers.
/// A single reservation transfers through prepared/running/channel/pending/apply.
/// Retaining a larger input reservation for a smaller summary is conservative,
/// but never double charges the same input at the result edge.
pub(in crate::analysis_service::extraction) struct PayloadLease {
    budget: Arc<PayloadBudget>,
    permits: Vec<ResourcePermit>,
    pub(super) bytes: usize,
}

impl PayloadLease {
    /// A prepared allocation must never wait for permanent capacity while it
    /// holds another allocation. Unexpected growth fails visibly instead.
    pub(super) fn grow(&mut self, bytes: usize) -> Result<(), PayloadAdmissionError> {
        if bytes <= self.bytes {
            return Ok(());
        }
        if bytes > self.budget.limit {
            return Err(ResourceError::Limit {
                resource: ResourceKind::Bytes,
                required: bytes as u64,
                limit: self.budget.limit as u64,
            }
            .into());
        }
        let delta = bytes - self.bytes;
        let mut current = self
            .budget
            .current
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let required = current.saturating_add(delta);
        if required > self.budget.limit {
            return Err(PayloadAdmissionError::WindowFull);
        }
        self.permits.push(self.budget.pool.try_acquire(
            Resources {
                bytes: delta as u64,
                ..Resources::default()
            },
            None,
        )?);
        *current = required;
        self.bytes = bytes;
        Ok(())
    }
}

impl Drop for PayloadLease {
    fn drop(&mut self) {
        let mut current = self
            .budget
            .current
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        *current -= self.bytes;
    }
}

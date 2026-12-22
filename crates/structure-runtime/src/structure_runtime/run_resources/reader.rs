use std::{
    io,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

use evidence_core::reader::{ReaderAllocationScope, ReaderResourceHold};
use source_kernel::resources::ResourceError;
use source_kernel::resources::ResourcePool;
use source_kernel::resources::Resources;

pub(super) struct RunReaderScope {
    pub pool: ResourcePool,
    pub cancel: Arc<AtomicBool>,
}

impl RunReaderScope {
    fn acquire_resources(&self, resources: Resources) -> io::Result<Arc<dyn ReaderResourceHold>> {
        if !self.active() {
            return Err(ResourceError::Cancelled.into_io());
        }
        self.pool
            .try_acquire(resources, None)
            .map(|permit| Arc::new(permit) as Arc<dyn ReaderResourceHold>)
            .map_err(|error| {
                if matches!(error, ResourceError::Busy) && !self.active() {
                    ResourceError::Cancelled.into_io()
                } else {
                    error.into_io()
                }
            })
    }
}

impl ReaderAllocationScope for RunReaderScope {
    fn active(&self) -> bool {
        self.pool.active() && !self.cancel.load(Ordering::Acquire)
    }

    fn available_work_bytes(&self) -> u64 {
        self.pool.available().bytes
    }

    fn require_reader_capacity(&self, readers: u64, handles: u64) -> io::Result<()> {
        if !self.active() {
            return Err(ResourceError::Cancelled.into_io());
        }
        source_kernel::source_runtime::WorkspaceAdmission(self.pool.clone())
            .require_reader_capacity(readers, handles)
    }

    fn acquire(&self, bytes: u64, handles: u64) -> io::Result<Arc<dyn ReaderResourceHold>> {
        self.acquire_resources(Resources {
            bytes,
            readers: 1,
            handles,
            ..Default::default()
        })
    }

    fn acquire_window(&self, bytes: u64, handles: u64) -> io::Result<Arc<dyn ReaderResourceHold>> {
        self.acquire_resources(Resources {
            bytes,
            handles,
            ..Default::default()
        })
    }

    fn acquire_work(&self, bytes: u64, workers: u64) -> io::Result<Arc<dyn ReaderResourceHold>> {
        self.acquire_resources(Resources {
            bytes,
            workers,
            ..Default::default()
        })
    }
}

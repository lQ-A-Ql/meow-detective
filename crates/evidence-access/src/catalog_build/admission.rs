use crate::file_service::FilesystemFactory;
use evidence_core::reader::{ReaderAllocationScope, ReaderResourceHold};
use persistence_sqlite::{DbError, DbResult};
use source_kernel::resources::current_pool;
use source_kernel::resources::ResourceError;
use source_kernel::resources::Resources;
use source_kernel::resources::MIB;
use std::{
    io,
    sync::{atomic::AtomicBool, Arc},
};

/// Budget acquired before opening a catalog reader, excluding the reader's own allocations.
pub fn catalog_reader_floor() -> Resources {
    Resources {
        bytes: 16 * MIB,
        workers: 1,
        ..Default::default()
    }
}

pub struct CatalogReaders {
    pub readers: Vec<Box<dyn evidence_core::FileSystemReader + Send>>,
    _permits: Vec<Arc<dyn ReaderResourceHold>>,
}

pub fn prepare_readers(
    factory: &FilesystemFactory,
    requested: usize,
    reader_bytes: u64,
    scope: Option<&dyn ReaderAllocationScope>,
    cancel: &AtomicBool,
) -> DbResult<CatalogReaders> {
    let floor = catalog_reader_floor();
    let per_worker = reader_bytes.checked_add(floor.bytes).ok_or_else(|| {
        ResourceError::Limit {
            resource: domain::structure::ResourceKind::Bytes,
            required: reader_bytes,
            limit: u64::MAX - floor.bytes,
        }
        .into_io()
    })?;
    let capacity = if let Some(scope) = scope {
        scope.available_work_bytes() / per_worker
    } else {
        let available = current_pool().available();
        (available.bytes / per_worker).min(available.workers)
    };
    let count = requested.max(1).min(capacity.max(1) as usize);
    let mut admitted = CatalogReaders {
        readers: Vec::new(),
        _permits: Vec::new(),
    };
    for _ in 0..count {
        if cancel.load(std::sync::atomic::Ordering::Acquire) {
            return Err(ResourceError::Cancelled.into_io().into());
        }
        let open = || -> DbResult<_> {
            let permit = reserve_buffers(floor, scope).inspect_err(|error| {
                log_reader_admission(error, "reader_working_set", floor.bytes, floor.workers);
            })?;
            let reader = factory().inspect_err(|error| {
                log_reader_admission(error, "reader_open", reader_bytes, 0);
            })?;
            Ok((reader, permit))
        };
        match open() {
            Ok((reader, permit)) => {
                admitted.readers.push(reader);
                admitted._permits.push(permit);
            }
            Err(DbError::Io(error))
                if error.kind() == io::ErrorKind::WouldBlock && !admitted.readers.is_empty() =>
            {
                break
            }
            Err(error) => return Err(error),
        }
    }
    tracing::info!(
        requested,
        admitted = admitted.readers.len(),
        reader_bytes,
        "Catalog filesystem readers admitted"
    );
    Ok(admitted)
}

fn log_reader_admission(
    error: &(dyn std::error::Error + 'static),
    purpose: &'static str,
    bytes: u64,
    workers: u64,
) {
    if let Some(resource) = ResourceError::find(error) {
        tracing::debug!(
            purpose,
            bytes,
            workers,
            ?resource,
            "Catalog reader admission failed"
        );
    }
}

fn reserve_buffers(
    resources: Resources,
    scope: Option<&dyn ReaderAllocationScope>,
) -> io::Result<Arc<dyn ReaderResourceHold>> {
    if let Some(scope) = scope {
        return scope.acquire_work(resources.bytes, resources.workers);
    }
    current_pool()
        .try_acquire(resources, None)
        .map(|permit| Arc::new(permit) as Arc<dyn ReaderResourceHold>)
        .map_err(ResourceError::into_io)
}

#[cfg(test)]
#[path = "../../tests/unit/catalog_admission.rs"]
mod tests;

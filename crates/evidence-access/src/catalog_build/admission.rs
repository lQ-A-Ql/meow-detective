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
    let per_worker = reader_bytes.checked_add(16 * MIB).ok_or_else(|| {
        ResourceError::Limit {
            resource: domain::structure::ResourceKind::Bytes,
            required: reader_bytes,
            limit: u64::MAX - 16 * MIB,
        }
        .into_io()
    })?;
    let available = scope.map_or_else(
        || current_pool().available().bytes,
        ReaderAllocationScope::available_work_bytes,
    );
    let capacity = available / per_worker;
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
            let permit = reserve_buffers(16 * MIB, scope)?;
            let reader = factory()?;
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

fn reserve_buffers(
    bytes: u64,
    scope: Option<&dyn ReaderAllocationScope>,
) -> io::Result<Arc<dyn ReaderResourceHold>> {
    if let Some(scope) = scope {
        return scope.acquire_work(bytes, 1);
    }
    let resources = Resources {
        bytes,
        workers: 1,
        ..Default::default()
    };
    current_pool()
        .try_acquire(resources, None)
        .map(|permit| Arc::new(permit) as Arc<dyn ReaderResourceHold>)
        .map_err(ResourceError::into_io)
}

#[cfg(test)]
#[path = "../../tests/unit/catalog_admission.rs"]
mod tests;

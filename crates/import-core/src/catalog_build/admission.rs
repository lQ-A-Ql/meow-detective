use evidence_core::reader::{ReaderAllocationScope, ReaderResourceHold};
use source_kernel::resource_budget::{global_pool, ResourceError, Resources, MIB};
use std::{
    io,
    sync::{atomic::AtomicBool, Arc},
};

pub(crate) struct CatalogWorkers {
    pub(crate) count: usize,
    _permit: Arc<dyn ReaderResourceHold>,
}

pub(crate) fn reserve_workers(
    requested: usize,
    reader_bytes: u64,
    base_bytes: u64,
    scope: Option<&dyn ReaderAllocationScope>,
    cancel: &AtomicBool,
) -> io::Result<CatalogWorkers> {
    let per_worker = reader_bytes
        .checked_add(16 * MIB)
        .ok_or_else(|| ResourceError::Limit.into_io())?;
    let available = scope.map_or_else(
        || global_pool().available().bytes,
        ReaderAllocationScope::available_work_bytes,
    );
    let capacity = available.saturating_sub(base_bytes) / per_worker;
    let mut count = requested.max(1).min(capacity.max(1) as usize);
    loop {
        if cancel.load(std::sync::atomic::Ordering::Acquire) {
            return Err(ResourceError::Cancelled.into_io());
        }
        let bytes = per_worker
            .checked_mul(count as u64)
            .and_then(|bytes| bytes.checked_add(base_bytes))
            .ok_or_else(|| ResourceError::Limit.into_io())?;
        let permit = if let Some(scope) = scope {
            scope.acquire_work(bytes, count as u64)
        } else {
            global_pool()
                .acquire(
                    Resources {
                        bytes,
                        workers: count as u64,
                        ..Default::default()
                    },
                    (count == 1).then_some(cancel),
                )
                .map(|permit| Arc::new(permit) as Arc<dyn ReaderResourceHold>)
                .map_err(ResourceError::into_io)
        };
        match permit {
            Ok(permit) => {
                return Ok(CatalogWorkers {
                    count,
                    _permit: permit,
                })
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock && count > 1 => {
                count -= 1;
            }
            Err(error) => return Err(error),
        }
    }
}

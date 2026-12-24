use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

use persistence_source::runtime::ReadOnlySourceStorageHandle;
use persistence_sqlite::repositories::PreparedProjectionBatch;
use persistence_sqlite::repositories::VerifiedLineagePage;
use source_kernel::resources::current_pool;
use source_kernel::resources::ResourceError;
use source_kernel::resources::ResourcePermit;
use source_kernel::resources::Resources;

use super::{
    page_storage, projection_pipeline, record_batch::ComputeLanes, LineageManifest,
    LineagePageCursor, LineagePublicationError, LineagePublicationResult,
};

pub(super) struct ReadyPage {
    pub page: VerifiedLineagePage,
    pub first_batch: Option<PreparedProjectionBatch>,
    pub permit: ResourcePermit,
}

pub(super) struct PagePrefetch {
    cursor: LineagePageCursor,
    cancel: Arc<AtomicBool>,
    worker: Option<std::thread::JoinHandle<LineagePublicationResult<ReadyPage>>>,
}

impl PagePrefetch {
    pub fn start(
        store: &ReadOnlySourceStorageHandle,
        manifest: &LineageManifest,
        binding_key: &str,
        cursor: &LineagePageCursor,
        prepare_first_batch: bool,
        cancel: &AtomicBool,
        deadline_unix_ms: Option<u64>,
    ) -> LineagePublicationResult<Option<Self>> {
        if cancel.load(Ordering::Acquire) {
            return Ok(None);
        }
        let pool = current_pool();
        let permit = match pool.try_acquire(
            Resources {
                bytes: manifest
                    .page_bytes
                    .checked_mul(2)
                    .ok_or(LineagePublicationError::Binding)?,
                ..Default::default()
            },
            Some(cancel),
        ) {
            Ok(permit) => permit,
            Err(ResourceError::Busy) => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let execution = match pool.try_acquire(
            Resources {
                cpu: 1,
                workers: 1,
                ..Default::default()
            },
            Some(cancel),
        ) {
            Ok(permit) => permit,
            Err(ResourceError::Busy) => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let store = store.clone();
        let manifest = manifest.clone();
        let binding_key = binding_key.to_owned();
        let expected = cursor.clone();
        let worker_cancel = Arc::new(AtomicBool::new(false));
        let thread_cancel = Arc::clone(&worker_cancel);
        let worker = std::thread::Builder::new()
            .name("lineage-page-read".into())
            .spawn(move || {
                let _scope = pool.enter();
                let _execution = execution;
                let lanes = ComputeLanes::extend_existing(manifest.page_rows as usize, 0)?;
                let page = page_storage::read_page_with_lanes(
                    &store,
                    &manifest,
                    &binding_key,
                    &expected,
                    lanes.lanes(),
                )?;
                let first_batch = if prepare_first_batch && !thread_cancel.load(Ordering::Acquire) {
                    projection_pipeline::prepare_prefetched_first_batch(
                        &page,
                        &manifest,
                        &lanes,
                        &thread_cancel,
                        deadline_unix_ms,
                    )?
                } else {
                    None
                };
                Ok(ReadyPage {
                    page,
                    first_batch,
                    permit,
                })
            })?;
        Ok(Some(Self {
            cursor: cursor.clone(),
            cancel: worker_cancel,
            worker: Some(worker),
        }))
    }

    pub fn is_ready(&self) -> bool {
        self.worker
            .as_ref()
            .expect("pending page worker")
            .is_finished()
    }

    pub fn finish(
        mut self,
        cursor: &LineagePageCursor,
        cancel: &AtomicBool,
    ) -> LineagePublicationResult<ReadyPage> {
        if cursor != &self.cursor {
            self.cancel.store(true, Ordering::Release);
            return Err(LineagePublicationError::Binding);
        }
        if cancel.load(Ordering::Acquire) {
            self.cancel.store(true, Ordering::Release);
            return Err(ResourceError::Cancelled.into());
        }
        self.worker
            .take()
            .ok_or(LineagePublicationError::Binding)?
            .join()
            .map_err(|_| LineagePublicationError::PrefetchPanicked)?
    }
}

impl Drop for PagePrefetch {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/lineage_page_prefetch.rs"]
mod tests;

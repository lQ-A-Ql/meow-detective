use persistence_source::runtime::ReadOnlySourceStorageHandle;
use persistence_sqlite::repositories::evidence_lineage_repo::VerifiedLineagePage;
use source_kernel::resource_budget::{current_pool, ResourceError, ResourcePermit, Resources};

use super::{page_storage, LineageManifest, LineagePageCursor, LineagePublicationResult};

struct ReadyPage {
    page: VerifiedLineagePage,
    _permit: ResourcePermit,
}

pub(super) struct PagePrefetch {
    cursor: LineagePageCursor,
    worker: Option<std::thread::JoinHandle<LineagePublicationResult<ReadyPage>>>,
}

impl PagePrefetch {
    pub fn start(
        store: &ReadOnlySourceStorageHandle,
        manifest: &LineageManifest,
        cursor: &LineagePageCursor,
    ) -> LineagePublicationResult<Option<Self>> {
        let pool = current_pool();
        let permit = match pool.acquire(
            Resources {
                bytes: manifest
                    .page_bytes
                    .checked_mul(2)
                    .ok_or(super::LineagePublicationError::Binding)?,
                ..Default::default()
            },
            None,
        ) {
            Ok(permit) => permit,
            Err(ResourceError::Busy) => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let execution = match pool.acquire(
            Resources {
                cpu: 1,
                workers: 1,
                ..Default::default()
            },
            None,
        ) {
            Ok(permit) => permit,
            Err(ResourceError::Busy) => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let store = store.clone();
        let manifest = manifest.clone();
        let expected = cursor.clone();
        let worker = std::thread::Builder::new()
            .name("lineage-page-read".into())
            .spawn(move || {
                let _scope = pool.enter();
                let _execution = execution;
                Ok(ReadyPage {
                    page: page_storage::read_page(&store, &manifest, &expected)?,
                    _permit: permit,
                })
            })?;
        Ok(Some(Self {
            cursor: cursor.clone(),
            worker: Some(worker),
        }))
    }

    pub fn finish(
        mut self,
        cursor: &LineagePageCursor,
    ) -> LineagePublicationResult<VerifiedLineagePage> {
        if cursor != &self.cursor {
            return Err(super::LineagePublicationError::Binding);
        }
        let ready = self
            .worker
            .take()
            .expect("pending page worker")
            .join()
            .expect("lineage page worker panicked")?;
        Ok(ready.page)
    }
}

impl Drop for PagePrefetch {
    fn drop(&mut self) {
        if let Some(worker) = self.worker.take() {
            let _completed = worker.join().expect("lineage page worker panicked");
        }
    }
}

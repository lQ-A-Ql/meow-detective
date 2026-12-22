use super::SearchCache;
use crate::search_service::SearchError;
use source_kernel::resources::{PressureReclaimer, ResourcePool, Resources};
use std::sync::Arc;

fn process_pool(bytes: u64) -> ResourcePool {
    ResourcePool::new(Resources {
        bytes,
        readers: 1024,
        ..Default::default()
    })
}

impl SearchCache {
    fn counts(&self) -> Result<(usize, usize, u64), SearchError> {
        let state = self.state.lock().map_err(super::lock_error)?;
        Ok((
            state.indexes.len(),
            state.queries.len(),
            self.resources.snapshot().0.readers,
        ))
    }
}

#[test]
fn search_cache_permits_remain_reserved_until_borrowers_release_them() {
    let root = process_pool(1024);
    let cache = SearchCache::with_process_pool(root.clone());
    let permits = (0..256)
        .map(|_| cache.reserve(0).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(cache.counts().unwrap(), (0, 0, 256));
    assert_eq!(root.snapshot().0.readers, 256);
    assert!(matches!(cache.reserve(0), Err(SearchError::Resources(_))));
    drop(permits);
    assert_eq!(cache.counts().unwrap(), (0, 0, 0));
    assert_eq!(root.snapshot().0, Resources::default());
}

#[test]
fn search_cache_estimated_bytes_reject_pressure_before_reader_admission() {
    let cache = SearchCache::with_process_pool(process_pool(1024 * 1024 * 1024));
    let permit = cache.reserve(512 * 1024 * 1024).unwrap();
    assert!(matches!(cache.reserve(1), Err(SearchError::Resources(_))));
    drop(permit);
    assert!(cache.reserve(1).is_ok());
    assert!(matches!(
        cache.reserve(512 * 1024 * 1024 + 1),
        Err(SearchError::Resources(_))
    ));
}

#[test]
fn failed_process_admission_rolls_back_local_cache_permit() {
    let root = process_pool(1024);
    let cache = SearchCache::with_process_pool(root.clone());
    let blocker = root
        .try_acquire(
            Resources {
                bytes: 1024,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    assert!(matches!(cache.reserve(1), Err(SearchError::Resources(_))));
    assert_eq!(cache.resources.snapshot().0, Resources::default());
    drop(blocker);
    let permit = cache.reserve(512).unwrap();
    assert_eq!(cache.resources.snapshot().0.bytes, 512);
    assert_eq!(root.snapshot().0.bytes, 512); // Root exactly once, local is not additive RAM.
    drop(permit);
    assert_eq!(root.snapshot().0, Resources::default());
}

#[test]
fn pressure_reclaims_idle_sessions_but_preserves_active_borrowers() {
    use super::super::entry::{CachedIndex, CachedSession, IndexKey, QueryKey};
    let directory = tempfile::tempdir().unwrap();
    let root = process_pool(1024 * 1024);
    let cache = SearchCache::with_process_pool(root.clone());
    let index = Arc::new(CachedIndex {
        index: search::SearchIndex::create(directory.path()).unwrap(),
        _permit: cache.reserve(1024).unwrap(),
    });
    let key = IndexKey {
        case_root: directory.path().into(),
        case_id: "case".into(),
        source_id: "source".into(),
        index_dir: directory.path().into(),
        generation: index.index.generation().into(),
        schema: index.index.schema_version(),
    };
    let options = search::FileSearchOptions::default();
    let query = QueryKey {
        index: key.clone(),
        opstamp: index.index.snapshot_opstamp().unwrap(),
        options: options.clone(),
    };
    *cache.index_slot(&key).unwrap().lock().unwrap() = Some(index.clone());
    let session = Arc::new(CachedSession {
        session: index.index.file_query_session(&options).unwrap(),
        _index: index.clone(),
        _permit: cache.reserve(2048).unwrap(),
    });
    *cache.query_slot(&query).unwrap().lock().unwrap() = Some(session.clone());
    drop(index);
    cache.reclaim_idle();
    assert_eq!(cache.counts().unwrap(), (1, 1, 2));
    assert_eq!(root.snapshot().0.bytes, 3072);
    assert_eq!(session.rank_after(None, 1).unwrap().total_count, 0);
    drop(session);
    cache.reclaim_idle();
    assert_eq!(cache.counts().unwrap(), (0, 0, 0));
    assert_eq!(root.snapshot().0, Resources::default());
}

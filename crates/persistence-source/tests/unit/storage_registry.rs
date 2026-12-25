use super::*;

fn insert(registry: &mut Registry, root: &Path, index: u64) -> PathBuf {
    let path = root.join(index.to_string());
    let store =
        persistence_fjall::open_shared_source_store(&path, DatabaseConfig::default()).unwrap();
    let path = store.database().path().to_owned();
    registry.stores.insert(
        path.clone(),
        CachedStore {
            store,
            last_used: index,
            catalog_base: false,
        },
    );
    path
}

#[test]
fn eviction_transfers_database_ownership_until_the_caller_releases_retired_stores() {
    let root = tempfile::tempdir().unwrap();
    let mut registry = Registry::default();
    let oldest = insert(&mut registry, root.path(), 0);
    for index in 1..=MAX_CACHED_SOURCE_STORES as u64 {
        insert(&mut registry, root.path(), index);
    }
    let retired = take_idle_stores(&mut registry);
    assert_eq!(registry.stores.len(), MAX_CACHED_SOURCE_STORES);
    assert_eq!(retired.len(), 1);
    assert!(Arc::ptr_eq(
        &registry.retiring[&oldest].upgrade().unwrap(),
        &retired[0],
    ));
    assert!(!registry.stores.contains_key(&oldest));
    assert!(persistence_fjall::close_shared_source_stores_under(&oldest)
        .unwrap()
        .is_none());
    drop(registry);
    drop_retired_stores(retired);
    assert!(persistence_fjall::close_shared_source_stores_under(&oldest)
        .unwrap()
        .is_some());
}

#[test]
fn sealed_build_publishes_during_idle_eviction_but_not_with_a_live_snapshot() {
    use crate::publication::{
        finalize_source_build_db, open_fresh_source_build_db, publish_source_build_db,
        seal_catalog_generation, CatalogProjection,
    };
    use domain::DataSourceId;
    use std::sync::atomic::AtomicBool;

    let root = tempfile::tempdir().unwrap();
    let source = DataSourceId("publish-while-evicting".into());
    let attempt = "11111111-1111-4111-8111-111111111111";
    let layout =
        persistence_fjall::SourceBuildLayout::for_case_source(root.path(), &source.0, attempt)
            .unwrap();
    let session = open_fresh_source_build_db(root.path(), &source, attempt).unwrap();
    std::fs::create_dir(layout.build_path()).unwrap();
    let build = crate::runtime::require_source_store_for_write(&session).unwrap();
    seal_catalog_generation(
        &session,
        &source,
        attempt,
        &"00".repeat(32),
        CatalogProjection::SourceOnly,
        &AtomicBool::new(false),
    )
    .unwrap();
    finalize_source_build_db(&session).unwrap();
    drop(session);
    let snapshot = build.database().read_snapshot();
    let path = build.database().path().to_owned();
    drop(build);
    let error = publish_source_build_db(root.path(), &source, attempt).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("native source build is still in use"),
        "{error}"
    );
    assert!(layout.build_path().is_dir());
    assert!(!layout.published_path().exists());

    // Pause eviction after removing the cache entry, before its owner is
    // dropped. A real publisher must take over that owner without waiting for
    // this thread or mistaking it for an external reader.
    let retired = {
        let mut registry = REGISTRY.get().unwrap().lock().unwrap();
        drop(snapshot);
        retire_idle_store(&mut registry, path)
    };
    let run_root = root.path().to_owned();
    let published =
        std::thread::spawn(move || publish_source_build_db(&run_root, &source, attempt))
            .join()
            .unwrap()
            .unwrap();
    assert!(retired.lock().unwrap().is_none());
    assert!(!layout.build_path().exists());
    assert!(layout.published_path().is_dir());
    assert!(published.is_file());
}

#[test]
fn eviction_retains_borrowed_stores_and_snapshots_and_selects_oldest_idle_owners() {
    let root = tempfile::tempdir().unwrap();
    let mut registry = Registry::default();
    let borrowed_path = insert(&mut registry, root.path(), 0);
    let borrowed = Arc::clone(&registry.stores[&borrowed_path].store);
    let snapshot_path = insert(&mut registry, root.path(), 1);
    let snapshot = registry.stores[&snapshot_path]
        .store
        .database()
        .read_snapshot();
    for index in 2..8 {
        insert(&mut registry, root.path(), index);
    }
    let retired = take_idle_stores(&mut registry);
    assert_eq!(registry.stores.len(), MAX_CACHED_SOURCE_STORES);
    assert_eq!(retired.len(), 4);
    for (retired, index) in retired.iter().zip(2..6) {
        assert_eq!(
            retired
                .lock()
                .unwrap()
                .as_ref()
                .unwrap()
                .store
                .database()
                .path()
                .file_name()
                .unwrap(),
            index.to_string().as_str()
        );
    }
    assert!(registry.stores.contains_key(&borrowed_path));
    assert!(registry.stores.contains_key(&snapshot_path));
    drop(snapshot);
    drop(borrowed);
}

#[test]
fn case_archive_uses_its_cache_pool_and_reuses_the_canonical_handle() {
    let root = tempfile::tempdir().unwrap();
    let archive = root.path().join(crate::lineage_archive::DIRECTORY_NAME);
    let source = root.path().join("ordinary-source");
    std::fs::create_dir(&archive).unwrap();
    std::fs::create_dir(&source).unwrap();

    let first = crate::runtime::open_source_store_at_path(&archive).unwrap();
    let second = crate::runtime::open_source_store_at_path(archive.join(".")).unwrap();
    let other = crate::runtime::open_source_store_at_path(&source).unwrap();
    assert!(Arc::ptr_eq(&first, &second));
    let default = DatabaseConfig::default();
    assert_eq!(
        first.database().memory_metrics().block_cache_capacity_bytes,
        default.clone().for_lineage_archive().cache_size_bytes,
    );
    assert_eq!(
        other.database().memory_metrics().block_cache_capacity_bytes,
        default.cache_size_bytes,
    );
}

#[test]
fn overlay_churn_retains_the_verified_base_without_growing_the_idle_cache() {
    use persistence_fjall::{
        clone_verified_generation_with_control, instrumentation,
        seal_source_generation_with_control, KeyspaceName, PersistMode,
    };
    use std::sync::atomic::AtomicBool;

    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("base");
    let overlay_path = root.path().join("overlay");
    let cancel = AtomicBool::new(false);
    let base =
        persistence_fjall::open_shared_source_store(&path, DatabaseConfig::default()).unwrap();
    base.write_raw(
        KeyspaceName::PartitionRecords,
        vec![1],
        vec![2],
        PersistMode::Buffer,
    )
    .unwrap();
    seal_source_generation_with_control(
        &base,
        "source",
        "base",
        &"00".repeat(32),
        &cancel,
        |_, _| {},
    )
    .unwrap();
    let (overlay, proof) = clone_verified_generation_with_control(
        &base,
        &base.database().read_snapshot(),
        "source",
        &overlay_path,
        DatabaseConfig::default(),
        &cancel,
        |_| {},
    )
    .unwrap();
    proof.seal(&overlay, "overlay", &cancel).unwrap();
    let mut registry = Registry::default();
    remember_catalog(&mut registry, &overlay, 0);
    let base_path = base.database().path().to_owned();
    drop(overlay);
    drop(base);
    for index in 1..=8 {
        insert(&mut registry, root.path(), index);
        let retired = take_idle_stores(&mut registry);
        drop_retired_stores(retired);
    }
    assert_eq!(registry.stores.len(), MAX_CACHED_SOURCE_STORES);
    assert!(registry.stores[&base_path].catalog_base);
    instrumentation::enable();
    instrumentation::reset();
    let overlay =
        persistence_fjall::open_shared_source_store(&overlay_path, DatabaseConfig::default())
            .unwrap();
    assert_eq!(instrumentation::snapshot().scan_entries, 0);
    drop(overlay);
    drop(registry);
    assert!(
        persistence_fjall::close_shared_source_stores_under(&base_path)
            .unwrap()
            .is_some()
    );
}

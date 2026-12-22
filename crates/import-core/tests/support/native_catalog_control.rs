use super::*;
use persistence_sqlite::repositories::StorageControlRepo;
use persistence_sqlite::repositories::StorageOperationState;
use source_kernel::resources::global_pool;
use source_kernel::resources::Resources;

#[test]
fn expired_deadline_leaves_cancel_clear_and_does_not_open_source_storage() {
    let mut fixture = Fixture::new(
        &fixture_path("public-small/logical"),
        DataSourceKind::LogicalDirectory,
    );
    let mut request = fixture.request(fixture.observe());
    request.deadline_unix_ms = Some(1);
    let error = build_native_catalog(request).unwrap_err();
    assert!(matches!(
        error,
        NativeCatalogError::Io(error) if error.kind() == std::io::ErrorKind::TimedOut
    ));
    assert!(!fixture.cancel.load(Ordering::Acquire));
    assert!(
        !persistence_source::control::source_db_path(fixture.root.path(), &fixture.source.id,)
            .exists()
    );
    assert!(!fixture.connection.in_transaction());
}

#[test]
fn enumeration_admission_busy_leaves_the_source_retryable_until_capacity_is_released() {
    let mut fixture = Fixture::new(
        &fixture_path("public-small/logical"),
        DataSourceKind::LogicalDirectory,
    );
    check_busy(&mut fixture);
}

#[test]
fn busy_direct_catalog_reuses_running_operation_and_releases_its_build() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("busy.raw");
    std::fs::write(&path, super::ntfs_fixture::image(96)).unwrap();
    let mut fixture = Fixture::new(&path, DataSourceKind::Raw);
    let result = check_busy(&mut fixture);
    let paths = namespace_paths(&fixture, &result);
    assert!(paths.iter().any(|path| path.ends_with("file-95.txt")));
}

fn check_busy(fixture: &mut Fixture) -> CatalogBuildResult {
    let workspace = global_pool()
        .bounded_scope(
            Resources {
                catalogs: 1,
                ..global_pool().limits()
            },
            None,
        )
        .unwrap();
    let pool = workspace.pool();
    let _scope = pool.enter();
    let occupied = pool
        .try_acquire(
            Resources {
                catalogs: 1,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let error = build_native_catalog(fixture.request(fixture.observe())).unwrap_err();
    assert!(matches!(
        error,
        NativeCatalogError::Resource(source_kernel::resources::ResourceError::Busy)
    ));
    let operation_id =
        import_core::catalog::source_import_operation_id(&fixture.source.id, &fixture.job);
    let operation = StorageControlRepo::new(&fixture.connection)
        .find_operation(&operation_id)
        .unwrap()
        .unwrap();
    assert_eq!(operation.state, StorageOperationState::Running);
    assert!(operation.last_error_code.is_none());
    assert_eq!(
        DataSourceRepo::new(&fixture.connection)
            .find_storage(&fixture.source.id)
            .unwrap()
            .unwrap()
            .import_state,
        "importing"
    );
    assert!(!fixture.cancel.load(Ordering::Acquire));
    assert!(!fixture.connection.in_transaction());
    drop(occupied);
    let result = build_native_catalog(fixture.request(fixture.observe())).unwrap();
    assert_catalog_only(fixture, &result);
    assert_eq!(pool.snapshot().0.catalogs, 0);
    result
}

use domain::{DataSourceId, DataSourceKind};
use evidence_access::source_runtime::{open_factory, SourceIdentity, SourceRuntime};
use persistence_sqlite::test_fixtures as fixtures;
use source_kernel::source_runtime::invalidate_case;
use source_kernel::source_runtime::invalidate_source;
use std::sync::{atomic::AtomicBool, Arc};

fn runtime(temp: &tempfile::TempDir) -> SourceRuntime {
    let path = temp.path().join("source.raw");
    std::fs::write(&path, [0; 512]).unwrap();
    SourceRuntime::new(
        SourceIdentity {
            case_id: temp.path().to_string_lossy().into_owned(),
            data_source_id: DataSourceId("source".into()),
            revision: 9,
            source_kind: DataSourceKind::Raw,
            path: path.clone(),
        },
        open_factory(&path, &DataSourceKind::Raw).unwrap(),
    )
}

fn resource_test_root() -> tempfile::TempDir {
    let parent = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/test-workspaces/app-reader-resources");
    std::fs::create_dir_all(&parent).unwrap();
    tempfile::tempdir_in(parent).unwrap()
}

#[test]
fn superseded_generation_cannot_open_or_commit_even_when_factory_survives() {
    let temp = resource_test_root();
    let mut runtime = runtime(&temp);
    let old = runtime.publication_lease();
    let old_factory = runtime.factory(&Arc::new(AtomicBool::new(false)), None);
    let mut c = persistence_sqlite::CaseWriteSession::open_in_memory().unwrap();
    fixtures::prepare_publication_output(&c).unwrap();
    let result = old.with_case_fence(&mut c, |session| {
        session.with_immediate_tx(|tx| {
            fixtures::insert_publication_output(tx, 1)?;
            runtime.bump_generation();
            assert!(old_factory.open_reader().is_err());
            assert!(old.validate().is_err());
            Ok::<_, persistence_sqlite::DbError>(())
        })
    });
    assert!(result.is_err());
    assert!(!c.in_transaction());
    assert_eq!(fixtures::publication_output_count(&c).unwrap(), 0);
    runtime
        .publication_lease()
        .with_case_fence(&mut c, |session| {
            fixtures::insert_publication_output(session, 2)
        })
        .unwrap();
}

#[test]
fn physical_member_change_between_begin_and_commit_rolls_back_output() {
    let temp = resource_test_root();
    let runtime = runtime(&temp);
    let mut c = persistence_sqlite::CaseWriteSession::open_in_memory().unwrap();
    fixtures::prepare_publication_output(&c).unwrap();
    let lease = runtime.publication_lease();
    let result = lease.with_case_fence(&mut c, |session| {
        session.with_immediate_tx(|tx| {
            fixtures::insert_publication_output(tx, 1)?;
            std::fs::write(runtime.source_path(), [0; 1024])?;
            Ok::<_, persistence_sqlite::DbError>(())
        })
    });
    assert!(result.is_err());
    assert!(!c.in_transaction());
    assert_eq!(fixtures::publication_output_count(&c).unwrap(), 0);
}

#[test]
fn invalidation_inside_sql_callback_never_waits_for_the_current_publisher() {
    let temp = resource_test_root();
    let runtime = runtime(&temp);
    let mut c = persistence_sqlite::CaseWriteSession::open_in_memory().unwrap();
    fixtures::prepare_publication_output(&c).unwrap();
    let case_id = runtime.identity().case_id.clone();
    fixtures::on_publication_output_insert(&c, move || invalidate_source(&case_id, "source"))
        .unwrap();
    let lease = runtime.publication_lease();
    assert!(lease
        .with_case_fence(&mut c, |session| fixtures::insert_publication_output(
            session, 1
        ))
        .is_err());
    assert!(lease.validate().is_err());
}

#[test]
fn case_invalidation_cancels_only_its_live_leases_and_weak_entries_do_not_own_runtime() {
    let first_temp = resource_test_root();
    let second_temp = resource_test_root();
    let first = runtime(&first_temp);
    let second = runtime(&second_temp);
    let old = first.publication_lease();
    invalidate_case(&first.identity().case_id);
    assert!(old.validate().is_err());
    assert!(first.open_reader().is_err());
    assert!(second.open_reader().is_ok());
    drop(first);
    assert!(old.validate().is_err());
}

#[test]
fn actual_preview_lifecycle_invalidates_an_import_scope_without_open_preview_sessions() {
    let temp = resource_test_root();
    let runtime = runtime(&temp);
    let registry = evidence_access::file_service::PreviewRuntimeRegistry::default();
    registry
        .invalidate_source(&runtime.identity().case_id, "source")
        .unwrap();
    assert!(runtime.publication_lease().validate().is_err());
}

#[test]
fn closing_and_reactivating_preview_case_never_revalidates_the_old_import_lease() {
    let temp = resource_test_root();
    let runtime = runtime(&temp);
    let lease = runtime.publication_lease();
    let registry = evidence_access::file_service::PreviewRuntimeRegistry::default();
    assert!(registry
        .retire_case_and_drain(&runtime.identity().case_id, std::time::Duration::ZERO)
        .unwrap());
    registry
        .reactivate_case(&runtime.identity().case_id)
        .unwrap();
    assert!(lease.validate().is_err());
    assert!(runtime
        .factory(&Arc::new(AtomicBool::new(false)), None)
        .open_reader()
        .is_err());
}

#[test]
fn superseded_failure_cannot_overwrite_newer_ready_even_after_new_runtime_drops() {
    let temp = resource_test_root();
    let old = runtime(&temp);
    let lease = old.publication_lease();
    let new = SourceRuntime::new(
        old.identity().clone(),
        open_factory(old.source_path(), &DataSourceKind::Raw).unwrap(),
    );
    assert!(!lease.owns_failure_state());
    drop(new);
    assert!(!lease.owns_failure_state());
    let mut c = persistence_sqlite::CaseWriteSession::open_in_memory().unwrap();
    fixtures::prepare_ready_publication_output(&c).unwrap();
    assert!(lease
        .with_case_failure_fence(&mut c, |session| fixtures::fail_publication_output(session))
        .is_err());
    assert!(fixtures::publication_output_is_ready(&c).unwrap());
}

#[test]
fn preview_refresh_preserves_import_lease_but_source_retirement_revokes_it() {
    let temp = resource_test_root();
    let runtime = runtime(&temp);
    let registry = evidence_access::file_service::PreviewRuntimeRegistry::default();
    assert!(registry
        .retire_source_preview_only_and_drain(
            &runtime.identity().case_id,
            "source",
            std::time::Duration::ZERO
        )
        .unwrap());
    runtime.publication_lease().validate().unwrap();
    registry
        .reactivate_source(&runtime.identity().case_id, "source")
        .unwrap();
    registry
        .retire_source_and_drain(
            &runtime.identity().case_id,
            "source",
            std::time::Duration::ZERO,
        )
        .unwrap();
    assert!(runtime.publication_lease().validate().is_err());
}

#[test]
fn scoped_raw_reader_survives_workspace_and_factory_then_returns_its_bytes() {
    use source_kernel::resources::ResourcePool;
    use source_kernel::resources::Resources;
    use source_kernel::resources::MIB;
    use std::io::Read;
    let temp = resource_test_root();
    let runtime = runtime(&temp);
    let expected = std::fs::read(runtime.source_path()).unwrap();
    let root = ResourcePool::new(Resources {
        bytes: 1536 * MIB,
        readers: 1,
        handles: 1,
        workers: 1,
        ..Default::default()
    });
    let cancel = Arc::new(AtomicBool::new(false));
    let workspace = root
        .workspace_for(
            Resources {
                bytes: 128 * MIB,
                ..Default::default()
            },
            &cancel,
        )
        .unwrap();
    let pool = workspace.pool();
    runtime.publication_lease().bind_pool(pool.clone());
    let mut reader = runtime.open_reader().unwrap();
    let resident = runtime.factory(&cancel, None).reader_memory_bound();
    assert_eq!(pool.snapshot().0.bytes, resident);
    assert_eq!(pool.snapshot().0.readers, 1);
    assert_eq!(pool.snapshot().0.handles, 1);
    drop(workspace);
    assert!(!pool.active());
    assert!(
        matches!(runtime.open_reader_with_cancel(&cancel, None), Err(error) if error.kind() == std::io::ErrorKind::Interrupted)
    );
    assert!(!cancel.load(std::sync::atomic::Ordering::Acquire));
    assert_eq!(root.snapshot().0.bytes, resident);
    drop(runtime);
    assert_eq!(root.snapshot().0.bytes, resident);
    let mut actual = Vec::new();
    reader.read_to_end(&mut actual).unwrap();
    assert_eq!(actual, expected);
    drop(reader);
    assert_eq!(pool.snapshot().0, Resources::default());
    assert_eq!(root.snapshot().0, Resources::default());
}
#[test]
fn factory_e01_plan_is_reused_inside_workspace_without_metadata_reparse() {
    use source_kernel::resources::ResourcePool;
    use source_kernel::resources::Resources;
    use source_kernel::resources::MIB;
    use std::io::{Read, Seek, SeekFrom};
    let path = testing::fixtures::tiny_e01_image();
    let temp = resource_test_root();
    let case = temp.path().to_string_lossy().into_owned();
    let cancel = Arc::new(AtomicBool::new(false));
    let factory = evidence_access::source_runtime::open_factory_for_case(
        &path,
        &DataSourceKind::E01,
        &cancel,
        &case,
    )
    .unwrap();
    let runtime = SourceRuntime::new(
        SourceIdentity {
            case_id: case.clone(),
            data_source_id: DataSourceId("e01".into()),
            revision: 0,
            source_kind: DataSourceKind::E01,
            path: path.clone(),
        },
        factory,
    );
    let root = ResourcePool::new(Resources {
        bytes: 1536 * MIB,
        readers: 1,
        handles: 1,
        workers: 1,
        ..Default::default()
    });
    let workspace = root
        .workspace_for(
            Resources {
                bytes: 128 * MIB,
                ..Default::default()
            },
            &cancel,
        )
        .unwrap();
    let pool = workspace.pool();
    runtime.publication_lease().bind_pool(pool.clone());
    let factory = runtime.factory(&cancel, None);
    let resident = factory.reader_memory_bound();
    let mut imported = factory.open_reader().unwrap();
    let mut expected = Vec::new();
    imported.read_to_end(&mut expected).unwrap();
    assert_eq!(expected.len(), 8 * 512);
    assert_eq!(&expected[..12], b"FWB-TINY-E01");
    let imported_charge = pool.snapshot().0;
    assert_eq!(imported_charge.bytes, resident);
    assert_eq!(imported_charge.readers, 1);
    assert_eq!(imported_charge.handles, 1);
    drop(workspace);
    assert!(!pool.active());
    assert!(!factory.reader_scope().unwrap().active());
    assert!(
        matches!(factory.open_reader_with_cancel(&cancel), Err(error) if error.kind() == std::io::ErrorKind::Interrupted)
    );
    assert!(!cancel.load(std::sync::atomic::Ordering::Acquire));
    assert_eq!(root.snapshot().0.bytes, resident);
    let preview_workspace = source_kernel::resources::global_pool()
        .bounded_scope(
            Resources {
                bytes: 64 * MIB,
                readers: 1,
                handles: 1,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let preview_pool = preview_workspace.pool();
    let routing = preview_pool.enter();
    let mut preview = image_access::e01_reader_cache::open_e01_reader_cached(&path, &case).unwrap();
    drop(routing);
    assert_eq!(preview_pool.snapshot().0.bytes, resident);
    assert_eq!(preview_pool.snapshot().0.readers, 1);
    assert_eq!(preview_pool.snapshot().0.handles, 1);
    assert_eq!(preview_pool.snapshot().0.metadata, 0);
    assert_eq!(pool.snapshot().0, imported_charge);
    let mut actual = Vec::new();
    preview.read_to_end(&mut actual).unwrap();
    assert_eq!(actual, expected);
    assert!(
        matches!(factory.open_reader_with_cancel(&cancel), Err(error) if error.kind() == std::io::ErrorKind::Interrupted)
    );
    imported.seek(SeekFrom::Start(0)).unwrap();
    actual.clear();
    imported.read_to_end(&mut actual).unwrap();
    assert_eq!(actual, expected);
    image_access::e01_reader_cache::clear_e01_reader_cache_for_case(&case);
    drop(runtime);
    drop(factory);
    assert_eq!(pool.snapshot().0, imported_charge);
    drop(imported);
    assert_eq!(pool.snapshot().0, Resources::default());
    assert_eq!(root.snapshot().0, Resources::default());
    drop(preview_workspace);
    assert!(!preview_pool.active());
    assert_eq!(preview_pool.snapshot().0.readers, 1);
    drop(preview);
    assert_eq!(preview_pool.snapshot().0, Resources::default());
}

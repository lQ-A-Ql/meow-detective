#[path = "support/isolated_process.rs"]
mod isolated_process;
#[allow(dead_code)]
#[path = "support/registered_verification.rs"]
mod support;
use evidence_access as evidence;
#[path = "support/segmented_e01_source.rs"]
mod segmented_e01_source;

use std::{
    io::{Read, Seek, SeekFrom},
    sync::atomic::AtomicBool,
};

use evidence_access::structure_access::{
    open_verified_view, plan_registered_access, RegisteredAccessRequest,
};
use source_kernel::resources::global_pool;
use source_kernel::resources::Resources;
use source_kernel::source_runtime::global_leaf_admission;
use source_kernel::source_runtime::global_leaf_cache;
use support::{demand, Fixture};

#[test]
fn frozen_e01_reopens_in_the_consumer_after_the_probe_workspace_retires() {
    use domain::structure::SourceCaptureRef;
    use evidence_access::datasource_service::{FrozenCollectionSource, ImageCollectionPlan};
    use persistence_sqlite::repositories::SourceRevisionRepo;

    if isolated_process::run_in_child(
        "frozen_e01_reopens_in_the_consumer_after_the_probe_workspace_retires",
        &[],
    ) {
        return;
    }
    let fixture = Fixture::new();
    let (source, expected, path) = fixture.segmented_e01_source("collection-segments");
    let (_, revision) = SourceRevisionRepo::new(&fixture.conn)
        .current(&source.case_id, &source.source_id)
        .unwrap();
    let capture = SourceCaptureRef::new(source, revision.acquisition_id).unwrap();
    let cancel = AtomicBool::new(false);
    let root = global_pool();
    let probed = {
        let probe = root.bounded_scope(root.limits(), None).unwrap();
        let _routing = probe.pool().enter();
        let frozen = FrozenCollectionSource::registered(
            &fixture.conn,
            fixture.root.path(),
            &capture,
            &cancel,
        )
        .unwrap();
        ImageCollectionPlan::probe_frozen(frozen, &cancel)
            .unwrap()
            .probed
    };
    let binding = root.bounded_scope(root.limits(), None).unwrap();
    let pool = binding.pool();
    let routing = pool.enter();
    let plan = ImageCollectionPlan::from_probed(vec![probed], &cancel).unwrap();
    let factory = plan
        .source_factory(&path, &domain::DataSourceKind::E01, &cancel)
        .unwrap();
    let mut reader = factory.open_reader_with_cancel(&cancel).unwrap();
    assert_eq!(pool.snapshot().0.readers, 1);
    assert_eq!(pool.snapshot().0.handles, if cfg!(windows) { 8 } else { 4 });
    let mut bytes = [0; 4096];
    reader.read_exact(&mut bytes).unwrap();
    assert_eq!(bytes, expected[..bytes.len()]);
    drop(routing);
    let before_scratch = pool.snapshot().0.bytes;
    let scratch = reader.reserve_work(4096).unwrap().unwrap();
    assert_eq!(pool.snapshot().0.bytes, before_scratch + 4096);
    drop(scratch);
    drop(reader);
    assert_eq!(pool.snapshot().0.readers, 0);
    assert_eq!(pool.snapshot().0.handles, 0);
    assert_eq!(
        factory
            .try_open_reader_with_cancel(&cancel)
            .err()
            .unwrap()
            .kind(),
        std::io::ErrorKind::Interrupted
    );
    let _routing = pool.enter();
    cancel.store(true, std::sync::atomic::Ordering::Release);
    assert_eq!(
        factory
            .try_open_reader_with_cancel(&cancel)
            .err()
            .unwrap()
            .kind(),
        std::io::ErrorKind::Interrupted
    );
    assert_eq!(pool.snapshot().0.readers, 0);
    image_access::e01_reader_cache::clear_e01_reader_cache_for_case(&fixture.case_id.0);
}

#[test]
fn frozen_e01_supplies_analysis_readers_after_discovery_under_the_same_budget() {
    use domain::structure::SourceCaptureRef;
    use evidence_access::datasource_service::FrozenCollectionSource;
    use persistence_sqlite::repositories::SourceRevisionRepo;
    use source_kernel::resources::MIB;

    let fixture = Fixture::new();
    let (source, expected, path) = fixture.segmented_e01_source("analysis-segments");
    let (_, content) = SourceRevisionRepo::new(&fixture.conn)
        .current(&source.case_id, &source.source_id)
        .unwrap();
    let capture = SourceCaptureRef::new(source, content.acquisition_id).unwrap();
    let cancel = AtomicBool::new(false);
    let workspace = global_pool()
        .bounded_scope(global_pool().limits(), None)
        .unwrap();
    let pool = workspace.pool();
    let _routing = pool.enter();
    let frozen =
        FrozenCollectionSource::registered(&fixture.conn, fixture.root.path(), &capture, &cancel)
            .unwrap();
    let plan =
        image_access::e01_reader_cache::acquire_analysis_plan(&path, &fixture.case_id.0, &cancel)
            .unwrap();
    let reservation = evidence_access::file_service::source_read_session_reservation();
    let _buffers = pool
        .try_acquire(
            Resources {
                bytes: 384 * MIB + 2 * reservation.bytes,
                handles: 2 * reservation.handles,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    drop(frozen);
    image_access::e01_reader_cache::evict_e01_plans_for_case(&fixture.case_id.0);
    let metadata = pool.snapshot().0.metadata;
    let mut reader =
        image_access::e01_reader_cache::open_e01_reader_cached(&path, &fixture.case_id.0).unwrap();
    assert_eq!(pool.snapshot().0.metadata, metadata);
    let mut bytes = [0; 4096];
    reader.read_exact(&mut bytes).unwrap();
    assert_eq!(bytes, expected[..bytes.len()]);
    image_access::e01_reader_cache::clear_e01_reader_cache_for_case(&fixture.case_id.0);
    reader.read_exact(&mut bytes).unwrap();
    assert_eq!(bytes, expected[4096..8192]);
    drop(plan);
}

#[test]
fn segmented_e01_keeps_borrowed_reader_and_buffer_permits_until_the_last_owner_releases() {
    let test =
        "segmented_e01_keeps_borrowed_reader_and_buffer_permits_until_the_last_owner_releases";
    if isolated_process::run_in_child(test, &[]) {
        return;
    }
    let fixture = Fixture::new();
    let (source, expected, path) = fixture.segmented_e01_source("resource-segments");
    assert_eq!(
        image_e01::existing_segment_paths(&path, 4).unwrap().len(),
        4
    );
    let workspace = global_pool()
        .bounded_scope(global_pool().limits(), None)
        .unwrap();
    let pool = workspace.pool();
    let routing = pool.enter();
    let cancel = AtomicBool::new(false);
    let before = global_leaf_cache().snapshot().unwrap();
    let access = plan_registered_access(
        &fixture.conn,
        fixture.root.path(),
        RegisteredAccessRequest {
            demand: demand(
                &source,
                expected.len() as u64,
                &[(0, expected.len() as u64)],
                "segmented-read",
            ),
            file_id: None,
        },
        &cancel,
    )
    .unwrap();
    let mut reader = open_verified_view(access, &cancel).unwrap();
    let mut actual = vec![];
    reader.read_to_end(&mut actual).unwrap();
    assert_eq!(actual, expected);
    assert_eq!(
        infrastructure::hashing::sha256_bytes(&actual),
        "a1feacf0d812ba4d0b0e463ed45bbd583cea1de55c54693116754b30b5794745"
    );
    assert_eq!(
        global_leaf_cache().snapshot().unwrap().loader_calls - before.loader_calls,
        3
    );
    let acquired = pool.snapshot().0;
    assert!(acquired.readers > 0);
    assert!(acquired.handles >= 4);
    image_access::e01_reader_cache::evict_e01_plans_for_case(&fixture.case_id.0);
    assert_eq!(pool.snapshot().0.readers, acquired.readers);
    reader.seek(SeekFrom::Start(1024 * 1024 + 13)).unwrap();
    let mut sample = [0; 4096];
    reader.read_exact(&mut sample).unwrap();
    assert_eq!(sample, expected[1024 * 1024 + 13..1024 * 1024 + 4109]);
    global_leaf_cache()
        .clear_key(&fixture.case_id.0, None)
        .unwrap();
    assert!(pool.snapshot().0.bytes >= 1024 * 1024);
    drop(reader);
    assert_eq!(pool.snapshot().0, Resources::default());
    assert_eq!(global_leaf_admission().snapshot().active, 0);
    drop(routing);
    drop(workspace);
}

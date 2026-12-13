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
use source_kernel::{
    resource_budget::{global_pool, Resources},
    source_runtime::{leaf_admission::global_leaf_admission, leaf_cache::global_leaf_cache},
};
use support::{demand, Fixture};

#[test]
fn frozen_e01_supplies_analysis_readers_after_discovery_under_the_same_budget() {
    use domain::structure::SourceCaptureRef;
    use evidence_access::datasource_service::FrozenCollectionSource;
    use persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo;
    use source_kernel::resource_budget::MIB;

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
        source_kernel::e01_reader_cache::acquire_analysis_plan(&path, &fixture.case_id.0, &cancel)
            .unwrap();
    let reservation = evidence_access::file_service::source_read_session_reservation();
    let _buffers = pool
        .acquire(
            Resources {
                bytes: 384 * MIB + 2 * reservation.bytes,
                handles: 2 * reservation.handles,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    drop(frozen);
    source_kernel::e01_reader_cache::evict_e01_plans_for_case(&fixture.case_id.0);
    let metadata = pool.snapshot().0.metadata;
    let mut reader = source_kernel::open_e01_reader_cached(&path, &fixture.case_id.0).unwrap();
    assert_eq!(pool.snapshot().0.metadata, metadata);
    let mut bytes = [0; 4096];
    reader.read_exact(&mut bytes).unwrap();
    assert_eq!(bytes, expected[..bytes.len()]);
    source_kernel::clear_e01_reader_cache_for_case(&fixture.case_id.0);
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
    source_kernel::e01_reader_cache::evict_e01_plans_for_case(&fixture.case_id.0);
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

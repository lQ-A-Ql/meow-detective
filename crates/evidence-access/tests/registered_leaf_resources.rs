#[path = "support/isolated_process.rs"]
mod isolated_process;
#[allow(dead_code)]
#[path = "support/registered_verification.rs"]
mod support;
use evidence_access as evidence;
#[path = "support/native_trace_observer.rs"]
mod trace;

use std::{
    io::{Read, Seek, SeekFrom, Write},
    sync::atomic::AtomicBool,
};

use evidence_access::structure_access::{
    open_verified_view, plan_registered_access, RegisteredAccessRequest,
};
use evidence_core::EvidenceReader;
use source_kernel::{
    resource_budget::{global_pool, Resources},
    source_runtime::{leaf_admission::global_leaf_admission, leaf_cache::global_leaf_cache},
};
use support::{demand, Fixture};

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

#[test]
fn actual_e01_checksum_failure_settles_the_physical_service_and_releases_admission() {
    let test = "actual_e01_checksum_failure_settles_the_physical_service_and_releases_admission";
    if isolated_process::run_in_child(test, &[]) {
        return;
    }
    let fixture = Fixture::new();
    let (source, expected, path) = fixture.segmented_e01_source("damaged-segments");
    let stored = std::fs::read(&path).unwrap();
    let payload = stored
        .windows(64)
        .position(|window| window == &expected[..64])
        .unwrap();
    let mut file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.seek(SeekFrom::Start((payload + 64) as u64)).unwrap();
    file.write_all(&[expected[64] ^ 0xff]).unwrap();
    file.sync_all().unwrap();
    drop(file);
    source_kernel::clear_e01_reader_cache();
    let cancel = AtomicBool::new(false);
    let access = plan_registered_access(
        &fixture.conn,
        fixture.root.path(),
        RegisteredAccessRequest {
            demand: demand(&source, expected.len() as u64, &[(0, 4096)], "damaged-unit"),
            file_id: None,
        },
        &cancel,
    )
    .unwrap();
    let observer = std::sync::Arc::new(trace::Observer::new(&fixture, &access));
    let mut reader = open_verified_view(access, &cancel).unwrap();
    assert!(reader.bind_operation_trace(observer.clone()).unwrap());
    let before = global_leaf_admission().snapshot();
    let mut bytes = [0xa5; 4096];
    assert!(reader.read_exact(&mut bytes).is_err());
    assert_eq!(bytes, [0; 4096]);
    let stored = reader.read_metrics().stored_bytes;
    assert!(stored > 0);
    let after = global_leaf_admission().snapshot();
    assert_eq!(
        after.completed_service_bytes - before.completed_service_bytes,
        stored as u128
    );
    assert_eq!(after.active, 0);
    assert_eq!(after.callers, 0);
    let events = observer.events();
    assert_eq!(events.len(), 1);
    let failure = events[0].result.as_ref().unwrap_err();
    assert_eq!(failure.bytes_read, 0);
    assert_eq!(failure.kind, std::io::ErrorKind::InvalidData);
    assert_eq!(failure.service.as_ref().unwrap().stored_bytes, stored);
    assert!(failure.service.as_ref().unwrap().unit_sha256.is_none());
}

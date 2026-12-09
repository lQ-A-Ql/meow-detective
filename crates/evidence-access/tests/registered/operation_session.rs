use std::{
    io::{Read, Seek, SeekFrom},
    sync::atomic::AtomicBool,
};

use domain::structure::{ReadOperation, SourceRevisionRef, NATIVE_READ_PAGE_BYTES};
use evidence_access::structure_access::{
    open_verified_view, plan_registered_access, RegisteredAccessRequest,
};
use persistence_source::fjall::instrumentation;
use source_kernel::source_runtime::{
    leaf_admission::global_leaf_admission, leaf_cache::global_leaf_cache,
};

use crate::support::{demand, Fixture};

#[test]
fn registered_md_eight_deferred_pages_reuse_leaf_sessions_and_fresh_reads_repeat_physical_io() {
    let fixture = Fixture::new();
    let array = crate::registered_md::array(&fixture);
    verify_session(
        &fixture,
        &array.source,
        &array.parents,
        array.size,
        &array.oracle,
    );
}

#[test]
fn registered_lvm_eight_deferred_pages_reuse_leaf_sessions_and_fresh_reads_repeat_physical_io() {
    let fixture = Fixture::new();
    let volume = crate::registered_lvm::volume(&fixture);
    verify_session(
        &fixture,
        &volume.source,
        &volume.parents,
        volume.size,
        &volume.oracle,
    );
}

fn verify_session(
    fixture: &Fixture,
    source: &SourceRevisionRef,
    parents: &[SourceRevisionRef],
    size: u64,
    oracle: &[u8],
) {
    let cancel = AtomicBool::new(false);
    let access = plan_registered_access(
        &fixture.conn,
        fixture.root.path(),
        RegisteredAccessRequest {
            demand: demand(source, size, &[(0, oracle.len() as u64)], "reader-session"),
            file_id: None,
        },
        &cancel,
    )
    .unwrap();
    let selected = access.operation_plan().unwrap();
    assert!(matches!(
        selected
            .operations
            .iter()
            .find(|node| node.id == selected.root_operation_id)
            .unwrap()
            .operation,
        ReadOperation::NativeRange { .. },
    ));
    let mut view = open_verified_view(access, &cancel).unwrap();
    let page_size = NATIVE_READ_PAGE_BYTES as usize;
    assert_eq!(oracle.len(), page_size * 8);
    let mut page = vec![0; page_size];
    instrumentation::enable();
    instrumentation::reset();
    view.read_exact(&mut page).unwrap();
    assert_eq!(page, oracle[..page_size]);
    let first_storage = instrumentation::snapshot();
    let first_loads = global_leaf_cache().snapshot().unwrap().loader_calls;
    let first_service = global_leaf_admission().snapshot().completed_service_bytes;
    assert!(first_service > 0);
    assert!(first_storage.database_opens > 0);
    for (index, expected) in oracle[page_size..].chunks_exact(page_size).enumerate() {
        view.read_exact(&mut page).unwrap();
        assert_eq!(page, expected);
        let storage = instrumentation::snapshot();
        assert_eq!(storage.database_opens, first_storage.database_opens);
        assert_eq!(
            storage.source_session_opens,
            first_storage.source_session_opens
        );
        if index == 0 {
            assert_eq!(
                global_leaf_cache().snapshot().unwrap().loader_calls,
                first_loads
            );
            assert_eq!(
                global_leaf_admission().snapshot().completed_service_bytes,
                first_service
            );
        }
    }
    for _ in 0..2 {
        let before_loads = global_leaf_cache().snapshot().unwrap().loader_calls;
        let before_service = global_leaf_admission().snapshot().completed_service_bytes;
        view.configure_fresh_read();
        view.seek(SeekFrom::Start(0)).unwrap();
        view.read_exact(&mut page).unwrap();
        assert_eq!(page, oracle[..page_size]);
        assert!(global_leaf_cache().snapshot().unwrap().loader_calls > before_loads);
        assert!(global_leaf_admission().snapshot().completed_service_bytes > before_service,);
    }
    fixture.revise(&parents[0]);
    assert!(view.read(&mut page).is_err());
}

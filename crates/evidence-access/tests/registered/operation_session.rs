use std::{
    io::{Read, Seek, SeekFrom},
    sync::atomic::AtomicBool,
};

use domain::structure::{ReadOperation, SourceRevisionRef, NATIVE_READ_PAGE_BYTES};
use evidence_access::structure_access::{
    open_verified_view, plan_registered_access, RegisteredAccessRequest,
};
use persistence_source::instrumentation;
use source_kernel::source_runtime::global_leaf_admission;
use source_kernel::source_runtime::global_leaf_cache;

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

#[test]
fn cached_lvm_planning_rejects_database_only_parent_revision_changes() {
    let fixture = Fixture::new();
    let array = crate::registered_md::lvm_pv_array(&fixture);
    let cancel = AtomicBool::new(false);
    let mut plans = evidence_access::storage_pools::discover_volumes_from_registered_sources(
        &fixture.conn,
        fixture.root.path(),
        &[evidence_access::storage_pools::RegisteredPvInput {
            source: array.source.clone(),
            offset: 0,
        }],
        &cancel,
    )
    .unwrap();
    assert_eq!(plans.len(), 1);
    let plan = plans.pop().unwrap();
    assert!(matches!(
        plan.sources[0].content,
        evidence_access::source_runtime::CollectionInput::MappedVersion(_)
    ));
    let range = domain::structure::ByteRange::new(0, NATIVE_READ_PAGE_BYTES).unwrap();
    evidence_access::storage_pools::plan_lvm_range(&plan, range, &cancel).unwrap();
    let discoveries = evidence_access::storage_pools::mapping_discovery_count();
    evidence_access::storage_pools::plan_lvm_range(&plan, range, &cancel).unwrap();
    assert_eq!(
        evidence_access::storage_pools::mapping_discovery_count(),
        discoveries
    );
    fixture.revise(&array.source);
    plan.source_snapshot.validate().unwrap();
    assert!(evidence_access::storage_pools::plan_lvm_range(&plan, range, &cancel).is_err());
    assert_eq!(
        evidence_access::storage_pools::mapping_discovery_count(),
        discoveries
    );
}

#[test]
fn cross_pv_lvm_md_eight_deferred_pages_keep_four_reader_budget_and_exact_parent_revisions() {
    let fixture = Fixture::new();
    let array = crate::registered_md::cross_pv_lvm_array(&fixture);
    assert!(matches!(
        evidence_access::structure_access::plan_registered_md_mapping(
            &fixture.conn,
            &array.source,
            domain::structure::ByteRange::new(0, array.size).unwrap(),
            &AtomicBool::new(false),
        ),
        Err(
            evidence_access::structure_access::RegisteredMappingError::Resource(
                source_kernel::resources::ResourceError::Limit {
                    resource: domain::structure::ResourceKind::ReadOperations,
                    required: 4097,
                    limit: 4096,
                }
            )
        )
    ));
    let parent = source_kernel::resources::global_pool();
    let resources = parent
        .bounded_scope(
            source_kernel::resources::Resources {
                readers: 4,
                ..parent.limits()
            },
            None,
        )
        .unwrap();
    let pool = resources.pool();
    let _scope = pool.enter();
    verify_session(
        &fixture,
        &array.source,
        &array.parents,
        array.size,
        &array.oracle,
    );
    let (current, peak) = pool.snapshot();
    assert_eq!(current.readers, 0);
    assert!((2..=4).contains(&peak.readers));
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
    let scope = evidence_access::structure_access::acquire_registered_scope(
        &fixture.conn,
        fixture.root.path(),
        source,
    )
    .unwrap();
    for parent in parents {
        assert!(scope.dependencies().contains(parent));
    }
    drop(scope);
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
    assert_eq!(first_storage.database_opens, 0);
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

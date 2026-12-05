#[path = "support/core_runtime_fixture.rs"]
mod fixture;
#[path = "support/structure_runtime_derived_fixture.rs"]
mod native;
#[path = "support/sealed_native_trace.rs"]
mod sealed;
#[path = "support/native_operation_trace.rs"]
mod trace;

use std::{
    io::{Read, Seek, SeekFrom},
    sync::{atomic::AtomicBool, Arc},
};

use domain::structure::{
    canonical_identity_digest, ByteRange, NativeReadContinuation, NativeReadTraceKind,
    ReadOperation,
};
use evidence_access::structure_access::{
    expand_registered_read_operations, open_verified_view, plan_registered_access_with_plan,
    plan_registered_read_operations, RegisteredAccessRequest, RegisteredMappingError,
    NATIVE_OPERATION_PAGE_BYTES,
};
use evidence_core::EvidenceReader;
use native::NativeDerived;
use trace::TraceObserver;

#[test]
fn actual_full_md_expansion_reports_its_read_operation_budget() {
    let native = NativeDerived::md();
    let error = evidence_access::structure_access::plan_registered_block_mapping(
        &native.case.connection,
        &native.capture().source,
        ByteRange::new(0, native.size).unwrap(),
        &AtomicBool::new(false),
    )
    .unwrap_err();
    let RegisteredMappingError::Resource(source_kernel::resource_budget::ResourceError::Limit {
        resource,
        required,
        limit,
    }) = error
    else {
        panic!("expected typed mapping budget: {error:?}");
    };
    assert_eq!(resource, domain::structure::ResourceKind::ReadOperations);
    assert_eq!(required, 4097);
    assert_eq!(limit, 4096);
}

#[test]
fn selected_large_native_plan_stays_bounded_and_actual_pages_retain_its_root_identity() {
    for build in [NativeDerived::md, NativeDerived::lv] {
        let native = build();
        let cancel = AtomicBool::new(false);
        let selection = ByteRange::new(0, native.size).unwrap();
        let (access, binding) = trace::access(&native, &[selection], &cancel);
        let selected = access.operation_plan().unwrap().clone();
        assert_eq!(selected.operations.len(), 1);
        let ReadOperation::NativeRange {
            capture,
            mapping,
            range,
            page_bytes,
        } = &selected.operations[0].operation
        else {
            panic!("large native selection must retain a bounded continuation entry")
        };
        assert_eq!(capture, &native.capture());
        assert_eq!(*range, selection);
        assert_eq!(*page_bytes, NATIVE_OPERATION_PAGE_BYTES);
        assert!(!mapping.mapping_sha256.is_empty());
        let queried = plan_registered_read_operations(
            &native.case.connection,
            native.case.root.path(),
            &native.capture().source,
            selection,
            &cancel,
        )
        .unwrap();
        assert_eq!(queried, selected);
        assert_eq!(
            binding.selected_plan.sha256,
            canonical_identity_digest("native-executed-read-plan-v1", &queried).unwrap()
        );
        let observer = Arc::new(TraceObserver::new(binding));
        let mut view = open_verified_view(access, &cancel).unwrap();
        assert!(view.bind_operation_trace(observer.clone()).unwrap());
        let requested = ByteRange::new(7331, 8193).unwrap();
        view.seek(SeekFrom::Start(requested.start())).unwrap();
        let mut actual = vec![0; requested.length() as usize];
        view.read_exact(&mut actual).unwrap();
        assert_eq!(actual, trace::native_bytes(&native, &[requested]));
        let expansions = observer.expansions.lock().unwrap();
        assert_eq!(expansions.len(), 1);
        let (expansion, page_sha) = &expansions[0];
        assert_eq!(expansion.selected, observer.binding.selected_plan);
        assert_eq!(expansion.entry_operation_id, selected.root_operation_id);
        assert_eq!(expansion.output_range, requested);
        let plans = observer.plans.lock().unwrap();
        let page = &plans[page_sha];
        assert_eq!(
            page.operations
                .iter()
                .find(|node| node.id == page.root_operation_id)
                .unwrap()
                .output_range,
            requested
        );
        assert_eq!(
            *page,
            plan_registered_read_operations(
                &native.case.connection,
                native.case.root.path(),
                &native.capture().source,
                requested,
                &cancel,
            )
            .unwrap()
        );
        let events = observer.events();
        let root = events
            .iter()
            .find(|event| event.attempt.parent_sequence.is_none())
            .unwrap();
        assert_eq!(root.attempt.operation_id, selected.root_operation_id);
        assert_eq!(
            root.attempt.plan_sha256,
            observer.binding.selected_plan.sha256
        );
        assert_eq!(root.attempt.range, requested);
        assert!(root.result.is_ok());
        assert!(events
            .iter()
            .any(|event| event.attempt.plan_sha256 == *page_sha
                && event.attempt.parent_sequence == Some(root.attempt.sequence)));
        assert!(events
            .iter()
            .any(|event| event.attempt.kind == NativeReadTraceKind::Leaf));
    }
}

#[test]
fn native_continuation_binds_selected_plan_position_budget_and_current_version() {
    let native = NativeDerived::md();
    let cancel = AtomicBool::new(false);
    let range = ByteRange::new(0, native.size).unwrap();
    let (_, binding) = trace::access(&native, &[range], &cancel);
    let selected = plan_registered_read_operations(
        &native.case.connection,
        native.case.root.path(),
        &native.capture().source,
        range,
        &cancel,
    )
    .unwrap();
    let cursor = NativeReadContinuation {
        selected: binding.selected_plan,
        entry_operation_id: selected.root_operation_id.clone(),
        next_start: 0,
    };
    let first = expand_registered_read_operations(
        &native.case.connection,
        native.case.root.path(),
        &selected,
        &cursor,
        NATIVE_OPERATION_PAGE_BYTES,
        &cancel,
    )
    .unwrap();
    assert_eq!(
        first.continuation.as_ref().unwrap().next_start,
        NATIVE_OPERATION_PAGE_BYTES
    );
    let second = expand_registered_read_operations(
        &native.case.connection,
        native.case.root.path(),
        &selected,
        first.continuation.as_ref().unwrap(),
        NATIVE_OPERATION_PAGE_BYTES,
        &cancel,
    )
    .unwrap();
    assert_eq!(
        second.continuation.as_ref().unwrap().next_start,
        2 * NATIVE_OPERATION_PAGE_BYTES
    );
    let mut changed = cursor.clone();
    changed.selected.sha256 = canonical_identity_digest("other-selected-plan", &selected).unwrap();
    assert!(matches!(
        expand_registered_read_operations(
            &native.case.connection,
            native.case.root.path(),
            &selected,
            &changed,
            NATIVE_OPERATION_PAGE_BYTES,
            &cancel,
        ),
        Err(RegisteredMappingError::Changed)
    ));
    let mut beyond = cursor.clone();
    beyond.next_start = native.size;
    assert!(matches!(
        expand_registered_read_operations(
            &native.case.connection,
            native.case.root.path(),
            &selected,
            &beyond,
            1,
            &cancel,
        ),
        Err(RegisteredMappingError::Changed)
    ));
    assert!(matches!(
        expand_registered_read_operations(
            &native.case.connection,
            native.case.root.path(),
            &selected,
            &cursor,
            NATIVE_OPERATION_PAGE_BYTES + 1,
            &cancel,
        ),
        Err(RegisteredMappingError::Resource(
            source_kernel::resource_budget::ResourceError::Limit {
                resource: domain::structure::ResourceKind::Bytes,
                required,
                limit,
            }
        )) if required == NATIVE_OPERATION_PAGE_BYTES + 1 && limit == NATIVE_OPERATION_PAGE_BYTES
    ));
    let parent = &native.parents[0];
    let repo = persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(
        &native.case.connection,
    );
    let (_, mut content) = repo.current(&parent.case_id, &parent.source_id).unwrap();
    content.metadata_identity = Some("replaced-parent-metadata".into());
    content.metadata_identity_status = domain::structure::DigestVerification::Recorded;
    let replacement = repo
        .bind(&parent.case_id, &parent.source_id, &content, true)
        .unwrap();
    assert_ne!(&replacement, parent);
    assert!(expand_registered_read_operations(
        &native.case.connection,
        native.case.root.path(),
        &selected,
        &cursor,
        NATIVE_OPERATION_PAGE_BYTES,
        &cancel,
    )
    .is_err());
}

#[test]
fn modified_native_mapping_or_page_parameters_cannot_select_the_previous_proof() {
    let native = NativeDerived::lv();
    let cancel = AtomicBool::new(false);
    let range = ByteRange::new(0, native.size).unwrap();
    for parameter in ["mapping", "page_bytes"] {
        let (access, _) = trace::access(&native, &[range], &cancel);
        let demand = access.demand().clone();
        let mut selected = access.operation_plan().unwrap().clone();
        let ReadOperation::NativeRange {
            mapping,
            page_bytes,
            ..
        } = &mut selected.operations[0].operation
        else {
            unreachable!()
        };
        match parameter {
            "mapping" => {
                mapping.mapping_sha256 =
                    canonical_identity_digest("changed-mapping", &native.capture()).unwrap()
            }
            "page_bytes" => *page_bytes /= 2,
            _ => unreachable!(),
        }
        let error = plan_registered_access_with_plan(
            &native.case.connection,
            native.case.root.path(),
            RegisteredAccessRequest {
                demand,
                file_id: None,
            },
            &selected,
            &cancel,
        )
        .err()
        .unwrap();
        let evidence_access::structure_access::TargetAccessError::Io(error) = error else {
            panic!("modified selected plan must return its precise mapping error")
        };
        let error = error
            .get_ref()
            .and_then(|cause| cause.downcast_ref::<RegisteredMappingError>())
            .unwrap();
        match parameter {
            "mapping" => assert!(matches!(error, RegisteredMappingError::Changed)),
            "page_bytes" => assert!(matches!(
                error,
                RegisteredMappingError::Operation(
                    domain::structure::OperationModelError::InvalidNativeRange
                )
            )),
            _ => unreachable!(),
        }
    }
}

#[test]
fn cancelled_deferred_page_does_not_expand_or_read_native_metadata() {
    let native = NativeDerived::md();
    let cancel = AtomicBool::new(false);
    let range = ByteRange::new(0, native.size).unwrap();
    let (access, binding) = trace::access(&native, &[range], &cancel);
    let observer = Arc::new(trace::TraceObserver::new(binding));
    let mut view = open_verified_view(access, &cancel).unwrap();
    let bound = view.bind_operation_trace(observer.clone()).unwrap();
    assert!(bound);
    cancel.store(true, std::sync::atomic::Ordering::Release);
    let error = view.read_exact(&mut [0; 32]).unwrap_err();
    assert!(matches!(
        error
            .get_ref()
            .and_then(|cause| cause
                .downcast_ref::<source_kernel::source_runtime::range_view::RangeReadError>()),
        Some(source_kernel::source_runtime::range_view::RangeReadError::Cancelled)
    ));
    assert!(observer.events().is_empty());
    assert!(observer.plans.lock().unwrap().is_empty());
}

#[test]
fn changed_selected_plan_cannot_produce_a_successful_receipt() {
    let native = NativeDerived::md();
    let cancel = AtomicBool::new(false);
    let selected = plan_registered_read_operations(
        &native.case.connection,
        native.case.root.path(),
        &native.capture().source,
        sealed::whole_range(native.size),
        &cancel,
    )
    .unwrap();
    let mut changed = selected.clone();
    let ReadOperation::NativeRange { page_bytes, .. } = &mut changed.operations[0].operation else {
        unreachable!()
    };
    *page_bytes /= 2;
    let attempt = domain::structure::StructureAttemptRef {
        attempt_id: uuid::Uuid::new_v4().to_string(),
        owner: "changed-plan-owner".into(),
    };
    let batch = sealed::batch(native.case.root.path(), &attempt);
    let error = evidence_access::structure_access::verify_registered_access_with_plan(
        &native.case.connection,
        native.case.root.path(),
        RegisteredAccessRequest {
            demand: sealed::demand(&native.capture().source, native.size, &attempt),
            file_id: None,
        },
        &changed,
        &batch,
        "sealed-native-range/1",
        Some(native.expected),
        false,
        &cancel,
    )
    .err()
    .unwrap();
    assert!(matches!(
        error,
        evidence_access::structure_access::TargetAccessError::Io(_)
    ));
    assert_eq!(batch.stats().unwrap().verified_bytes, 0);
}

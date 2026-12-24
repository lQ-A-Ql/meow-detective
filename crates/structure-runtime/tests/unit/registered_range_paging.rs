use crate::structure_runtime::{
    frontier::CapabilityIndex, registered_registry, registered_source_seed, source_scope_id,
    BindingContext, BindingDecision, SourceBindingQueries,
};
use domain::structure::{canonical_identity, ByteRange, TargetSelector};
use persistence_sqlite::CaseReadAccess as _;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::atomic::AtomicBool,
};

#[test]
fn raw_binding_cursor_preserves_selected_targets_across_other_views_and_byte_pages() {
    let fixture = super::fixture::Fixture::new();
    let capture = fixture.source("cursor-raw", b"actual registered range bytes");
    let other = fixture.source("cursor-other", b"another actual source");
    let mut request = fixture.request(vec![capture.clone(), other.clone()]);
    let view = canonical_identity("registered-source-view-v1", &capture).unwrap();
    let other_view = canonical_identity("registered-source-view-v1", &other).unwrap();
    request.targets = (0..6)
        .map(|index| TargetSelector::Block {
            view_id: if index % 2 == 0 {
                view.clone()
            } else {
                other_view.clone()
            },
            range: ByteRange::new(index, 1).unwrap(),
        })
        .collect();
    let selected: BTreeSet<_> = [2usize, 4]
        .into_iter()
        .map(|index| request.targets[index].identity().unwrap())
        .collect();
    let seed = registered_source_seed(
        &fixture.connection,
        &capture,
        &source_scope_id(&request).unwrap(),
    )
    .unwrap();
    let admitted = BTreeMap::from([(
        canonical_identity("source-capture-v1", &capture).unwrap(),
        capture,
    )]);
    let capabilities = CapabilityIndex::new(8).unwrap();
    let cancel = AtomicBool::new(false);
    let owner = super::runs::running(
        &fixture.connection,
        &request,
        "cursor-run",
        "attempt",
        "owner",
    );
    let queries = SourceBindingQueries {
        connection: fixture.connection.read(),
        case_root: fixture.root.path(),
        owner: &owner,
        cancel: &cancel,
        settling_inventory: false,
        target_ids: &selected,
    };
    let registry = registered_registry().unwrap();
    let operation = registry
        .get("registered-source", "verify-captured-range")
        .unwrap();
    let initial = operation
        .bind_page(
            &BindingContext {
                request: &request,
                changed: &seed,
                capabilities: &capabilities,
                admitted_captures: &admitted,
                source_queries: Some(&queries),
            },
            0,
            1,
        )
        .unwrap();
    let BindingDecision::Bound(initial_work) = initial.decision else {
        panic!("registered binding")
    };
    let size = serde_json::to_vec(&initial_work[0]).unwrap().len();
    request.resource_policy.page_bytes = size as u64 + 32;
    let context = BindingContext {
        request: &request,
        changed: &seed,
        capabilities: &capabilities,
        admitted_captures: &admitted,
        source_queries: Some(&queries),
    };
    let first = operation.bind_page(&context, 0, 8).unwrap();
    assert_eq!(first.next_position, Some(4));
    let BindingDecision::Bound(mut definitions) = first.decision else {
        panic!("first actual page")
    };
    assert_eq!(definitions.len(), 1);
    let second = operation.bind_page(&context, 4, 8).unwrap();
    assert_eq!(second.next_position, None);
    let BindingDecision::Bound(work) = second.decision else {
        panic!("second actual page")
    };
    definitions.extend(work);
    assert_eq!(
        definitions
            .iter()
            .map(|work| work.subject.target().unwrap().identity().unwrap())
            .collect::<BTreeSet<_>>(),
        selected
    );
}

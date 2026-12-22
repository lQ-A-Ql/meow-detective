use crate::{fixture, layers};

use std::{collections::BTreeSet, sync::atomic::AtomicBool};

use domain::structure::{
    NamespaceOrdering, NamespaceQuery, SourceRevisionRef, StructureAttemptRef,
};
use source_kernel::source_runtime::FILE_NAMESPACE_ORDERING_ID;
use source_kernel::source_runtime::FILE_NAMESPACE_PROJECTION;
use structure_runtime::structure_runtime::{NamespaceRun, NamespaceRunMode, NamespaceRunRequest};

fn request(fixture: &fixture::Fixture, source: SourceRevisionRef) -> NamespaceRunRequest {
    let (_, content) =
        persistence_sqlite::repositories::SourceRevisionRepo::new(&fixture.connection)
            .current(&source.case_id, &source.source_id)
            .unwrap();
    let policy = fixture
        .request(vec![domain::structure::SourceCaptureRef::new(
            source.clone(),
            content.acquisition_id,
        )
        .unwrap()])
        .resource_policy;
    NamespaceRunRequest {
        source,
        query: NamespaceQuery {
            filters: BTreeSet::new(),
            fields: BTreeSet::from([FILE_NAMESPACE_PROJECTION.into()]),
            ordering: NamespaceOrdering::Native {
                ordering_id: FILE_NAMESPACE_ORDERING_ID.into(),
            },
            page_size: 1,
            cursor: None,
        },
        root_id: None,
        mode: NamespaceRunMode::Inventory,
        policy,
        run_id: "namespace-run".into(),
        attempt: StructureAttemptRef {
            attempt_id: "attempt".into(),
            owner: "owner".into(),
        },
    }
}

#[test]
fn namespace_pages_commit_resume_and_finish_without_duplicate_objects() {
    let mut fixture = fixture::Fixture::new();
    let unrelated = fixture.source("unrelated", b"independent physical source");
    let source = layers::logical_source(
        &fixture,
        "catalog",
        &[
            ("evidence/a.txt", b"actual file a"),
            ("evidence/b.txt", b"actual file b"),
            ("evidence/c.txt", b"actual file c"),
        ],
    );
    assert_ne!(source.source.source_id, unrelated.source.source_id);
    let cancel = AtomicBool::new(false);
    let run_request = request(&fixture, source.source.clone());
    let mut run =
        NamespaceRun::open(&mut fixture.connection, fixture.root.path(), run_request).unwrap();
    assert!(run
        .advance(&mut fixture.connection, fixture.root.path(), &cancel)
        .unwrap());
    let report = run.report();
    assert_eq!(report.checkpoint.verified_objects, 1);
    assert_eq!(report.checkpoint.next_page, 1);
    let original = report.last_output.unwrap();
    drop(run);
    let resumed_request = request(&fixture, source.source.clone());
    let root = source_kernel::resources::global_pool();
    let mut capacity = root.limits();
    // Leave room for source-scope metadata, but not a second page reservation.
    let page_reservation = resumed_request.policy.page_bytes * 6;
    capacity.bytes = page_reservation + 1024 * 1024;
    assert!(capacity.bytes < 2 * page_reservation);
    let workspace = root.bounded_scope(capacity, None).unwrap();
    let pool = workspace.pool();
    let mut resumed = {
        let _routing = pool.enter();
        let resumed = NamespaceRun::open(
            &mut fixture.connection,
            fixture.root.path(),
            resumed_request,
        )
        .unwrap();
        assert!(pool.snapshot().0.bytes >= page_reservation);
        resumed
    };
    while resumed
        .advance(&mut fixture.connection, fixture.root.path(), &cancel)
        .unwrap()
    {}
    let report = resumed.report();
    assert!(report.checkpoint.eof);
    assert_eq!(report.checkpoint.verified_objects, 3);
    assert_eq!(report.checkpoint.next_page, 3);
    let stored = persistence_source::analysis_results::read_analysis_result(
        fixture.root.path(),
        &source.source,
        &original.receipt_id,
    )
    .unwrap();
    assert_eq!(stored.output["nextOrdinal"], 1);
    drop(resumed);
    assert_eq!(report.checkpoint.verified_objects, 3);
}

#[test]
fn cancellation_retains_the_last_committed_page_and_resumes_from_its_receipt() {
    let mut fixture = fixture::Fixture::new();
    let unrelated = fixture.source("unrelated", b"independent physical source");
    let source = layers::logical_source(&fixture, "catalog", &[("a", b"first"), ("b", b"second")]);
    assert_ne!(source.source, unrelated.source);
    let run_request = request(&fixture, source.source.clone());
    let mut run =
        NamespaceRun::open(&mut fixture.connection, fixture.root.path(), run_request).unwrap();
    run.advance(
        &mut fixture.connection,
        fixture.root.path(),
        &AtomicBool::new(false),
    )
    .unwrap();
    let prior = run.report().checkpoint;
    assert!(run
        .advance(
            &mut fixture.connection,
            fixture.root.path(),
            &AtomicBool::new(true)
        )
        .is_err());
    assert_eq!(prior, run.report().checkpoint);
    drop(run);
    let resumed_request = request(&fixture, source.source);
    let mut resumed = NamespaceRun::open(
        &mut fixture.connection,
        fixture.root.path(),
        resumed_request,
    )
    .unwrap();
    while resumed
        .advance(
            &mut fixture.connection,
            fixture.root.path(),
            &AtomicBool::new(false),
        )
        .unwrap()
    {}
    assert_eq!(resumed.report().checkpoint.verified_objects, 2);
}

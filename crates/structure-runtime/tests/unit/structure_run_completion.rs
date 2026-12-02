#[path = "../support/structure_runtime_fixture.rs"]
mod fixture;

use std::sync::{atomic::AtomicBool, Arc};

use domain::structure::{RunState, StructureSubmission};
use persistence_sqlite::repositories::structure_run_repo::{RunPageRequest, StructureRunRepo};

use super::{commit_report, finish_outcome};
use crate::structure_run_service::submit_structure_run;
use crate::structure_runtime::{
    registered_registry, registered_source_seed, run, source_scope_id, RuntimeStart,
};
use fixture::Fixture;

#[test]
fn a_revoked_input_prevents_atomic_report_publication_and_preserves_retry_state() {
    let fixture = Fixture::new();
    let request = fixture.request(vec![
        fixture.source("first", b"first real source"),
        fixture.source("second", b"second real source"),
    ]);
    let creation = submit_structure_run(
        &fixture.connection,
        &fixture.case_id,
        &StructureSubmission::from_registered(&request).unwrap(),
        "atomic-report",
        None,
    )
    .unwrap();
    let owner = &creation.run.registration.owner;
    let repository = StructureRunRepo::new(&fixture.connection);
    let scope_id = source_scope_id(&request).unwrap();
    let seeds = request
        .source_scope
        .iter()
        .map(|capture| registered_source_seed(&fixture.connection, capture, &scope_id).unwrap())
        .collect();
    repository
        .transition(owner, RunState::Queued, RunState::Running)
        .unwrap();
    let registry = registered_registry().unwrap();
    let activity_run_id = owner.activity_run_id().unwrap();
    let report = run(
        RuntimeStart {
            connection: &fixture.connection,
            case_root: fixture.root.path(),
            request: &request,
            registry: &registry,
            run_id: &activity_run_id,
            attempt_id: &owner.attempt_id,
            owner_id: &owner.owner_id,
            cancel: &Arc::new(AtomicBool::new(false)),
        },
        seeds,
        vec![],
    )
    .unwrap();
    assert_eq!(report.target_results.len(), 2);
    assert_eq!(report.revocation_witnesses.len(), 4);
    assert!(report
        .revocation_witnesses
        .values()
        .all(|witnesses| !witnesses.is_empty()
            && witnesses.iter().all(|witness| witness.validate().is_ok())));
    source_kernel::source_runtime::lease::invalidate_source(&fixture.case_id.0, "second");
    assert!(report
        .revocation_witnesses
        .values()
        .flatten()
        .any(|witness| witness.validate().is_err()));
    let outcome = commit_report(
        &fixture.connection,
        fixture.root.path(),
        owner,
        &report,
        false,
    );
    assert!(finish_outcome(&fixture.connection, owner, outcome).is_err());
    assert!(fixture.connection.is_autocommit());
    assert_eq!(
        repository.get(&owner.key).unwrap().unwrap().state,
        RunState::Interrupted
    );
    assert!(repository
        .list_targets(&owner.key, &owner.attempt_id, RunPageRequest::default())
        .unwrap()
        .entries
        .is_empty());
}

#[test]
fn a_group_commit_fence_checks_every_input_and_releases_the_connection_hook() {
    let fixture = Fixture::new();
    let request = fixture.request(vec![
        fixture.source("first", b"first evidence"),
        fixture.source("second", b"second evidence"),
    ]);
    let values = request
        .source_scope
        .iter()
        .map(|capture| {
            evidence_access::structure_access::acquire_registered_scope(
                &fixture.connection,
                fixture.root.path(),
                &capture.source,
            )
            .unwrap()
        })
        .collect::<Vec<_>>();
    let fence = source_kernel::source_runtime::lease::SourcePublicationFence::for_read_scopes(
        &fixture.connection,
        &values,
    )
    .unwrap();
    fixture
        .connection
        .execute_batch("BEGIN IMMEDIATE; UPDATE cases SET name='not committed'")
        .unwrap();
    source_kernel::source_runtime::lease::invalidate_source(&fixture.case_id.0, "second");
    assert!(fixture.connection.execute_batch("COMMIT").is_err());
    assert!(fixture.connection.is_autocommit());
    let name: String = fixture
        .connection
        .query_row("SELECT name FROM cases", [], |row| row.get(0))
        .unwrap();
    assert_eq!(name, "Structure runtime");
    drop(fence);
    fixture
        .connection
        .execute_batch("BEGIN IMMEDIATE; UPDATE cases SET name='committed'; COMMIT")
        .unwrap();
}

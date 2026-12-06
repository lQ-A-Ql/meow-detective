#[path = "../support/structure_runtime_fixture.rs"]
mod fixture;

#[path = "structure_window_availability.rs"]
mod window_availability;

use std::sync::{atomic::AtomicBool, Arc};

use domain::structure::{RunOwner, RunState, StructureRequest, StructureSubmission, TargetStatus};
use persistence_sqlite::repositories::structure_run_repo::{RunPageRequest, StructureRunRepo};
use source_kernel::resource_budget::{global_pool, ResourceError, Resources};

use super::{commit_report, finish_outcome};
use crate::structure_run_service::submit_structure_run;
use crate::structure_runtime::{
    registered_registry, registered_source_seed, run, source_scope_id, RuntimeReport, RuntimeStart,
};
use fixture::Fixture;

fn execute_report(
    fixture: &Fixture,
    request: &StructureRequest,
    key: &str,
) -> (RunOwner, RuntimeReport) {
    let submission = StructureSubmission::from_registered(request).unwrap();
    let creation = submit_structure_run(
        &fixture.connection,
        &fixture.case_id,
        &submission,
        key,
        None,
    )
    .unwrap();
    let submission: StructureSubmission =
        serde_json::from_value(creation.run.registration.request.payload).unwrap();
    let owner = creation.run.registration.owner;
    let repository = StructureRunRepo::new(&fixture.connection);
    let scope_id = source_scope_id(request).unwrap();
    let seeds = request
        .source_scope
        .iter()
        .map(|capture| registered_source_seed(&fixture.connection, capture, &scope_id).unwrap())
        .collect();
    repository
        .transition(&owner, RunState::Queued, RunState::Running)
        .unwrap();
    let registry = registered_registry().unwrap();
    let report = run(
        RuntimeStart {
            connection: &fixture.connection,
            case_root: fixture.root.path(),
            request,
            registry: &registry,
            owner: &owner,
            submission: &submission,
            cancel: &Arc::new(AtomicBool::new(false)),
        },
        seeds,
        vec![],
    )
    .unwrap();
    (owner, report)
}

#[test]
fn a_revoked_input_prevents_atomic_report_publication_and_preserves_retry_state() {
    let fixture = Fixture::new();
    let request = fixture.request(vec![
        fixture.source("first", b"first real source"),
        fixture.source("second", b"second real source"),
    ]);
    let (owner, report) = execute_report(&fixture, &request, "atomic-report");
    let repository = StructureRunRepo::new(&fixture.connection);
    assert_eq!(report.target_results.len(), 2);
    assert_eq!(report.publication_guards.len(), 2);
    assert!(report
        .publication_guards
        .values()
        .all(|scope| scope.validate_full().is_ok()));
    source_kernel::source_runtime::lease::invalidate_source(&fixture.case_id.0, "second");
    assert!(report
        .publication_guards
        .values()
        .any(|scope| scope.validate_full().is_err()));
    let outcome = commit_report(
        &fixture.connection,
        &owner,
        &StructureSubmission::from_registered(&request).unwrap(),
        &report,
        false,
    );
    assert!(finish_outcome(&fixture.connection, &owner, outcome).is_err());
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
fn expired_resource_deadline_does_not_block_publication_of_completed_real_reads() {
    let fixture = Fixture::new();
    let request = fixture.request(vec![fixture.source("deadline", b"real RAW before expiry")]);
    let (owner, report) = execute_report(&fixture, &request, "expired-publication");
    assert_eq!(report.target_results.len(), 1);
    assert_eq!(report.target_results[0].status, TargetStatus::Verified);
    assert!(!report.target_results[0].evidence_ids.is_empty());
    assert!(!report.publication_guards.is_empty());

    let expired = global_pool()
        .bounded_scope(global_pool().limits(), Some(0))
        .unwrap();
    let _resource_scope = expired.pool().enter();
    assert!(matches!(
        global_pool().acquire(
            Resources {
                bytes: 1,
                ..Default::default()
            },
            None,
        ),
        Err(ResourceError::DeadlineExceeded)
    ));

    assert_eq!(
        commit_report(
            &fixture.connection,
            &owner,
            &StructureSubmission::from_registered(&request).unwrap(),
            &report,
            false,
        )
        .unwrap(),
        RunState::Succeeded
    );
    assert!(fixture.connection.is_autocommit());
    let repository = StructureRunRepo::new(&fixture.connection);
    assert_eq!(
        repository.get(&owner.key).unwrap().unwrap().state,
        RunState::Succeeded
    );
    let targets = repository
        .list_targets(&owner.key, &owner.attempt_id, RunPageRequest::default())
        .unwrap();
    assert!(targets.next_cursor.is_none());
    assert_eq!(targets.entries, report.target_results);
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
    let fence = source_kernel::source_runtime::lease::SourcePublicationFence::for_guards(
        &fixture.connection,
        values.into_iter().map(Into::into).collect(),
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

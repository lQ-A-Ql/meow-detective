use persistence_sqlite::test_fixtures as runtime;
use persistence_sqlite::DbError;
#[path = "../support/structure_runtime_fixture.rs"]
mod fixture;

#[path = "structure_window_availability.rs"]
mod window_availability;

#[path = "structure_run_failure_completion.rs"]
mod failure_completion;

use std::sync::{atomic::AtomicBool, Arc};

use domain::structure::{RunOwner, RunState, StructureRequest, StructureSubmission, TargetStatus};
use persistence_sqlite::repositories::RunPageRequest;
use persistence_sqlite::repositories::StructureRunRepo;
use source_kernel::resources::global_pool;
use source_kernel::resources::ResourceError;
use source_kernel::resources::Resources;

use super::{commit_report, finish_outcome};
use crate::structure_run_service::submit_structure_run;
use crate::structure_runtime::{
    registered_registry, registered_source_seed, run, source_scope_id, RuntimeReport, RuntimeStart,
};
use fixture::Fixture;

fn execute_report(
    fixture: &mut Fixture,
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
    let scope_id = source_scope_id(request).unwrap();
    let seeds = request
        .source_scope
        .iter()
        .map(|capture| registered_source_seed(&fixture.connection, capture, &scope_id).unwrap())
        .collect();
    StructureRunRepo::new(&fixture.connection)
        .transition(&owner, RunState::Queued, RunState::Running)
        .unwrap();
    let registry = registered_registry().unwrap();
    let report = run(
        RuntimeStart {
            connection: &mut fixture.connection,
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
    let mut fixture = Fixture::new();
    let request = fixture.request(vec![
        fixture.source("first", b"first real source"),
        fixture.source("second", b"second real source"),
    ]);
    let (owner, report) = execute_report(&mut fixture, &request, "atomic-report");
    assert_eq!(report.target_results.len(), 2);
    assert_eq!(report.publication_guards.len(), 2);
    assert!(report
        .publication_guards
        .values()
        .all(|scope| scope.validate().is_ok()));
    source_kernel::source_runtime::invalidate_source(&fixture.case_id.0, "second");
    assert!(report
        .publication_guards
        .values()
        .any(|scope| scope.validate().is_err()));
    let outcome = commit_report(
        &mut fixture.connection,
        &owner,
        &StructureSubmission::from_registered(&request).unwrap(),
        &report,
        false,
    );
    assert!(finish_outcome(&mut fixture.connection, &owner, outcome).is_err());
    assert!(!fixture.connection.in_transaction());
    assert_eq!(
        StructureRunRepo::new(&fixture.connection)
            .get(&owner.key)
            .unwrap()
            .unwrap()
            .state,
        RunState::Interrupted
    );
    assert!(StructureRunRepo::new(&fixture.connection)
        .list_targets(&owner.key, &owner.attempt_id, RunPageRequest::default())
        .unwrap()
        .entries
        .is_empty());
}

#[test]
fn expired_resource_deadline_does_not_block_publication_of_completed_real_reads() {
    let mut fixture = Fixture::new();
    let request = fixture.request(vec![fixture.source("deadline", b"real RAW before expiry")]);
    let (owner, report) = execute_report(&mut fixture, &request, "expired-publication");
    assert_eq!(report.target_results.len(), 1);
    assert_eq!(report.target_results[0].status, TargetStatus::Verified);
    assert!(!report.target_results[0].evidence_ids.is_empty());
    assert!(!report.publication_guards.is_empty());

    let expired = global_pool()
        .bounded_scope(global_pool().limits(), Some(0))
        .unwrap();
    let _resource_scope = expired.pool().enter();
    assert!(matches!(
        global_pool().try_acquire(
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
            &mut fixture.connection,
            &owner,
            &StructureSubmission::from_registered(&request).unwrap(),
            &report,
            false,
        )
        .unwrap(),
        RunState::Succeeded
    );
    assert!(!fixture.connection.in_transaction());
    assert_eq!(
        StructureRunRepo::new(&fixture.connection)
            .get(&owner.key)
            .unwrap()
            .unwrap()
            .state,
        RunState::Succeeded
    );
    let targets = StructureRunRepo::new(&fixture.connection)
        .list_targets(&owner.key, &owner.attempt_id, RunPageRequest::default())
        .unwrap();
    assert!(targets.next_cursor.is_none());
    assert_eq!(targets.entries, report.target_results);
}

#[test]
fn a_group_commit_fence_checks_every_input_and_releases_the_connection_hook() {
    let mut fixture = Fixture::new();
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
    let outcome: Result<(), DbError> =
        source_kernel::source_runtime::SourcePublicationFence::with_case_guards(
            &mut fixture.connection,
            values.into_iter().map(Into::into).collect(),
            |session| {
                session.with_immediate_tx(|transaction| {
                    runtime::set_case_name(transaction, &fixture.case_id.0, "not committed")?;
                    source_kernel::source_runtime::invalidate_source(&fixture.case_id.0, "second");
                    Ok(())
                })
            },
        );
    assert!(outcome.is_err());
    assert!(!fixture.connection.in_transaction());
    let name = persistence_sqlite::repositories::CaseRepo::new(&fixture.connection)
        .find_by_id(&fixture.case_id)
        .unwrap()
        .unwrap()
        .name;
    assert_eq!(name, "Structure runtime");
    fixture
        .connection
        .with_immediate_tx(|transaction| {
            runtime::set_case_name(transaction, &fixture.case_id.0, "committed")
        })
        .unwrap();
}

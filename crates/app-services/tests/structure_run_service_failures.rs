#[path = "../../structure-runtime/tests/support/structure_runtime_fixture.rs"]
mod fixture;

use std::sync::{atomic::AtomicBool, Arc};

use app_services::structure_run_capabilities::StructureRunCapabilityPort;
use domain::structure::{
    AcquisitionId, ByteRange, ConflictReason, RunState, SourceRevisionContent, StructureInputRef,
    StructureIntakeRef, StructureSubmission, TargetFailure, TargetSelector, TargetStatus,
};
use persistence_sqlite::repositories::{
    source_revision_repo::SourceRevisionRepo,
    structure_intake_repo::{StructureIntakeRecord, StructureIntakeRepo},
    structure_run_repo::{RunPageRequest, StructureRunRepo},
};
use structure_runtime::structure_run_service::{
    execute_structure_run, submit_structure_run, StructureRunExecution,
};
use structure_runtime::structure_runtime::{registered_source_seed, source_scope_id};

use fixture::Fixture;

#[test]
fn a_replaced_revision_is_conflicted_while_replay_and_an_independent_target_remain_valid() {
    let fixture = Fixture::new();
    let changed = fixture.source("replaced", b"captured original");
    let request = fixture.request(vec![
        changed.clone(),
        fixture.source("independent", b"read this independent source"),
    ]);
    let submission = StructureSubmission::from_registered(&request).unwrap();
    let creation = submit_structure_run(
        &fixture.connection,
        &fixture.case_id,
        &submission,
        "replaced-source",
        None,
    )
    .unwrap();
    let path = fixture.root.path().join("replaced.raw");
    std::fs::write(&path, b"replacement input").unwrap();
    let observed = evidence_access::source_runtime::content::capture(
        &path,
        &domain::DataSourceKind::Raw,
        &AtomicBool::new(false),
    )
    .unwrap();
    let current = SourceRevisionRepo::new(&fixture.connection)
        .bind(
            &fixture.case_id.0,
            &changed.source.source_id,
            &SourceRevisionContent::captured(
                changed.acquisition_id,
                observed.logical_size,
                None,
                observed.logical_sha256,
            ),
            true,
        )
        .unwrap();
    assert!(current.revision > changed.source.revision);
    let replay = submit_structure_run(
        &fixture.connection,
        &fixture.case_id,
        &submission,
        "replaced-source",
        None,
    )
    .unwrap();
    assert!(!replay.created);
    assert_eq!(replay.run, creation.run);
    let owner = &creation.run.registration.owner;
    assert_eq!(
        execute_structure_run(StructureRunExecution {
            connection: &fixture.connection,
            case_root: fixture.root.path(),
            active_case_id: &fixture.case_id,
            owner,
            cancel: &Arc::new(AtomicBool::new(false)),
            capabilities: &StructureRunCapabilityPort::ordinary(),
        })
        .unwrap(),
        RunState::Partial
    );
    let targets = StructureRunRepo::new(&fixture.connection)
        .list_targets(&owner.key, &owner.attempt_id, RunPageRequest::default())
        .unwrap();
    assert_eq!(targets.entries.len(), 2);
    let changed = targets
        .entries
        .iter()
        .find(|target| target.status == TargetStatus::Conflicted)
        .unwrap();
    assert_eq!(
        changed.error,
        Some(TargetFailure::Conflicted {
            reason: ConflictReason::InputChanged
        })
    );
    assert_eq!(
        targets
            .entries
            .iter()
            .filter(|target| target.status == TargetStatus::Verified)
            .count(),
        1
    );
}

#[test]
fn unreadable_input_has_a_failed_target_and_independent_actual_bytes_are_published() {
    let fixture = Fixture::new();
    let request = fixture.request(vec![
        fixture.source("unavailable", b"unavailable input"),
        fixture.source("readable", b"independent real evidence"),
    ]);
    let creation = submit_structure_run(
        &fixture.connection,
        &fixture.case_id,
        &StructureSubmission::from_registered(&request).unwrap(),
        "independent-failure",
        None,
    )
    .unwrap();
    std::fs::remove_file(fixture.root.path().join("unavailable.raw")).unwrap();
    assert_eq!(
        execute_structure_run(StructureRunExecution {
            connection: &fixture.connection,
            case_root: fixture.root.path(),
            active_case_id: &fixture.case_id,
            owner: &creation.run.registration.owner,
            cancel: &Arc::new(AtomicBool::new(false)),
            capabilities: &StructureRunCapabilityPort::ordinary(),
        })
        .unwrap(),
        RunState::Partial
    );
    let owner = &creation.run.registration.owner;
    let targets = StructureRunRepo::new(&fixture.connection)
        .list_targets(&owner.key, &owner.attempt_id, RunPageRequest::default())
        .unwrap();
    assert_eq!(targets.entries.len(), 2);
    assert_eq!(
        targets
            .entries
            .iter()
            .filter(|target| target.status == TargetStatus::Verified)
            .count(),
        1
    );
    let failed = targets
        .entries
        .iter()
        .find(|target| target.status == TargetStatus::Failed)
        .unwrap();
    assert_eq!(failed.error, Some(TargetFailure::IoUnavailable));
    assert!(failed.evidence_ids.is_empty());
}

#[test]
fn automatic_inventory_target_and_explicit_target_share_one_persisted_outcome() {
    let fixture = Fixture::new();
    let selected = fixture.source("selected", b"selected source");
    let unreadable = fixture.source("unavailable", b"missing source");
    let mut request = fixture.request(vec![selected.clone(), unreadable]);
    let seed = registered_source_seed(
        &fixture.connection,
        &selected,
        &source_scope_id(&request).unwrap(),
    )
    .unwrap();
    request.targets.push(TargetSelector::Block {
        view_id: seed.capability.view_id,
        range: ByteRange::new(0, 4).unwrap(),
    });
    let creation = submit_structure_run(
        &fixture.connection,
        &fixture.case_id,
        &StructureSubmission::from_registered(&request).unwrap(),
        "automatic-inventory",
        None,
    )
    .unwrap();
    std::fs::remove_file(fixture.root.path().join("unavailable.raw")).unwrap();
    assert_eq!(
        execute_structure_run(StructureRunExecution {
            connection: &fixture.connection,
            case_root: fixture.root.path(),
            active_case_id: &fixture.case_id,
            owner: &creation.run.registration.owner,
            cancel: &Arc::new(AtomicBool::new(false)),
            capabilities: &StructureRunCapabilityPort::ordinary(),
        })
        .unwrap(),
        RunState::Partial
    );
    assert_eq!(
        StructureRunRepo::new(&fixture.connection)
            .get(creation.run.key())
            .unwrap()
            .unwrap()
            .state,
        RunState::Partial
    );
}

#[test]
fn queued_pending_and_failed_intakes_can_be_cancelled_without_opening_sources() {
    let fixture = Fixture::new();
    let request = fixture.request(vec![fixture.source("template", b"template bytes")]);
    for failed in [false, true] {
        let ticket = StructureIntakeRef {
            case_id: fixture.case_id.0.clone(),
            ticket_id: format!("ticket-{failed}"),
            source_id: format!("pending-{failed}"),
            acquisition_id: AcquisitionId::new(format!("acquisition-{failed}")).unwrap(),
        };
        let mut submission = StructureSubmission::from_registered(&request).unwrap();
        submission.inputs = vec![StructureInputRef::Intake {
            intake: ticket.clone(),
        }];
        let intakes = StructureIntakeRepo::new(&fixture.connection);
        intakes
            .insert_pending(
                &StructureIntakeRecord::pending(
                    ticket.clone(),
                    submission.fingerprint().unwrap(),
                    serde_json::json!({"kind":"raw","authorization":"pending"}).to_string(),
                )
                .unwrap(),
            )
            .unwrap();
        if failed {
            assert!(intakes
                .claim(&ticket.case_id, &ticket.ticket_id, "freeze-owner")
                .unwrap());
            intakes
                .fail(
                    &ticket.case_id,
                    &ticket.ticket_id,
                    "freeze-owner",
                    &TargetFailure::IoUnavailable,
                )
                .unwrap();
        }
        let creation = submit_structure_run(
            &fixture.connection,
            &fixture.case_id,
            &submission,
            &format!("cancel-{failed}"),
            None,
        )
        .unwrap();
        assert_eq!(
            execute_structure_run(StructureRunExecution {
                connection: &fixture.connection,
                case_root: fixture.root.path(),
                active_case_id: &fixture.case_id,
                owner: &creation.run.registration.owner,
                cancel: &Arc::new(AtomicBool::new(true)),
                capabilities: &StructureRunCapabilityPort::ordinary(),
            })
            .unwrap(),
            RunState::Cancelled
        );
    }
}

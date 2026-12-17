use domain::structure::{CapabilityIntegrity, CapabilityRef};
use persistence_sqlite::{
    repositories::{EvidenceLineageRepo, LineagePageRequest},
    test_fixtures::measure_run_operations,
};

use super::*;

#[test]
fn window_pages_keep_the_original_sequence_boundary_across_later_checkpoints() {
    let mut connection = setup();
    let owner = running(&connection);
    let registration = activity(&owner, "window-view", BTreeSet::new());
    let work = &registration.activity.work_key;
    let repository = StructureRunRepo::new(&connection);
    repository
        .register_activities(&owner, std::slice::from_ref(&registration))
        .unwrap();
    repository
        .save_checkpoint(&owner, work, &capability_checkpoint(0))
        .unwrap();
    repository
        .transition_activity(
            &owner,
            RunActivityUpdate {
                work_key: work,
                expected: ActivityState::Pending,
                next: ActivityState::Blocked,
                receipt: None,
                failure: Some(&TargetFailure::RequiredDependencyFailed),
            },
        )
        .unwrap();
    let append = |connection: &mut CaseWriteSession, position| {
        connection
            .with_immediate_tx(|transaction| -> Result<(), RunRepoError> {
                StructureRunRepo::new(transaction).record_window_output_in_transaction(
                    &owner,
                    work,
                    &json!({"position":position}),
                )?;
                Ok(())
            })
            .unwrap();
    };
    let page = |connection: &CaseWriteSession, cursor| {
        StructureRunRepo::new(connection)
            .list_window_outputs(
                &owner.key,
                &owner.attempt_id,
                RunPageRequest {
                    limit: 1,
                    cursor,
                    ..Default::default()
                },
            )
            .unwrap()
    };
    append(&mut connection, 1);
    append(&mut connection, 2);
    let first = page(&connection, None);
    assert_eq!(first.entries, [json!({"position":1})]);
    append(&mut connection, 3);
    let second = page(&connection, Some(first.next_cursor.unwrap()));
    assert_eq!(second.high_water, first.high_water);
    assert_eq!(second.entries, [json!({"position":2})]);
    assert!(second.next_cursor.is_none());
    let current = StructureRunRepo::new(&connection)
        .list_window_outputs(&owner.key, &owner.attempt_id, Default::default())
        .unwrap();
    assert_eq!(current.entries.len(), 3);
    assert_eq!(current.entries[2], json!({"position":3}));
}

#[test]
fn capability_publication_is_bounded_and_keeps_roles_on_the_producer() {
    let mut connection = setup();
    let owner = running(&connection);
    let registration = activity(&owner, "role-view", BTreeSet::new());
    let work_key = &registration.activity.work_key;
    StructureRunRepo::new(&connection)
        .register_activities(&owner, std::slice::from_ref(&registration))
        .unwrap();
    let first = capability_checkpoint(0);
    let initial_operations = save_operations(&mut connection, &owner, work_key, &first);
    for position in 1..160 {
        StructureRunRepo::new(&connection)
            .save_checkpoint(&owner, work_key, &capability_checkpoint(position))
            .unwrap();
    }
    let last = capability_checkpoint(160);
    let later_operations = save_operations(&mut connection, &owner, work_key, &last);
    assert!(
        later_operations <= initial_operations + 512,
        "initial={initial_operations}, later={later_operations}"
    );
    let repository = StructureRunRepo::new(&connection);
    let first_id = first.payload["capabilities"][0]["capability"]["id"]
        .as_str()
        .unwrap();
    let original = repository
        .capability_producer(&owner.key, &owner.attempt_id, first_id)
        .unwrap()
        .unwrap();
    let duplicate = RunCheckpoint {
        checkpoint_id: "duplicate-capability".into(),
        payload: first.payload.clone(),
    };
    repository
        .save_checkpoint(&owner, work_key, &duplicate)
        .unwrap();
    assert_eq!(
        repository
            .capability_producer(&owner.key, &owner.attempt_id, first_id)
            .unwrap(),
        Some(original)
    );
    let mut conflicting = duplicate;
    conflicting.checkpoint_id = "conflicting-capability".into();
    conflicting.payload["capabilities"][0]["nativeRoles"] = json!(["foreign-role"]);
    assert!(matches!(
        repository.save_checkpoint(&owner, work_key, &conflicting),
        Err(RunRepoError::Conflict("capability identity"))
    ));
    for position in 0..=160 {
        let checkpoint = capability_checkpoint(position);
        let expected = &checkpoint.payload["capabilities"][0];
        let capability_id = expected["capability"]["id"].as_str().unwrap();
        let producer = repository
            .capability_producer(&owner.key, &owner.attempt_id, capability_id)
            .unwrap()
            .unwrap();
        assert_eq!(producer.checkpoint_id, checkpoint.checkpoint_id);
        assert_eq!(&producer.capability, expected);
    }
    assert!(repository
        .get_checkpoint(
            &owner.key,
            &owner.attempt_id,
            work_key,
            &conflicting.checkpoint_id
        )
        .unwrap()
        .is_none());
}

#[test]
fn projection_recovery_does_not_scan_completed_run_checkpoints() {
    let mut connection = setup();
    let owner = running(&connection);
    let registration = activity(&owner, "recovery-view", BTreeSet::new());
    let work_key = &registration.activity.work_key;
    StructureRunRepo::new(&connection)
        .register_activities(&owner, std::slice::from_ref(&registration))
        .unwrap();
    let initial_operations = recovery_operations(&mut connection, &owner);
    for position in 0..160 {
        StructureRunRepo::new(&connection)
            .save_checkpoint(
                &owner,
                work_key,
                &RunCheckpoint {
                    checkpoint_id: format!("progress-{position}"),
                    payload: json!({"position":position}),
                },
            )
            .unwrap();
    }
    let later_operations = recovery_operations(&mut connection, &owner);
    assert!(
        later_operations <= initial_operations + 512,
        "initial={initial_operations}, later={later_operations}"
    );
}

fn capability_checkpoint(position: u64) -> RunCheckpoint {
    let capability = CapabilityRef::new(
        format!("target-{position}"),
        format!("view-{position}"),
        CapabilityKind::BlockRange,
        1,
        CapabilityIntegrity::Observed,
        requested_coverage(),
    )
    .unwrap();
    RunCheckpoint {
        checkpoint_id: format!("capability-{position}"),
        payload: json!({
            "capabilities":[{
                "scopeId":"approved-scope-a",
                "capability":capability,
                "nativeRoles":["registered-block"],
            }]
        }),
    }
}

fn save_operations(
    connection: &mut CaseWriteSession,
    owner: &RunOwner,
    work_key: &str,
    checkpoint: &RunCheckpoint,
) -> u64 {
    let (saved, operations) = measure_run_operations(connection, |session| {
        StructureRunRepo::new(session).save_checkpoint(owner, work_key, checkpoint)
    })
    .unwrap();
    assert!(saved.unwrap());
    operations
}

fn recovery_operations(connection: &mut CaseWriteSession, owner: &RunOwner) -> u64 {
    let snapshot = EvidenceLineageRepo::new(connection)
        .snapshot(&owner.key.case_id)
        .unwrap();
    let (pending, operations) = measure_run_operations(connection, |session| {
        EvidenceLineageRepo::new(session).recoverable_projections_for_run(
            &owner.key,
            "native-investigation-v1",
            1,
            &snapshot,
            LineagePageRequest {
                limit: 16,
                max_bytes: 4096,
                cursor: None,
            },
        )
    })
    .unwrap();
    let pending = pending.unwrap();
    assert!(pending.items.is_empty());
    assert!(pending.next.is_none());
    operations
}

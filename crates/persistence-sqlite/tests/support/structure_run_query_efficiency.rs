use std::sync::atomic::{AtomicU64, Ordering};

use domain::structure::{CapabilityIntegrity, CapabilityRef};
use persistence_sqlite::repositories::evidence_lineage_repo::{
    EvidenceLineageRepo, LineagePageRequest,
};

use super::*;

#[test]
fn window_pages_keep_the_original_sequence_boundary_across_later_checkpoints() {
    let connection = setup();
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
    let append = |position| {
        let transaction =
            Transaction::new_unchecked(&connection, TransactionBehavior::Immediate).unwrap();
        StructureRunRepo::new(&transaction)
            .record_window_output_in_transaction(&owner, work, &json!({"position":position}))
            .unwrap();
        transaction.commit().unwrap();
    };
    let page = |cursor| {
        repository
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
    append(1);
    append(2);
    let first = page(None);
    assert_eq!(first.entries, [json!({"position":1})]);
    append(3);
    let second = page(Some(first.next_cursor.unwrap()));
    assert_eq!(second.high_water, first.high_water);
    assert_eq!(second.entries, [json!({"position":2})]);
    assert!(second.next_cursor.is_none());
    let current = repository
        .list_window_outputs(&owner.key, &owner.attempt_id, Default::default())
        .unwrap();
    assert_eq!(current.entries.len(), 3);
    assert_eq!(current.entries[2], json!({"position":3}));
}

#[test]
fn capability_role_indexing_is_bounded_by_the_current_checkpoint() {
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
    let (roles, foreign_roles): (u64, u64) = connection
        .query_row(
            "SELECT COUNT(*),COUNT(*) FILTER(WHERE native_role='foreign-role')
             FROM structure_run_capability_roles WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3",
            params![owner.key.case_id, owner.key.run_id, owner.attempt_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(roles, 161);
    assert_eq!(foreign_roles, 0);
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

fn begin_counting(connection: &mut Connection) -> Arc<AtomicU64> {
    let operations = Arc::new(AtomicU64::new(0));
    let counter = operations.clone();
    connection
        .progress_handler(
            1,
            Some(move || {
                counter.fetch_add(1, Ordering::Relaxed);
                false
            }),
        )
        .unwrap();
    operations
}

fn finish_counting(connection: &mut Connection, operations: &AtomicU64) -> u64 {
    connection
        .progress_handler(0, None::<fn() -> bool>)
        .unwrap();
    operations.load(Ordering::Relaxed)
}

fn save_operations(
    connection: &mut Connection,
    owner: &RunOwner,
    work_key: &str,
    checkpoint: &RunCheckpoint,
) -> u64 {
    let operations = begin_counting(connection);
    assert!(StructureRunRepo::new(connection)
        .save_checkpoint(owner, work_key, checkpoint)
        .unwrap());
    finish_counting(connection, &operations)
}

fn recovery_operations(connection: &mut Connection, owner: &RunOwner) -> u64 {
    let snapshot = EvidenceLineageRepo::new(connection)
        .snapshot(&owner.key.case_id)
        .unwrap();
    let operations = begin_counting(connection);
    let pending = EvidenceLineageRepo::new(connection)
        .recoverable_projections_for_run(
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
        .unwrap();
    assert!(pending.items.is_empty());
    assert!(pending.next.is_none());
    finish_counting(connection, &operations)
}

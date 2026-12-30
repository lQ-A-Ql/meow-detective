use super::fixture::Fixture;
use domain::structure::{RunRecoveryCode, RunRecoveryFailure, RunRecoveryStage, RunState};
use persistence_sqlite::repositories::{RunRepoError, StructureLifecycleRepo, StructureRunRepo};

fn issue() -> RunRecoveryFailure {
    RunRecoveryFailure {
        stage: RunRecoveryStage::Publication,
        code: RunRecoveryCode::ResultMissing,
    }
}

#[test]
fn diagnosis_is_transactional_owned_and_idempotently_visible() {
    let mut f = Fixture::new();
    let owner = f.run.registration.owner.clone();
    let before = f.run.event_sequence;
    assert!(StructureRunRepo::new(&f.connection)
        .record_recovery_failure_in_transaction(&owner, RunState::Queued, &issue())
        .is_err());
    let rollback = f
        .connection
        .with_immediate_tx(|tx| -> Result<(), RunRepoError> {
            StructureRunRepo::new(tx).record_recovery_failure_in_transaction(
                &owner,
                RunState::Queued,
                &issue(),
            )?;
            Err(RunRepoError::Invalid("rollback fixture"))
        });
    assert!(rollback.is_err());
    assert!(StructureRunRepo::new(&f.connection)
        .recovery_failure(&owner)
        .unwrap()
        .is_none());
    f.connection
        .with_immediate_tx(|tx| -> Result<(), RunRepoError> {
            let repo = StructureRunRepo::new(tx);
            repo.record_recovery_failure_in_transaction(&owner, RunState::Queued, &issue())?;
            repo.record_recovery_failure_in_transaction(&owner, RunState::Queued, &issue())
        })
        .unwrap();
    let repo = StructureRunRepo::new(&f.connection);
    assert_eq!(repo.recovery_failure(&owner).unwrap(), Some(issue()));
    assert_eq!(
        repo.get(&owner.key).unwrap().unwrap().event_sequence,
        before + 1
    );
    let wrong = f.next("foreign");
    assert!(repo.recovery_failure(&wrong).is_err());
    f.connection
        .with_immediate_tx(|tx| -> Result<(), RunRepoError> {
            let repo = StructureRunRepo::new(tx);
            assert!(repo
                .clear_recovery_failure_in_transaction(&wrong, RunState::Queued)
                .is_err());
            repo.clear_recovery_failure_in_transaction(&owner, RunState::Queued)?;
            repo.clear_recovery_failure_in_transaction(&owner, RunState::Queued)
        })
        .unwrap();
    let repo = StructureRunRepo::new(&f.connection);
    assert!(repo.recovery_failure(&owner).unwrap().is_none());
    assert_eq!(
        repo.get(&owner.key).unwrap().unwrap().event_sequence,
        before + 2
    );
}

#[test]
fn failed_publication_can_only_prepare_its_exact_original_owner_state_and_hash() {
    let f = Fixture::new();
    let owner = &f.run.registration.owner;
    let repo = StructureLifecycleRepo::new(&f.connection);
    let digest = blake3::hash(b"{}").to_string();
    repo.insert_outcome(
        owner,
        RunState::Succeeded,
        "run-outcome-blake3-v2",
        "{}",
        &digest,
    )
    .unwrap();
    repo.prepare_publication(owner, RunState::Succeeded, &digest)
        .unwrap();
    repo.mark_publication_failed(owner, "result_missing", "missing")
        .unwrap();
    assert!(repo
        .prepare_publication(&f.next("foreign"), RunState::Succeeded, &digest)
        .is_err());
    repo.prepare_publication(owner, RunState::Partial, &digest)
        .unwrap();
    repo.prepare_publication(owner, RunState::Succeeded, &"b".repeat(64))
        .unwrap();
    assert_eq!(
        repo.get_publication(owner).unwrap().unwrap().status,
        "failed"
    );
    repo.prepare_publication(owner, RunState::Succeeded, &digest)
        .unwrap();
    assert_eq!(
        repo.get_publication(owner).unwrap().unwrap().status,
        "prepared"
    );
    repo.mark_published(owner, &digest).unwrap();
    repo.prepare_publication(owner, RunState::Succeeded, &digest)
        .unwrap();
    assert_eq!(
        repo.get_publication(owner).unwrap().unwrap().status,
        "published"
    );
}

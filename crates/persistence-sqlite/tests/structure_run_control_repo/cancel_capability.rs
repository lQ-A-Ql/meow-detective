use domain::structure::{RunRecoveryCode, RunRecoveryFailure, RunRecoveryStage, RunState};
use persistence_sqlite::repositories::{
    JobRepo, RunRepoError, StructureRunControlRepo, StructureRunRepo,
};

use super::fixture::Fixture;

fn preparation() -> RunRecoveryFailure {
    RunRecoveryFailure {
        stage: RunRecoveryStage::Preparation,
        code: RunRecoveryCode::ManifestMissing,
    }
}

fn interrupt(fixture: &mut Fixture, issue: Option<&RunRecoveryFailure>) {
    let owner = fixture.run.registration.owner.clone();
    fixture
        .connection
        .with_immediate_tx(|tx| -> Result<(), RunRepoError> {
            let runs = StructureRunRepo::new(tx);
            runs.transition_in_transaction(&owner, RunState::Queued, RunState::Interrupted)?;
            if let Some(issue) = issue {
                runs.record_recovery_failure_in_transaction(&owner, RunState::Interrupted, issue)?;
            }
            JobRepo::new(tx).publish_run_outcome(
                &fixture.job,
                RunState::Interrupted,
                "fixture preparation",
                0,
                0,
                0,
            )?;
            Ok(())
        })
        .unwrap();
}

#[test]
fn only_the_current_empty_unstarted_preparation_attempt_advertises_interrupted_cancel() {
    let mut fixture = Fixture::new();
    let owner = fixture.run.registration.owner.clone();
    assert!(StructureRunControlRepo::new(&fixture.connection)
        .can_cancel_run(&owner)
        .unwrap());
    interrupt(&mut fixture, None);
    assert!(!StructureRunControlRepo::new(&fixture.connection)
        .can_cancel_run(&owner)
        .unwrap());
    fixture
        .connection
        .with_immediate_tx(|tx| {
            StructureRunRepo::new(tx).record_recovery_failure_in_transaction(
                &owner,
                RunState::Interrupted,
                &preparation(),
            )
        })
        .unwrap();
    let controls = StructureRunControlRepo::new(&fixture.connection);
    assert!(controls.can_cancel_run(&owner).unwrap());
    assert!(!controls
        .can_cancel_run(&fixture.next("unknown-attempt"))
        .unwrap());
    fixture
        .connection
        .with_immediate_tx(|tx| {
            StructureRunRepo::new(tx).record_recovery_failure_in_transaction(
                &owner,
                RunState::Interrupted,
                &RunRecoveryFailure {
                    stage: RunRecoveryStage::Publication,
                    code: RunRecoveryCode::ResultMissing,
                },
            )
        })
        .unwrap();
    assert!(!StructureRunControlRepo::new(&fixture.connection)
        .can_cancel_run(&owner)
        .unwrap());
}

#[test]
fn an_executed_job_does_not_advertise_preparation_cancel_or_settle_from_a_stale_capability() {
    let mut fixture = Fixture::new();
    let owner = fixture.run.registration.owner.clone();
    assert!(JobRepo::new(&fixture.connection)
        .start(&fixture.job)
        .unwrap());
    interrupt(&mut fixture, Some(&preparation()));
    assert!(!StructureRunControlRepo::new(&fixture.connection)
        .can_cancel_run(&owner)
        .unwrap());
    let settled = fixture
        .connection
        .with_immediate_tx(|tx| {
            StructureRunControlRepo::new(tx).settle_unstarted_cancel_in_transaction(&owner, true)
        })
        .unwrap();
    assert!(!settled);
    assert_eq!(
        StructureRunRepo::new(&fixture.connection)
            .get(&owner.key)
            .unwrap()
            .unwrap()
            .state,
        RunState::Interrupted
    );
}

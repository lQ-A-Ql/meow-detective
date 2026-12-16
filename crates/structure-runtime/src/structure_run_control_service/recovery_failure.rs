use std::path::Path;

use domain::structure::{RunOwner, RunRecoveryFailure, RunState};
use persistence_sqlite::repositories::{JobRepo, StructureLifecycleRepo, StructureRunRepo};
use persistence_sqlite::CaseWriteSession;

use super::{metadata, Result, StructureRunControlError};

pub(super) fn record(
    connection: &mut CaseWriteSession,
    owner: &RunOwner,
    failure: &RunRecoveryFailure,
) -> Result<()> {
    connection.with_immediate_tx(|transaction| {
        let repository = StructureRunRepo::new(transaction);
        let mut record = repository
            .get(&owner.key)?
            .ok_or(StructureRunControlError::Unavailable)?;
        if record.registration.owner != *owner {
            return Err(StructureRunControlError::Unavailable);
        }
        let job = metadata::job(transaction, &record)?;
        if matches!(record.state, RunState::Queued | RunState::Running) {
            repository.transition_in_transaction(owner, record.state, RunState::Interrupted)?;
            record.state = RunState::Interrupted;
        }
        repository.record_recovery_failure_in_transaction(owner, record.state, failure)?;
        if StructureLifecycleRepo::new(transaction)
            .get_publication(owner)?
            .is_some_and(|publication| publication.status != "published")
        {
            StructureLifecycleRepo::new(transaction).mark_publication_failed(
                owner,
                failure.code.as_str(),
                failure.message(),
            )?;
        }
        JobRepo::new(transaction).publish_run_outcome(
            &job,
            RunState::Interrupted,
            failure.message(),
            0,
            0,
            0,
        )?;
        Ok(())
    })
}

pub(super) fn publish_or_record(
    connection: &mut CaseWriteSession,
    root: &Path,
    owner: &RunOwner,
    job: &domain::JobId,
    state: RunState,
) -> Result<bool> {
    match super::worker::publish(connection, root, owner, job, state) {
        Ok(()) => Ok(true),
        Err(error) => {
            let Some(failure) = super::recovery_errors::publication(&error) else {
                return Err(error);
            };
            record(connection, owner, &failure)?;
            Ok(false)
        }
    }
}

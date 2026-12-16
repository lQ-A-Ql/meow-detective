use std::path::Path;

use domain::structure::{RunOwner, RunRecoveryFailure, RunState};
use persistence_sqlite::CaseWriteSession;

use super::{Result, StructureRunControlError};

pub(super) fn record(
    connection: &mut CaseWriteSession,
    owner: &RunOwner,
    failure: &RunRecoveryFailure,
) -> Result<()> {
    use crate::run_recovery::RecoveryRecordError;
    use persistence_sqlite::repositories::RunRepoError;
    crate::run_recovery::record(connection, owner, failure).map_err(|error| match error {
        RecoveryRecordError::Run(RunRepoError::NotFound | RunRepoError::LostOwner) => {
            StructureRunControlError::Unavailable
        }
        RecoveryRecordError::JobBinding => StructureRunControlError::JobBinding,
        RecoveryRecordError::Run(error) => error.into(),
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

use domain::structure::{RunOwner, RunRecoveryFailure, RunState};
use persistence_sqlite::{
    repositories::{JobRepo, RunRecord, RunRepoError, StructureLifecycleRepo, StructureRunRepo},
    CaseWriteSession, CaseWriteTx, DbError,
};

pub(crate) enum RecoveryRecordError {
    Run(RunRepoError),
    JobBinding,
}

impl From<RunRepoError> for RecoveryRecordError {
    fn from(error: RunRepoError) -> Self {
        Self::Run(error)
    }
}
impl From<DbError> for RecoveryRecordError {
    fn from(error: DbError) -> Self {
        Self::Run(error.into())
    }
}

pub(crate) fn record(
    connection: &mut CaseWriteSession,
    owner: &RunOwner,
    failure: &RunRecoveryFailure,
) -> Result<(), RecoveryRecordError> {
    connection.with_immediate_tx(|transaction| record_in_transaction(transaction, owner, failure))
}

pub(crate) fn record_in_transaction(
    transaction: &CaseWriteTx<'_>,
    owner: &RunOwner,
    failure: &RunRecoveryFailure,
) -> Result<(), RecoveryRecordError> {
    let repository = StructureRunRepo::new(transaction);
    let mut record = require_owner(transaction, owner)?;
    let job = record
        .registration
        .job_id
        .clone()
        .map(domain::JobId)
        .ok_or(RecoveryRecordError::JobBinding)?;
    if JobRepo::new(transaction).find_by_id(&job)?.is_none() {
        return Err(RecoveryRecordError::JobBinding);
    }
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
}

pub(crate) fn require_owner(
    transaction: &CaseWriteTx<'_>,
    owner: &RunOwner,
) -> Result<RunRecord, RunRepoError> {
    let record = StructureRunRepo::new(transaction)
        .get(&owner.key)?
        .ok_or(RunRepoError::NotFound)?;
    if record.registration.owner != *owner {
        return Err(RunRepoError::LostOwner);
    }
    Ok(record)
}

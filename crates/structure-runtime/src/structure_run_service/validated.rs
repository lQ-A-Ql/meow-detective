use domain::structure::{RunKey, RunOwner, RunState, StructureSubmission};
use persistence_sqlite::repositories::RunRecord;
use persistence_sqlite::repositories::StructureRunRepo;
use persistence_sqlite::CaseReadAccess;

use super::{
    StructureRunServiceError, STRUCTURE_ENGINE_VERSION, STRUCTURE_RUN_POLICY,
    STRUCTURE_SUBMISSION_SCHEMA,
};

pub(crate) struct ValidatedRun {
    pub record: RunRecord,
    pub submission: StructureSubmission,
    pub cancellation: Option<source_kernel::task_runtime::TaskCancellationScope>,
}

impl ValidatedRun {
    pub(crate) fn load(
        connection: &(impl CaseReadAccess + ?Sized),
        key: &RunKey,
    ) -> Result<Self, StructureRunServiceError> {
        let runs = StructureRunRepo::new(connection);
        let record = runs
            .get(key)?
            .ok_or(StructureRunServiceError::InvalidRequest)?;
        let owner = &record.registration.owner;
        let attempt = runs
            .get_attempt(key, &owner.attempt_id)?
            .ok_or(StructureRunServiceError::InvalidRequest)?;
        if attempt.owner != *owner
            || attempt.state != record.state
            || attempt.number != record.attempt_number
        {
            return Err(StructureRunServiceError::InvalidRequest);
        }
        let registration = &record.registration;
        if registration.request.schema != STRUCTURE_SUBMISSION_SCHEMA
            || registration.engine_version != STRUCTURE_ENGINE_VERSION
            || registration.policy_version != STRUCTURE_RUN_POLICY
        {
            return Err(StructureRunServiceError::InvalidRequest);
        }
        let submission: StructureSubmission =
            serde_json::from_value(registration.request.payload.clone())?;
        if submission.case_id != owner.key.case_id
            || submission.fingerprint()? != registration.request.request_sha256
        {
            return Err(StructureRunServiceError::InvalidRequest);
        }
        Ok(Self {
            record,
            submission,
            cancellation: None,
        })
    }

    pub(crate) fn require_queued(&self, owner: &RunOwner) -> Result<(), StructureRunServiceError> {
        if self.record.registration.owner != *owner || self.record.state != RunState::Queued {
            return Err(StructureRunServiceError::NotQueued);
        }
        Ok(())
    }
}

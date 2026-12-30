use domain::{
    structure::{RunKey, RunOwner, RunRequestEnvelope, StructureInputRef, StructureSubmission},
    CaseId, DataSourceId,
};
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::RunCreation;
use persistence_sqlite::repositories::RunRegistration;
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::repositories::StructureIntakeRepo;
use persistence_sqlite::repositories::StructureRunRepo;

use super::{
    StructureRunServiceError, STRUCTURE_ENGINE_VERSION, STRUCTURE_RUN_POLICY,
    STRUCTURE_SUBMISSION_SCHEMA,
};

pub fn submit_structure_run(
    connection: &(impl persistence_sqlite::CaseWriteAccess + ?Sized),
    active_case_id: &CaseId,
    submission: &StructureSubmission,
    client_request_key: &str,
    job_id: Option<String>,
) -> Result<RunCreation, StructureRunServiceError> {
    let submission = submission.canonicalized()?;
    if submission.case_id != active_case_id.0 {
        return Err(StructureRunServiceError::CaseMismatch);
    }
    crate::structure_runtime::goal_requirements::validate_analysis_profiles(
        &submission.goals,
        &submission.analysis_profiles,
    )
    .map_err(crate::structure_runtime::RuntimeError::from)?;
    let fingerprint = submission.fingerprint()?;
    let registration = RunRegistration {
        owner: RunOwner {
            key: RunKey {
                case_id: active_case_id.0.clone(),
                run_id: uuid::Uuid::new_v4().to_string(),
            },
            attempt_id: uuid::Uuid::new_v4().to_string(),
            owner_id: uuid::Uuid::new_v4().to_string(),
        },
        client_request_key: client_request_key.into(),
        request: RunRequestEnvelope::from_json(
            STRUCTURE_SUBMISSION_SCHEMA,
            fingerprint,
            &serde_json::to_string(&submission)?,
        )?,
        engine_version: STRUCTURE_ENGINE_VERSION.into(),
        policy_version: STRUCTURE_RUN_POLICY.into(),
        job_id,
    };
    let repository = StructureRunRepo::new(connection);
    if repository
        .find_by_client_key(&active_case_id.0, client_request_key)?
        .is_none()
    {
        validate_inputs(
            connection,
            &submission,
            &registration.request.request_sha256,
        )?;
    }
    Ok(repository.create(&registration)?)
}

fn validate_inputs(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    submission: &StructureSubmission,
    fingerprint: &str,
) -> Result<(), StructureRunServiceError> {
    let sources = DataSourceRepo::new(connection);
    let revisions = SourceRevisionRepo::new(connection);
    let intakes = StructureIntakeRepo::new(connection);
    for input in &submission.inputs {
        match input {
            StructureInputRef::Registered { capture } => {
                if sources
                    .case_id(&DataSourceId(capture.source.source_id.clone()))?
                    .0
                    != submission.case_id
                {
                    return Err(StructureRunServiceError::CaseMismatch);
                }
                revisions.require_current(&capture.source)?;
                let (_, content) =
                    revisions.current(&capture.source.case_id, &capture.source.source_id)?;
                let windows = submission
                    .version_selection
                    .storage()
                    .and_then(|selection| selection.windows.get(&capture.source.source_id));
                if content.acquisition_id != capture.acquisition_id
                    || windows.is_some_and(|ranges| {
                        ranges
                            .iter()
                            .any(|range| range.end() > content.logical_size)
                    })
                {
                    return Err(StructureRunServiceError::InvalidRequest);
                }
            }
            StructureInputRef::Intake { intake } => {
                let ticket = intakes
                    .find(&submission.case_id, &intake.ticket_id)?
                    .ok_or(StructureRunServiceError::InvalidRequest)?;
                if ticket.input != *intake || ticket.request_sha256 != fingerprint {
                    return Err(StructureRunServiceError::InvalidRequest);
                }
            }
        }
    }
    Ok(())
}

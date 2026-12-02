use domain::structure::StructureSubmission;
use persistence_sqlite::repositories::{job_repo::JobRepo, structure_run_repo::StructureRunRepo};
use source_kernel::active_case::ActiveCase;
use transport::dto::{StructureRunSubmissionDto, StructureRunSummaryDto};

use crate::structure_run_service::submit_structure_run;

use super::{metadata, Result, StructureRunControlError};

pub(super) fn plan(
    active: &ActiveCase,
    request: &StructureRunSubmissionDto,
) -> Result<StructureRunSummaryDto> {
    request
        .validate()
        .map_err(|_| StructureRunControlError::InvalidRequest)?;
    let submission: StructureSubmission = serde_json::from_str(&request.submission_json)
        .map_err(|_| StructureRunControlError::InvalidRequest)?;
    let submission = submission
        .canonicalized()
        .map_err(|_| StructureRunControlError::InvalidRequest)?;
    if submission.case_id != active.meta.id.0 {
        return Err(StructureRunControlError::Unavailable);
    }
    let creation = {
        let connection = active
            .connection()
            .map_err(|_| StructureRunControlError::SessionUnavailable)?;
        let existing = StructureRunRepo::new(&connection)
            .find_by_client_key(&active.meta.id.0, &request.client_request_key)?;
        let job = match &existing {
            Some(record) => metadata::job(&connection, record)?,
            None => JobRepo::new(&connection).create(&active.meta.id.0, "Structure run")?,
        };
        let creation = submit_structure_run(
            &connection,
            &active.meta.id,
            &submission,
            &request.client_request_key,
            Some(job.0.clone()),
        );
        match creation {
            Ok(creation) => creation,
            Err(error) => {
                if existing.is_none() {
                    JobRepo::new(&connection).fail(&job, "Structure request rejected")?;
                }
                return Err(error.into());
            }
        }
    };
    let mut summary = metadata::summary(active, creation.run.key().run_id.clone())?;
    summary.plan_json = Some(
        serde_json::json!({
            "schema": "structure-request-plan-v1",
            "requestSha256": creation.run.registration.request.request_sha256,
            "inputs": submission.inputs,
            "targets": submission.targets,
            "versionSelection": submission.version_selection,
            "goals": submission.goals,
            "analysisProfiles": submission.analysis_profiles,
            "resourcePolicy": submission.resource_policy,
            "adapterHints": submission.adapter_hints,
            "importOptions": submission.import_options,
        })
        .to_string(),
    );
    summary
        .validate()
        .map_err(|_| StructureRunControlError::InvalidRequest)?;
    Ok(summary)
}

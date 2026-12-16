use std::path::Path;

use domain::{
    analysis_query::requests::PluginRunRequest,
    structure::{canonical_identity_digest, RunKey},
    CaseId,
};
use persistence_sqlite::repositories::JobRepo;
use persistence_sqlite::repositories::RunCreation;
use persistence_sqlite::repositories::StructureLifecycleRepo;
use persistence_sqlite::repositories::StructureRunRepo;
use structure_runtime::intake::submit_structure_processing_in_transaction;
use structure_runtime::intake::NativeProcessingSelection;
use structure_runtime::intake::StructureProcessingRequest;

use super::AnalysisError;

pub(super) fn submit(
    connection: &mut persistence_sqlite::CaseWriteSession,
    case_root: &Path,
    request: &PluginRunRequest,
) -> Result<RunCreation, AnalysisError> {
    request
        .capture
        .validate()
        .map_err(|_| AnalysisError::InvalidRequest)?;
    if request.client_request_key.trim().is_empty()
        || request.client_request_key.len() > 512
        || request.client_request_key.chars().any(char::is_control)
    {
        return Err(AnalysisError::InvalidRequest);
    }
    let case = CaseId(request.capture.source.case_id.clone());
    let key = format!("plugin-analysis:{}", request.client_request_key);
    let input_digest = canonical_identity_digest("plugin-analysis-request-v1", &request.capture)?;
    connection.with_immediate_tx(|transaction| {
        if let Some(existing) =
            StructureLifecycleRepo::new(transaction).find_request(&case.0, &key)?
        {
            if existing.input_sha256.as_deref() != Some(input_digest.as_str()) {
                return Err(AnalysisError::Conflict);
            }
            let run = StructureRunRepo::new(transaction)
                .get(&RunKey {
                    case_id: case.0.clone(),
                    run_id: existing.run_id,
                })?
                .ok_or(AnalysisError::InvalidRequest)?;
            if run.registration.job_id.as_deref() != Some(existing.job_id.as_str())
                || run.registration.client_request_key != key
            {
                return Err(AnalysisError::InvalidRequest);
            }
            return Ok(RunCreation {
                created: false,
                run,
            });
        }
        let job = JobRepo::new(transaction).create(&case.0, "Plugin analysis")?;
        let created = submit_structure_processing_in_transaction(StructureProcessingRequest {
            connection: transaction,
            case_root,
            capture: &request.capture,
            job_id: &job,
            request_key: &key,
            selection: NativeProcessingSelection::Plugins,
            max_analysis_workers: None,
        })?;
        StructureLifecycleRepo::new(transaction).insert_request(
            &case.0,
            &key,
            &created.run.key().run_id,
            &job.0,
            &created.run.registration.request.request_sha256,
            &input_digest,
        )?;
        Ok(created)
    })
}

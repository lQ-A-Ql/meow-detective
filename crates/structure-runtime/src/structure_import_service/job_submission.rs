use super::{StructureImportError, StructureImportRequest, StructureImportResult};
use domain::{CaseId, JobId};
use import_core::{import_analysis::ImportAnalysisMode, import_precheck::ImportSourceConfig};
use persistence_sqlite::repositories::{
    job_repo::JobRepo,
    structure_lifecycle_repo::StructureLifecycleRepo,
    structure_run_repo::{RunCreation, StructureRunRepo},
};
use source_reconstruction::cluster_service::LinuxEvidenceSetImportPlan;
use std::path::Path;

pub struct ImportJobRequest<'a> {
    pub connection: &'a rusqlite::Connection,
    pub root: &'a Path,
    pub case_id: &'a CaseId,
    pub request_key: &'a str,
    pub input_sha256: &'a str,
    pub sources: Vec<ImportSourceConfig>,
    pub evidence_set: Option<&'a LinuxEvidenceSetImportPlan>,
    pub analysis_mode: ImportAnalysisMode,
    pub max_import_workers: Option<usize>,
    pub max_analysis_workers: Option<usize>,
}

pub fn replay_import_job(
    connection: &rusqlite::Connection,
    case_id: &CaseId,
    key: &str,
    input_sha256: &str,
) -> Result<Option<RunCreation>, StructureImportError> {
    let Some(binding) = StructureLifecycleRepo::new(connection).find_request(&case_id.0, key)?
    else {
        return Ok(None);
    };
    if binding.desktop_sha256.as_deref() != Some(input_sha256) {
        return Err(StructureImportError::InputSettings);
    }
    let run = StructureRunRepo::new(connection)
        .get(&domain::structure::RunKey {
            case_id: case_id.0.clone(),
            run_id: binding.run_id,
        })?
        .ok_or(StructureImportError::InputSettings)?;
    Ok(Some(RunCreation {
        created: false,
        run,
    }))
}

pub fn submit_import_job(request: ImportJobRequest<'_>) -> StructureImportResult {
    let transaction = rusqlite::Transaction::new_unchecked(
        request.connection,
        rusqlite::TransactionBehavior::Immediate,
    )
    .map_err(persistence_sqlite::DbError::from)?;
    if let Some(existing) = replay_import_job(
        &transaction,
        request.case_id,
        request.request_key,
        request.input_sha256,
    )? {
        transaction
            .commit()
            .map_err(persistence_sqlite::DbError::from)?;
        super::recover_pending_manifests(request.connection, request.root, &request.case_id.0)?;
        return Ok(existing);
    }
    let job: JobId = JobRepo::new(&transaction).create(&request.case_id.0, "Import data source")?;
    let created = super::submission::submit_structure_import_in_transaction(
        &transaction,
        StructureImportRequest {
            connection: &transaction,
            case_root: request.root,
            case_id: request.case_id,
            job_id: &job,
            client_request_key: request.request_key,
            sources: request.sources,
            evidence_set: request.evidence_set,
            analysis_mode: request.analysis_mode,
            max_import_workers: request.max_import_workers,
            max_analysis_workers: request.max_analysis_workers,
        },
    )?;
    StructureLifecycleRepo::new(&transaction).bind_desktop_request(
        &request.case_id.0,
        request.request_key,
        request.input_sha256,
    )?;
    transaction
        .commit()
        .map_err(persistence_sqlite::DbError::from)?;
    super::recover_pending_manifests(request.connection, request.root, &request.case_id.0)?;
    Ok(created)
}

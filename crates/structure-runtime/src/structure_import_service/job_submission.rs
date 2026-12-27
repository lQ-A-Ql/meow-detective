use super::{StructureImportError, StructureImportRequest, StructureImportResult};
use domain::{CaseId, JobId};
use import_core::pipeline::ImportSourceConfig;
use import_core::processing::ImportAnalysisMode;
use persistence_sqlite::repositories::JobRepo;
use persistence_sqlite::repositories::RunCreation;
use persistence_sqlite::repositories::StructureLifecycleRepo;
use persistence_sqlite::repositories::StructureRunRepo;
use source_reconstruction::cluster_service::LinuxEvidenceSetImportPlan;
use std::path::Path;

pub struct ImportJobRequest<'a> {
    pub connection: &'a mut persistence_sqlite::CaseWriteSession,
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
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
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
    let ImportJobRequest {
        connection,
        root,
        case_id,
        request_key,
        input_sha256,
        sources,
        evidence_set,
        analysis_mode,
        max_import_workers,
        max_analysis_workers,
    } = request;
    let inspections =
        super::submission::inspect_inputs(connection, case_id, request_key, &sources)?;
    let created = connection.with_immediate_tx(|transaction| {
        if let Some(existing) = replay_import_job(transaction, case_id, request_key, input_sha256)?
        {
            return Ok(existing);
        }
        let job: JobId = JobRepo::new(transaction).create(&case_id.0, "Import data source")?;
        let created = super::submission::submit_in_transaction(
            StructureImportRequest {
                connection: transaction,
                case_root: root,
                case_id,
                job_id: &job,
                client_request_key: request_key,
                sources,
                evidence_set,
                analysis_mode,
                max_import_workers,
                max_analysis_workers,
            },
            inspections,
            None,
        )?;
        StructureLifecycleRepo::new(transaction).bind_desktop_request(
            &case_id.0,
            request_key,
            input_sha256,
        )?;
        Ok::<_, StructureImportError>(created)
    })?;
    super::prepare_accepted_import(connection, root, created)
}

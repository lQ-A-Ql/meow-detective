use std::{collections::BTreeSet, path::Path};

use crate::structure_runtime::native_processing::NativeProcessingSelection;
use domain::{
    structure::{
        ReadPriority, SourceCaptureRef, StructureGoal, StructureInputRef, StructureResourcePolicy,
        StructureSubmission, VersionSelection,
    },
    CaseId, DataSourceId, JobId,
};
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo, source_revision_repo::SourceRevisionRepo,
    structure_run_repo::RunCreation,
};

use super::StructureImportError;

pub struct StructureProcessingRequest<'a> {
    pub connection: &'a rusqlite::Connection,
    pub case_root: &'a Path,
    pub case_id: &'a CaseId,
    pub source_id: &'a DataSourceId,
    pub job_id: &'a JobId,
    pub request_key: &'a str,
    pub selection: NativeProcessingSelection,
    pub max_analysis_workers: Option<usize>,
}

pub fn submit_structure_processing(
    request: StructureProcessingRequest<'_>,
) -> Result<RunCreation, StructureImportError> {
    let sources = DataSourceRepo::new(request.connection);
    if sources.case_id(request.source_id)? != *request.case_id {
        return Err(StructureImportError::InputSettings);
    }
    let storage = sources
        .find_storage(request.source_id)?
        .ok_or(StructureImportError::InputSettings)?;
    if storage.import_state != "ready" || request.max_analysis_workers == Some(0) {
        return Err(StructureImportError::InputSettings);
    }
    let (source, content) = SourceRevisionRepo::new(request.connection)
        .current(&request.case_id.0, &request.source_id.0)?;
    let capture = SourceCaptureRef::new(source, content.acquisition_id)
        .map_err(|_| StructureImportError::InputSettings)?;
    let workers =
        source_kernel::resource_budget::resolve_analysis_worker_count(request.max_analysis_workers);
    let submission = StructureSubmission {
        case_id: request.case_id.0.clone(),
        inputs: vec![StructureInputRef::Registered { capture }],
        targets: vec![],
        version_selection: VersionSelection::Current,
        goals: BTreeSet::from([StructureGoal::Analyze]),
        analysis_profiles: BTreeSet::from([request.selection.profile_id().into()]),
        resource_policy: StructureResourcePolicy {
            bytes: 1536 * source_kernel::resource_budget::MIB,
            readers: u32::MAX,
            handles: u32::MAX,
            cpu: u32::try_from(workers).map_err(|_| StructureImportError::InputSettings)?,
            io_domains: u32::MAX,
            priority: ReadPriority::Normal,
            deadline_unix_ms: None,
            active_work_items: 128,
            page_rows: 512,
            page_bytes: 4 * 1024 * 1024,
        },
        adapter_hints: BTreeSet::new(),
        import_options: None,
    };
    Ok(crate::structure_run_service::submit_structure_run(
        request.connection,
        request.case_id,
        &submission,
        request.request_key,
        Some(request.job_id.0.clone()),
    )?)
}

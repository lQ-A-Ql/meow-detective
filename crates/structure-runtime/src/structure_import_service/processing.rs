use std::{collections::BTreeSet, path::Path};

use crate::structure_runtime::native_processing::NativeProcessingSelection;
use domain::{
    structure::{
        ReadPriority, SourceCaptureRef, StructureGoal, StructureInputRef, StructureResourcePolicy,
        StructureSubmission, VersionSelection,
    },
    CaseId, DataSourceId, JobId,
};
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::RunCreation;
use persistence_sqlite::repositories::SourceRevisionRepo;

use super::StructureImportError;

pub struct StructureProcessingRequest<
    'a,
    S: persistence_sqlite::CaseReadAccess + ?Sized = persistence_sqlite::CaseWriteSession,
> {
    pub connection: &'a mut S,
    pub case_root: &'a Path,
    pub capture: &'a SourceCaptureRef,
    pub job_id: &'a JobId,
    pub request_key: &'a str,
    pub selection: NativeProcessingSelection,
    pub max_analysis_workers: Option<usize>,
}

pub fn submit_structure_processing(
    request: StructureProcessingRequest<'_>,
) -> Result<RunCreation, StructureImportError> {
    request
        .capture
        .validate()
        .map_err(|_| StructureImportError::InputSettings)?;
    let StructureProcessingRequest {
        connection,
        case_root,
        capture,
        job_id,
        request_key,
        selection,
        max_analysis_workers,
    } = request;
    connection.with_immediate_tx(|connection| {
        submit_structure_processing_in_transaction(StructureProcessingRequest {
            connection,
            case_root,
            capture,
            job_id,
            request_key,
            selection,
            max_analysis_workers,
        })
    })
}

pub fn submit_structure_processing_in_transaction(
    request: StructureProcessingRequest<'_, persistence_sqlite::CaseWriteTx<'_>>,
) -> Result<RunCreation, StructureImportError> {
    request
        .capture
        .validate()
        .map_err(|_| StructureImportError::InputSettings)?;
    let StructureProcessingRequest {
        connection,
        case_root: _,
        capture,
        job_id,
        request_key,
        selection,
        max_analysis_workers,
    } = request;
    let case_id = CaseId(capture.source.case_id.clone());
    let source_id = DataSourceId(capture.source.source_id.clone());
    let sources = DataSourceRepo::new(connection);
    if sources.case_id(&source_id)? != case_id {
        return Err(StructureImportError::InputSettings);
    }
    let storage = sources
        .find_storage(&source_id)?
        .ok_or(StructureImportError::InputSettings)?;
    if storage.import_state != "ready" || max_analysis_workers == Some(0) {
        return Err(StructureImportError::InputSettings);
    }
    let revisions = SourceRevisionRepo::new(connection);
    revisions.require_current(&capture.source)?;
    let content = revisions
        .find_revision(&capture.source)?
        .ok_or(StructureImportError::InputSettings)?;
    if content.acquisition_id != capture.acquisition_id {
        return Err(StructureImportError::InputSettings);
    }
    let workers = source_kernel::resources::resolve_analysis_worker_count(max_analysis_workers);
    let submission = StructureSubmission {
        case_id: case_id.0.clone(),
        inputs: vec![StructureInputRef::Registered {
            capture: capture.clone(),
        }],
        targets: vec![],
        version_selection: VersionSelection::Current,
        goals: BTreeSet::from([StructureGoal::Analyze]),
        analysis_profiles: BTreeSet::from([selection.profile_id().into()]),
        resource_policy: StructureResourcePolicy {
            bytes: source_kernel::resources::process_resource_policy().root_bytes,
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
    let created = crate::structure_run_service::submit_structure_run(
        connection,
        &case_id,
        &submission,
        request_key,
        Some(job_id.0.clone()),
    )?;
    Ok(created)
}

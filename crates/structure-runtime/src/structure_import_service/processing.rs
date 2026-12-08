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
    let transaction = request
        .connection
        .is_autocommit()
        .then(|| {
            rusqlite::Transaction::new_unchecked(
                request.connection,
                rusqlite::TransactionBehavior::Immediate,
            )
        })
        .transpose()
        .map_err(persistence_sqlite::DbError::from)?;
    let case_id = CaseId(request.capture.source.case_id.clone());
    let source_id = DataSourceId(request.capture.source.source_id.clone());
    let sources = DataSourceRepo::new(request.connection);
    if sources.case_id(&source_id)? != case_id {
        return Err(StructureImportError::InputSettings);
    }
    let storage = sources
        .find_storage(&source_id)?
        .ok_or(StructureImportError::InputSettings)?;
    if storage.import_state != "ready" || request.max_analysis_workers == Some(0) {
        return Err(StructureImportError::InputSettings);
    }
    let revisions = SourceRevisionRepo::new(request.connection);
    revisions.require_current(&request.capture.source)?;
    let content = revisions
        .find_revision(&request.capture.source)?
        .ok_or(StructureImportError::InputSettings)?;
    if content.acquisition_id != request.capture.acquisition_id {
        return Err(StructureImportError::InputSettings);
    }
    let workers =
        source_kernel::resource_budget::resolve_analysis_worker_count(request.max_analysis_workers);
    let submission = StructureSubmission {
        case_id: case_id.0.clone(),
        inputs: vec![StructureInputRef::Registered {
            capture: request.capture.clone(),
        }],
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
    let created = crate::structure_run_service::submit_structure_run(
        request.connection,
        &case_id,
        &submission,
        request.request_key,
        Some(request.job_id.0.clone()),
    )?;
    if let Some(transaction) = transaction {
        transaction
            .commit()
            .map_err(persistence_sqlite::DbError::from)?;
    }
    Ok(created)
}

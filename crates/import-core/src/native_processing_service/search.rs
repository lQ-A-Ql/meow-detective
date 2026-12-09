use std::{path::Path, sync::atomic::AtomicBool, sync::Arc};

use domain::{CaseId, DataSourceId, DataSourcePlatform};
use persistence_source::control as source_db;

use crate::import_analysis::{run_search_index_phase, SearchIndexPhaseOptions};

use super::{
    admission::ProcessingInput, result::WorkOutput, NativeProcessingError, NativeProcessingRequest,
};

pub(super) fn execute(
    request: &NativeProcessingRequest<'_>,
    input: &ProcessingInput,
) -> Result<WorkOutput, NativeProcessingError> {
    let mut output = project(
        request.case_conn,
        request.case_root,
        &input.case_id,
        &input.source_id,
        &input.scope,
        input.platform,
        &request.cancel,
        Some(input.publication.clone()),
    )?;
    if request.analysis_mode.allows_content() {
        let content = super::search_content::execute(request, input)?;
        output.details["generation"] = content["generation"].clone();
        output.details["content"] = content;
    }
    Ok(output)
}

pub(crate) fn project(
    case_conn: &rusqlite::Connection,
    case_root: &Path,
    case_id: &CaseId,
    source_id: &DataSourceId,
    scope: &source_kernel::source_runtime::read_scope::SourceReadScope,
    platform: DataSourcePlatform,
    cancel: &Arc<AtomicBool>,
    publication: Option<source_kernel::source_runtime::SourcePublicationLease>,
) -> Result<WorkOutput, NativeProcessingError> {
    if persistence_sqlite::repositories::datasource_repo::DataSourceRepo::new(case_conn)
        .case_id(source_id)?
        != *case_id
    {
        return Err(NativeProcessingError::SourceScope);
    }
    let stats = run_search_index_phase(SearchIndexPhaseOptions {
        scope: scope.clone(),
        publication_lease: publication,
        case_root: case_root.to_owned(),
        db_path: source_db::registered_source_db_path(case_conn, case_root, source_id)?,
        data_source_id: source_id.clone(),
        platform,
        index_dir: source_db::registered_source_index_dir(case_conn, case_root, source_id)?,
        cancel_token: cancel.clone(),
    })?;
    let native = persistence_source::runtime::open_source_read_only(case_root, &source_id.0)?;
    let marker = native
        .search_projection_marker(&native.snapshot(), &source_id.0)?
        .ok_or(NativeProcessingError::OutputUnavailable(
            "search projection marker",
        ))?;
    let mut output = WorkOutput::new(serde_json::json!({
        "eligibleCount": stats.eligible_count, "indexedCount": stats.indexed_count,
        "skippedCount": stats.skipped_count, "failedCount": stats.failed_count,
        "generation": marker.generation, "schemaVersion": marker.schema_version,
        "catalogGeneration": marker.catalog_generation,
        "inputRevision": marker.input_revision,
    }));
    output.counts.indexed_documents = stats.indexed_count;
    output.counts.scanned_inputs = stats.eligible_count;
    output.counts.skipped_inputs = stats.skipped_count;
    output.counts.failed_inputs = stats.failed_count;
    Ok(output)
}

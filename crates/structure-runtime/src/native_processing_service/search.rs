use persistence_source::control as source_db;

use import_core::processing::{
    run_search_index_phase_for_mode, SearchIndexPhaseOptions, SearchIndexPublication,
};

use super::{
    admission::ProcessingInput, result::WorkOutput, NativeProcessingError, NativeProcessingRequest,
};

pub(super) fn execute(
    request: &NativeProcessingRequest<'_>,
    input: &ProcessingInput,
) -> Result<WorkOutput, NativeProcessingError> {
    if persistence_sqlite::repositories::DataSourceRepo::new(&*request.case_conn)
        .case_id(&input.source_id)?
        != input.case_id
    {
        return Err(NativeProcessingError::SourceScope);
    }
    let SearchIndexPublication {
        stats,
        marker,
        sampled,
    } = run_search_index_phase_for_mode(
        SearchIndexPhaseOptions {
            scope: input.scope.clone(),
            publication_lease: Some(input.publication.clone()),
            case_root: request.case_root.to_owned(),
            db_path: source_db::registered_source_db_path(
                &*request.case_conn,
                request.case_root,
                &input.source_id,
            )?,
            data_source_id: input.source_id.clone(),
            platform: input.platform,
            index_dir: source_db::registered_source_index_dir(
                &*request.case_conn,
                request.case_root,
                &input.source_id,
            )?,
            cancel_token: request.cancel.clone(),
        },
        request.analysis_mode,
    )?;
    let mut output = WorkOutput::new(serde_json::json!({
        "eligibleCount": stats.eligible_count, "indexedCount": stats.indexed_count,
        "skippedCount": stats.skipped_count, "failedCount": stats.failed_count,
        "generation": marker.generation, "schemaVersion": marker.schema_version,
        "catalogGeneration": marker.catalog_generation,
        "inputRevision": marker.input_revision,
    }));
    if let Some(sampled) = sampled {
        output.details["content"] = serde_json::json!({
            "indexedCount": sampled.indexed_count, "skippedCount": sampled.skipped_count,
            "readCount": sampled.read_count, "admittedBytes": sampled.admitted_bytes,
            "recordsSha256": sampled.records_sha256, "generation": marker.generation,
            "analysisMode": request.analysis_mode.as_str(), "producerPolicy": "bounded-search-sampling",
            "coverage": "sampled",
        });
    }
    output.counts.indexed_documents = stats.indexed_count;
    output.counts.scanned_inputs = stats.eligible_count;
    output.counts.skipped_inputs = stats.skipped_count;
    output.counts.failed_inputs = stats.failed_count;
    Ok(output)
}

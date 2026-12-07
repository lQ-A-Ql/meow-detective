use evidence_access::file_service::SourceReadSession;
use persistence_source::{
    fjall::{ScanDirection, SourceReadSnapshot},
    runtime::ReadOnlySourceStorageHandle,
};
use search::{SearchIndex, SearchMetadataWriter};
use sha2::Digest;

use crate::{
    import_analysis::{content_budget_for_mode, search_policy::mime_hint_for_entry},
    search_metadata_projection::{input_revision, publish_generation, MetadataProjection},
};

use super::{
    admission::{check_cancel, ProcessingInput},
    search_content_budget::ContentQuota,
    search_content_workspace::ContentIndexWorkspace,
    NativeProcessingError, NativeProcessingRequest,
};

pub(super) fn execute(
    request: &NativeProcessingRequest<'_>,
    input: &ProcessingInput,
) -> Result<serde_json::Value, NativeProcessingError> {
    let _reservation = source_kernel::resource_budget::pool_for(Some(&input.publication))
        .wait_for(
            source_kernel::resource_budget::Resources {
                bytes: 128 * source_kernel::resource_budget::MIB
                    + 2 * infrastructure::constants::IMPORT_TEXT_INDEX_FILE_LIMIT_BYTES,
                workers: 1,
                ..Default::default()
            },
            &request.cancel,
        )?;
    let index_path = source_kernel::source_db::registered_source_index_dir(
        request.case_conn,
        request.case_root,
        &input.source_id,
    )?;
    let mut workspace = ContentIndexWorkspace::new(&index_path);
    let index = SearchIndex::create(workspace.path())?;
    let mut writer = index.metadata_writer_for_new_generation()?;
    let mut reader = SourceReadSession::open(request.case_root, &input.case_id, &input.source_id)?
        .configured(|context| context.with_read_scope(input.scope.clone()))?;
    let native =
        persistence_source::runtime::open_source_read_only(request.case_root, &input.source_id.0)?;
    let control = source_kernel::source_db::open_registered_source_db_read_only(
        request.case_conn,
        request.case_root,
        &input.source_id,
    )?;
    let projection = MetadataProjection::new(&input.scope, input_revision(&control)?)?;
    let snapshot = native.snapshot();
    let quota = index_content(
        request,
        input,
        &native,
        &snapshot,
        &projection,
        &mut reader,
        &mut writer,
    )?;
    writer.commit()?;
    let committed = index.document_count()?;
    if committed != native.catalog_count(&snapshot, &input.source_id.0)? {
        return Err(NativeProcessingError::OutputUnavailable(
            "committed content document count",
        ));
    }
    let generation = index.generation().to_owned();
    let schema_version = index.schema_version();
    drop(index);
    input.publication.validate()?;
    input.scope.validate_full()?;
    check_cancel(&request.cancel)?;
    workspace.publish()?;
    publish_generation(
        &control,
        &input.scope,
        &index_path,
        projection.revision(),
        &generation,
        schema_version,
    )?;
    Ok(serde_json::json!({
        "indexedCount": quota.indexed, "skippedCount": quota.skipped,
        "readCount": quota.files, "admittedBytes": quota.bytes, "generation": generation,
        "analysisMode": request.analysis_mode.as_str(),
        "recordsSha256": hex::encode(quota.digest.finalize()),
        "producerPolicy": "native-search-content-v1",
    }))
}

fn index_content(
    request: &NativeProcessingRequest<'_>,
    input: &ProcessingInput,
    native: &ReadOnlySourceStorageHandle,
    snapshot: &SourceReadSnapshot,
    projection: &MetadataProjection,
    reader: &mut SourceReadSession,
    writer: &mut SearchMetadataWriter,
) -> Result<ContentQuota, NativeProcessingError> {
    let budget = content_budget_for_mode(request.analysis_mode);
    let mut quota = ContentQuota::default();
    let mut cursor = None;
    loop {
        check_cancel(&request.cancel)?;
        let page = native.catalog_list_all(
            snapshot,
            &input.source_id.0,
            cursor.as_deref(),
            ScanDirection::Forward,
            512,
        )?;
        for record in page.records {
            check_cancel(&request.cancel)?;
            let file = persistence_source::detail::file_entry(record);
            let document = projection
                .entry(&file)
                .map_err(|_| NativeProcessingError::OutputUnavailable("search metadata"))?;
            if !quota.admit(&file, input.platform, &budget) {
                writer.add_documents(std::slice::from_ref(&document))?;
                continue;
            }
            let bytes = reader.with_context(|context| {
                context.read_file_header_by_id(
                    &file.id,
                    infrastructure::constants::IMPORT_TEXT_INDEX_FILE_LIMIT_BYTES as usize,
                )
            })?;
            let mime = mime_hint_for_entry(&file, input.platform);
            let text = search::extract_text_bytes(bytes, &file.id.0, mime);
            if !text.extractable || text.content.is_empty() {
                quota.skipped += 1;
                writer.add_documents(std::slice::from_ref(&document))?;
                continue;
            }
            writer.add_content_document(&document, &text.content, "")?;
            for field in [&file.id.0, &file.path, &text.content, &text.encoding] {
                quota.digest.update((field.len() as u64).to_le_bytes());
                quota.digest.update(field.as_bytes());
            }
            quota.indexed += 1;
        }
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    Ok(quota)
}

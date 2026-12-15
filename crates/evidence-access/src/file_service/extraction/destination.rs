//! Stream evidence content to a verified host filesystem destination.

use std::path::Path;

use domain::evidence_lineage::EvidenceRef;
use domain::file_catalog::FileExtractionResult;
use domain::FileEntryId;

use crate::file_service::{source_read::SourceExtractionMode, FileServiceError, SourceReadContext};

use super::{copy, policy};

pub(crate) struct SourceExtractionRequest<'a, 'progress> {
    pub(crate) file_ref: &'a EvidenceRef,
    pub(crate) local_file_id: &'a FileEntryId,
    pub(crate) destination_path: &'a Path,
    pub(crate) overwrite: bool,
    pub(crate) destination_scope: policy::DestinationScope<'a>,
    pub(crate) progress: Option<super::FileExtractionProgressCallback<'progress>>,
}

pub(crate) fn extract_source_file(
    context: &mut SourceReadContext<'_>,
    request: SourceExtractionRequest<'_, '_>,
) -> Result<FileExtractionResult, FileServiceError> {
    let plan = context.extraction_plan_by_id(request.local_file_id)?;
    let destination = policy::prepare_destination(
        request.destination_path,
        request.overwrite,
        request.destination_scope,
    )?;
    let source_size = Some(plan.size);
    let copied = match plan.mode {
        SourceExtractionMode::Reader(mut reader) => {
            let reader: &mut dyn std::io::Read = match &mut reader {
                crate::file_service::RangeContentReader::Seekable(reader) => reader.as_mut(),
                crate::file_service::RangeContentReader::Streaming(reader) => reader.as_mut(),
            };
            copy::copy_reader_to_destination(
                reader,
                source_size,
                &destination,
                request.overwrite,
                request.progress,
            )?
        }
        SourceExtractionMode::Parallel(readers) => {
            super::parallel::copy_parallel_readers_to_destination(
                readers.readers,
                plan.size,
                readers.chunk_bytes,
                readers.max_in_flight,
                &destination,
                request.overwrite,
                request.progress,
            )?
        }
        SourceExtractionMode::Chunked => copy::copy_chunks_to_destination(
            plan.size,
            &destination,
            request.overwrite,
            request.progress,
            |offset, length| {
                context.read_extraction_chunk_by_id(request.local_file_id, offset, length)
            },
        )?,
    };
    Ok(extraction_result(
        request.file_ref,
        source_size,
        &destination,
        copied,
    ))
}

fn extraction_result(
    file_ref: &EvidenceRef,
    source_size: Option<u64>,
    destination: &Path,
    copied: copy::StreamCopyResult,
) -> FileExtractionResult {
    let destination_file_name = destination
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "extracted-file".to_string());
    FileExtractionResult {
        file_ref: file_ref.clone(),
        bytes_written: copied.bytes_written,
        source_size,
        sha256: copied.sha256,
        destination_file_name,
        size_verified: source_size.is_some_and(|size| size == copied.bytes_written),
        audit_persisted: false,
        warning: None,
    }
}

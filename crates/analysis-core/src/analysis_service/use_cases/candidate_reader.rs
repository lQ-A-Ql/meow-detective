use crate::analysis_service::{candidates::EvidenceCandidate, extraction::CandidateSource};
use domain::DataSourceId;
use evidence_access::file_service::{
    FileServiceError, RangeContentReader, SourceReadContext, SourceReadFileHint,
};

pub(super) fn read(
    reader: &mut SourceReadContext<'_>,
    candidate: &EvidenceCandidate,
    limit: usize,
) -> Result<CandidateSource, FileServiceError> {
    let hint = SourceReadFileHint::new(
        candidate.file_id.clone(),
        DataSourceId(candidate.data_source_id.clone()),
        candidate.partition_index,
        candidate.path.clone(),
        candidate.size,
        candidate.encrypted,
    );
    if matches!(
        candidate.category.as_str(),
        "EventLogs"
            | "ImageMetadata"
            | "ProgramExecution"
            | "UserActivity"
            | "RecycleBin"
            | "Thumbnails"
            | "ResourceUsage"
    ) || crate::analysis_service::extraction::uses_streaming_text_log(candidate)
    {
        reader.open_file_range_with_metadata(hint).map(from_range)
    } else {
        reader
            .read_file_header_with_metadata(hint, limit)
            .map(CandidateSource::Bytes)
    }
}

pub(super) fn from_range(reader: RangeContentReader) -> CandidateSource {
    match reader {
        RangeContentReader::Seekable(reader) => CandidateSource::Seekable(reader),
        RangeContentReader::Streaming(reader) => CandidateSource::Reader(reader),
    }
}

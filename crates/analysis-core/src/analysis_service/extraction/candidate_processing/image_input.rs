use super::*;
use evidence_access::file_service::{
    analyze_image, ImageAnalyzeOptions, ImageByteSource, ImageStructureError, SeekableSource,
    BUFFER_FALLBACK_LIMIT,
};
use std::io::Cursor;

pub(super) fn parse(
    candidate: &EvidenceCandidate,
    source: CandidateSource,
    output: &StreamingGeneration,
    cancel: &AtomicBool,
) -> CandidateCompletionKind {
    let source = match source {
        CandidateSource::Seekable(reader) => {
            SeekableSource::new(reader).map(|source| Box::new(source) as Box<dyn ImageByteSource>)
        }
        source => {
            if candidate.size > BUFFER_FALLBACK_LIMIT as u64 {
                return CandidateCompletionKind::capability_limit(format!(
                    "{} image structure exceeds the buffered fallback limit",
                    candidate.path
                ));
            }
            match super::super::reader::read_candidate_source_with_progress(
                candidate,
                source,
                BUFFER_FALLBACK_LIMIT,
                cancel,
                |_| {},
            ) {
                Ok(bytes) => SeekableSource::new(Cursor::new(bytes))
                    .map(|source| Box::new(source) as Box<dyn ImageByteSource>),
                Err(CandidateExtractionError::Cancelled) => {
                    return CandidateCompletionKind::Cancelled
                }
                Err(CandidateExtractionError::Resource(resource)) => {
                    return CandidateCompletionKind::Failed(AnalysisServiceError::Io(
                        resource.into_io(),
                    ))
                }
                Err(CandidateExtractionError::CorruptInput(reason)) => {
                    return CandidateCompletionKind::corrupt_input(reason)
                }
                Err(CandidateExtractionError::Warning(reason)) => {
                    return CandidateCompletionKind::Deferred(reason)
                }
            }
        }
    };
    let mut source = match source {
        Ok(source) => source,
        Err(error) => {
            if let Some(resource) = source_kernel::resources::ResourceError::find(&error) {
                return CandidateCompletionKind::Failed(AnalysisServiceError::Io(
                    (*resource).into_io(),
                ));
            }
            return CandidateCompletionKind::Deferred(error.to_string());
        }
    };
    match analyze_image(&mut *source, &ImageAnalyzeOptions::analysis(), cancel) {
        Ok(report) => persist_candidate_outcome(
            output,
            super::image_metadata::extract(candidate, &report),
            Vec::new(),
        ),
        Err(ImageStructureError::Cancelled) => CandidateCompletionKind::Cancelled,
        Err(ImageStructureError::Read(error)) => {
            if let Some(resource) = source_kernel::resources::ResourceError::find(&error) {
                return CandidateCompletionKind::Failed(AnalysisServiceError::Io(
                    (*resource).into_io(),
                ));
            }
            CandidateCompletionKind::Deferred(error.to_string())
        }
    }
}

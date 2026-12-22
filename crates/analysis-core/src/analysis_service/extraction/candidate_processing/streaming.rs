use super::*;
use std::io::Cursor;

pub(super) fn prepare(
    candidate: EvidenceCandidate,
    capability: AnalysisCapability,
    open: Box<dyn FnOnce() -> CandidateReadResult + Send>,
    weight_bytes: usize,
) -> PreparedWork<PreparedCandidate, CandidateCompletion> {
    PreparedWork::Parallel {
        input: PreparedCandidate {
            candidate,
            capability,
            input: PreparedCandidateInput::Stream(open),
        },
        weight_bytes,
    }
}

pub(super) fn parse(
    candidate: &EvidenceCandidate,
    capability: AnalysisCapability,
    open: Box<dyn FnOnce() -> CandidateReadResult + Send>,
    output: &StreamingGeneration,
    browser: &BrowserPreloadContext,
    log_time: &LinuxLogTimeContext,
    cancel: &AtomicBool,
) -> CandidateCompletionKind {
    if ensure_not_cancelled(cancel).is_err() {
        return CandidateCompletionKind::Cancelled;
    }
    let source = match open() {
        Ok(source) => source,
        Err(error) => {
            if let Some(resource) = source_kernel::resources::ResourceError::find(&error) {
                return CandidateCompletionKind::Failed(AnalysisServiceError::Io(
                    resource.into_io(),
                ));
            }
            return CandidateCompletionKind::Deferred(format!(
                "{} read failed: {error}",
                candidate.path
            ));
        }
    };
    if capability.read_policy == CandidateReadPolicy::ImageStructure {
        return super::image_input::parse(candidate, source, output, cancel);
    }
    let result = if candidate.category == "EventLogs" {
        match source {
            CandidateSource::Seekable(reader) => {
                super::super::evtx::persist_reader(output, candidate, reader, cancel)
            }
            CandidateSource::Bytes(bytes) => super::super::evtx::persist_reader(
                output,
                candidate,
                Box::new(Cursor::new(bytes)),
                cancel,
            ),
            _ => Err(AnalysisServiceError::Unsupported(
                "EVTX parallel reading requires a seekable source".into(),
            )),
        }
    } else if super::super::uses_streaming_text_log(candidate) {
        let reader: Box<dyn std::io::Read> = match source {
            CandidateSource::Seekable(reader) => reader,
            CandidateSource::Reader(reader) => reader,
            CandidateSource::Bytes(bytes) => Box::new(Cursor::new(bytes)),
            CandidateSource::Deferred(_) => {
                unreachable!("deferred source opens an evidence reader")
            }
        };
        super::super::linux::persist_text_log_reader(output, candidate, reader, log_time, cancel)
    } else {
        return parse_bytes(
            candidate, capability, source, output, browser, log_time, cancel,
        );
    };
    match result {
        Ok(observation) => CandidateCompletionKind::Persisted {
            observation,
            plugin_failures: Vec::new(),
        },
        Err(AnalysisServiceError::Cancelled) => CandidateCompletionKind::Cancelled,
        Err(
            AnalysisServiceError::CorruptInput(error) | AnalysisServiceError::InvalidInput(error),
        ) => CandidateCompletionKind::corrupt_input(error),
        Err(AnalysisServiceError::Unsupported(error)) => {
            CandidateCompletionKind::capability_limit(error)
        }
        Err(error) if source_kernel::resources::ResourceError::find(&error).is_some() => {
            CandidateCompletionKind::Failed(error)
        }
        Err(error @ (AnalysisServiceError::Io(_) | AnalysisServiceError::Read(_))) => {
            CandidateCompletionKind::Deferred(error.to_string())
        }
        Err(error) => CandidateCompletionKind::Failed(error),
    }
}

fn parse_bytes(
    candidate: &EvidenceCandidate,
    capability: AnalysisCapability,
    source: CandidateSource,
    output: &StreamingGeneration,
    browser: &BrowserPreloadContext,
    log_time: &LinuxLogTimeContext,
    cancel: &AtomicBool,
) -> CandidateCompletionKind {
    let limit = super::source_preparation::candidate_read_limit(candidate, capability);
    match super::super::reader::read_candidate_source_with_progress(
        candidate,
        source,
        limit,
        cancel,
        |_| {},
    ) {
        Ok(bytes) => persist_candidate_outcome(
            output,
            extract_bytes(candidate, &bytes, browser, log_time),
            Vec::new(),
        ),
        Err(CandidateExtractionError::Cancelled) => CandidateCompletionKind::Cancelled,
        Err(CandidateExtractionError::Resource(resource)) => {
            CandidateCompletionKind::Failed(AnalysisServiceError::Io(resource.into_io()))
        }
        Err(CandidateExtractionError::CorruptInput(error)) => {
            CandidateCompletionKind::corrupt_input(error)
        }
        Err(CandidateExtractionError::Warning(error)) => CandidateCompletionKind::Deferred(error),
    }
}

use super::{parallel_reads::ParallelArtifactReads, source::AnalysisSource};
use crate::analysis_service::{
    extraction::{
        encrypted_candidate_warning, run_analysis_extraction_with_source_and_progress,
        AnalysisExtractionExecution, CandidateSource, ExtractionProgressUpdate,
    },
    AnalysisServiceError,
};
use evidence_access::file_service::{FileServiceError, SourceReadContext};
use std::{
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

pub(super) struct CandidateExecutionRequest<'a> {
    pub source: &'a AnalysisSource,
    pub case_id: &'a str,
    pub categories: &'a [&'a str],
    pub cancel: &'a AtomicBool,
    pub password: Option<&'a str>,
    pub max_workers: Option<usize>,
    pub parallel: Option<&'a ParallelArtifactReads>,
}

pub(super) struct CandidateExecution {
    pub result: Result<AnalysisExtractionExecution, AnalysisServiceError>,
    pub terminal: Vec<ExtractionProgressUpdate>,
    pub read_count: u64,
    pub read_elapsed: Duration,
}

pub(super) fn run(
    request: CandidateExecutionRequest<'_>,
    reader: &mut SourceReadContext<'_>,
    progress: &mut dyn FnMut(ExtractionProgressUpdate),
) -> CandidateExecution {
    let mut terminal = Vec::new();
    let mut read_count = 0u64;
    let mut read_elapsed = Duration::ZERO;
    let result = {
        let mut forward = |update: ExtractionProgressUpdate| {
            if matches!(
                update.phase,
                domain::analysis_query::AnalysisExtractionPhaseDto::Completed
                    | domain::analysis_query::AnalysisExtractionPhaseDto::Failed
            ) {
                terminal.push(update);
            } else {
                progress(update);
            }
        };
        run_analysis_extraction_with_source_and_progress(
            &request.source.connection,
            request.case_id,
            request.source.platform,
            request.categories,
            request.cancel,
            request.password,
            request.max_workers,
            &mut forward,
            |candidate, limit| -> Result<CandidateSource, FileServiceError> {
                if let Some(warning) = encrypted_candidate_warning(candidate) {
                    return Err(FileServiceError::Unsupported(warning));
                }
                if let Some(source) = request
                    .parallel
                    .and_then(|reads| reads.deferred(candidate, limit))
                {
                    return Ok(source);
                }
                let started = Instant::now();
                let result = super::candidate_reader::read(reader, candidate, limit);
                read_count = read_count.saturating_add(1);
                read_elapsed = read_elapsed.saturating_add(started.elapsed());
                result
            },
        )
    };
    CandidateExecution {
        result,
        terminal,
        read_count,
        read_elapsed,
    }
}

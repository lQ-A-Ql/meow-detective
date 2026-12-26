use super::parallel_reads::ParallelArtifactReads;
use crate::analysis_service::{
    extraction::{
        encrypted_candidate_warning, finalize_analysis_extraction,
        prepare_analysis_extraction_with_source_and_progress, AnalysisExtractionExecution,
        CandidateSource, ExtractionProgressUpdate, PreparedExtractionRun,
    },
    AnalysisServiceError,
};
use evidence_access::file_service::FileServiceError;
use std::{
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

pub(super) struct CandidateExecutionRequest<'a> {
    pub baseline: &'a crate::analysis_service::AnalysisBaseline,
    pub source: &'a mut persistence_source::SourceWriteSession,
    pub platform: domain::DataSourcePlatform,
    pub case_id: &'a str,
    pub categories: &'a [&'a str],
    pub cancel: &'a AtomicBool,
    pub password: Option<&'a str>,
    pub runtime: &'a crate::analysis_service::AnalysisSourceReadRuntime,
    pub parallel: &'a ParallelArtifactReads,
}

pub(super) struct PreparedCandidateExecution {
    pub prepared: PreparedExtractionRun,
    pub read_count: u64,
    pub read_elapsed: Duration,
}

pub(super) struct FinalizedCandidateExecution {
    pub result: Result<AnalysisExtractionExecution, AnalysisServiceError>,
    pub terminal: Vec<ExtractionProgressUpdate>,
}

pub(super) fn prepare(
    request: CandidateExecutionRequest<'_>,
    progress: &mut dyn FnMut(ExtractionProgressUpdate),
) -> Result<PreparedCandidateExecution, AnalysisServiceError> {
    let mut read_count = 0u64;
    let mut read_elapsed = Duration::ZERO;
    let prepared = prepare_analysis_extraction_with_source_and_progress(
        request.source,
        request.case_id,
        request.platform,
        request.categories,
        Some(request.baseline),
        request.cancel,
        request.password,
        request.runtime.max_workers(),
        &|| request.runtime.plugin_report(),
        progress,
        |candidate, limit| -> Result<CandidateSource, FileServiceError> {
            if let Some(warning) = encrypted_candidate_warning(candidate) {
                return Err(FileServiceError::Unsupported(warning));
            }
            if let Some(source) = request.parallel.deferred(candidate, limit) {
                return Ok(source);
            }
            let started = Instant::now();
            let result = request.parallel.read_serial(candidate, limit);
            read_count = read_count.saturating_add(1);
            read_elapsed = read_elapsed.saturating_add(started.elapsed());
            result
        },
    )?;
    Ok(PreparedCandidateExecution {
        prepared,
        read_count,
        read_elapsed,
    })
}

pub(super) fn finalize(
    source: &mut persistence_source::SourceWriteSession,
    baseline: &crate::analysis_service::AnalysisBaseline,
    cancel: &AtomicBool,
    prepared: PreparedExtractionRun,
    progress: &mut dyn FnMut(ExtractionProgressUpdate),
) -> FinalizedCandidateExecution {
    let mut terminal = Vec::new();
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
        finalize_analysis_extraction(source, Some(baseline), cancel, &mut forward, prepared)
    };
    FinalizedCandidateExecution { result, terminal }
}

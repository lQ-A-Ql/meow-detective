use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn prepare(
    conn: &mut SourceWriteSession,
    selected: &[AnalysisCapability],
    candidates: Vec<EvidenceCandidate>,
    linux_catalog: Option<LinuxCatalogMetadata>,
    checkpoints: &ExistingCheckpoints<'_>,
    preloads: &RunPreloads,
    output: native_output::StreamingGeneration,
    reader: &mut impl FnMut(&EvidenceCandidate, usize) -> CandidateReadResult,
    progress: &mut ExtractionProgressReporter<'_>,
    discovery_started: Instant,
    plugins: &[&PluginExtractor],
    cancel: &AtomicBool,
    max_workers: Option<usize>,
) -> Result<
    (
        ExtractionState,
        native_output::StreamingGeneration,
        u64,
        u64,
    ),
    AnalysisServiceError,
> {
    let discovery_elapsed_ms = elapsed_millis(discovery_started);
    progress.begin_extraction();
    let mut state = ExtractionState::new(selected);
    if let Some(catalog) = linux_catalog {
        state.record_linux_catalog(catalog);
    }
    record_preload_warnings(selected, preloads, &mut state);
    let started = Instant::now();
    let context = CandidateProcessingContext::new(
        conn,
        selected,
        checkpoints,
        preloads.as_refs(),
        plugins,
        &output,
        cancel,
    );
    process_candidates(
        &context,
        candidates,
        reader,
        &mut state,
        progress,
        max_workers,
    )?;
    ensure_not_cancelled(cancel)?;
    let processing_elapsed_ms = elapsed_millis(started);
    progress.report_work(
        AnalysisWorkStageDto::Processing,
        started,
        state.scanned_count,
        0,
        true,
    );
    Ok((state, output, discovery_elapsed_ms, processing_elapsed_ms))
}

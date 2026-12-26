use super::super::progress::CandidateProgressResult;
use super::*;
use crate::analysis_service::candidates::LINUX_CATALOG_METADATA_KEY;
use chrono::Utc;

pub(super) struct ReuseRequest<'a> {
    pub conn: SourceReadView<'a>,
    pub baseline: Option<&'a crate::analysis_service::AnalysisBaseline>,
    pub selected: &'a [AnalysisCapability],
    pub candidates: &'a [EvidenceCandidate],
    pub linux_catalog: Option<&'a LinuxCatalogMetadata>,
    pub checkpoints: &'a ExistingCheckpoints<'a>,
    pub preloads: &'a RunPreloads,
    pub plugins: &'a [&'a PluginExtractor],
    pub cancel: &'a AtomicBool,
}

pub(super) fn prepare_reuse(
    request: ReuseRequest<'_>,
    progress: &mut ExtractionProgressReporter<'_>,
) -> Result<Option<ExtractionState>, AnalysisServiceError> {
    if !request
        .baseline
        .map(|baseline| baseline.permits_checkpoints(&request.conn))
        .transpose()?
        .unwrap_or(true)
        || !request.plugins.is_empty()
        || !catalog_unchanged(&request.conn, request.linux_catalog)?
        || request.candidates.iter().any(|candidate| {
            capability_for_candidate(request.selected, candidate)
                .is_none_or(|capability| !request.checkpoints.has_candidate(candidate, capability))
        })
    {
        return Ok(None);
    }
    ensure_not_cancelled(request.cancel)?;
    let mut state = ExtractionState::new(request.selected);
    record_preload_warnings(request.selected, request.preloads, &mut state);
    progress.begin_extraction();
    for candidate in request.candidates {
        ensure_not_cancelled(request.cancel)?;
        replay_candidate(&request, candidate, &mut state, progress);
    }
    Ok(Some(state))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn finalize_reuse(
    conn: &(impl SourceReadAccess + ?Sized),
    state: ExtractionState,
    discovery_elapsed_ms: u64,
    plugin_loads: Vec<PluginLoadRecord>,
    plugin_rejections: Vec<PluginRejection>,
    cancel: &AtomicBool,
    progress: &mut ExtractionProgressReporter<'_>,
) -> Result<AnalysisExtractionExecution, AnalysisServiceError> {
    progress.begin_persisting();
    ensure_not_cancelled(cancel)?;
    let persistence_started = Instant::now();
    let failures = state.retryable_failure_count;
    let output = persistence_source::runtime::require_source_store(conn)?;
    let count = super::super::output_persistence::output_artifact_count(conn, &output)?;
    let dto = state.into_dto(count, Utc::now().to_rfc3339());
    progress.report_work(
        AnalysisWorkStageDto::ResultBuilding,
        persistence_started,
        dto.artifact_count,
        0,
        true,
    );
    if failures == 0 {
        progress.complete();
    } else {
        progress.fail(failures);
    }
    Ok(AnalysisExtractionExecution {
        output,
        dto,
        retryable_failure_count: failures,
        discovery_elapsed_ms,
        processing_elapsed_ms: 0,
        persistence_elapsed_ms: elapsed_millis(persistence_started),
        work_metrics: progress.take_work_metrics(),
        source_read_count: 0,
        source_read_elapsed_ms: 0,
        filesystem_read_metrics: Default::default(),
        rados_read_metrics: Default::default(),
        plugin_loads,
        plugin_rejections,
        plugin_extract_failures: Vec::new(),
    })
}

fn replay_candidate(
    request: &ReuseRequest<'_>,
    candidate: &EvidenceCandidate,
    state: &mut ExtractionState,
    progress: &mut ExtractionProgressReporter<'_>,
) {
    let capability = capability_for_candidate(request.selected, candidate)
        .expect("reusable candidate has a selected capability");
    let key = (
        candidate.file_id.0.clone(),
        capability.key.to_owned(),
        candidate.size,
        candidate.content_identity.clone(),
    );
    let mut result = CandidateProgressResult {
        checkpoint_hit: true,
        ..Default::default()
    };
    if let Some(warnings) = request.checkpoints.diagnostic.get(&key) {
        result.warning = !warnings.warnings.is_empty();
        state.replay_diagnostic(capability, warnings);
    } else if request.checkpoints.clean.contains(&key) {
        state.replay_clean(capability);
    } else if let Some(scan) = request.checkpoints.complete.get(&key) {
        result.artifact_count = scan.artifact_count;
        result.timeline_event_count = scan.timeline_event_count;
        result.warning = !scan.warnings.is_empty();
        state.replay_complete(capability, scan);
    }
    progress.finish_candidate(capability, candidate, result);
}

fn catalog_unchanged(
    conn: &(impl SourceReadAccess + ?Sized),
    current: Option<&LinuxCatalogMetadata>,
) -> Result<bool, AnalysisServiceError> {
    let Some(current) = current else {
        return Ok(true);
    };
    let Some(stored) = persistence_source::repositories::SourceMetaRepo::new(conn)
        .read(LINUX_CATALOG_METADATA_KEY)?
    else {
        return Ok(false);
    };
    let stored: LinuxCatalogMetadata = serde_json::from_str(&stored).map_err(|error| {
        AnalysisServiceError::Other(format!("decode Linux catalog metadata: {error}"))
    })?;
    Ok(&stored == current)
}

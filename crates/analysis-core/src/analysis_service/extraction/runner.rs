use super::browser_preload::{prepare_browser_preload, BrowserPreloadContext};
use super::candidate_order::order_candidates_for_extraction;
use super::candidate_processing::{
    capability_for_candidate, discovery_categories, encrypted_candidate_warning,
    process_candidates, CandidateProcessingContext, CandidateSource, ExistingCheckpoints,
    PreloadContexts,
};
use super::checkpoint_validation::existing_complete_scan_keys;
use super::linux::{resolve_linux_log_time, LinuxLogTimeContext};
use super::native_output;
use super::output_persistence::resolve_output_data_source_id;
use super::preparation::prepare_registry_preload;
use super::progress::{
    ExtractionProgressReporter, ExtractionProgressState, ExtractionProgressUpdate,
};
use super::registry_preload::RegistryPreloadContext;
use super::state::{existing_clean_scan_keys, existing_diagnostic_scan_keys, ExtractionState};
use super::{CandidateReadResult, PluginExtractFailure, PluginLoadRecord};
use crate::analysis_service::cancellation::ensure_not_cancelled;
use crate::analysis_service::candidates::{
    discover_plugin_candidates, EvidenceCandidate, LinuxCatalogMetadata, PreparationCatalog,
};
use crate::analysis_service::capability::{AnalysisCapability, CandidateReadPolicy};
use crate::analysis_service::error::AnalysisServiceError;
use crate::analysis_service::platforms::analyzer_for;
use analysis_plugins::plugin_loader::{PluginExtractor, PluginLoadReport, PluginRejection};
use artifacts_core::ArtifactExtractor;
use domain::analysis_query::{
    AnalysisExtractionRunDto, AnalysisWorkProgressDto, AnalysisWorkStageDto,
};
use domain::DataSourcePlatform;
use evidence_access::file_service::FileServiceError;
use persistence_source::{SourceReadAccess, SourceReadView, SourceWriteSession};
use std::sync::atomic::AtomicBool;
use std::time::Instant;

mod dependency_identity;
mod dependency_inputs;
mod discovery;
mod empty;
mod finalization;
mod observations;
mod prepared;
mod processing;
mod reuse;

pub(crate) use self::prepared::{finalize_analysis_extraction, PreparedExtractionRun};

use self::discovery::{
    begin_streamed_output, build_magic_probe, discover_run_candidates, guarded_candidate_reader,
    load_checkpoint_scans,
};
use self::finalization::load_run_plugins;
use self::observations::{record_preload_warnings, register_candidates};
pub struct AnalysisExtractionExecution {
    pub(crate) output: persistence_source::store::SourceReadHandle,
    pub dto: AnalysisExtractionRunDto,
    pub retryable_failure_count: u64,
    pub discovery_elapsed_ms: u64,
    pub processing_elapsed_ms: u64,
    pub persistence_elapsed_ms: u64,
    pub work_metrics: Vec<AnalysisWorkProgressDto>,
    pub source_read_count: u64,
    pub source_read_elapsed_ms: u64,
    pub filesystem_read_metrics: evidence_core::FileSystemReadMetrics,
    pub rados_read_metrics: ceph_reconstruction::ceph_reconstruction::RadosProviderReadMetrics,
    /// Plugins that loaded for this run (audit: `plugin.load`).
    pub plugin_loads: Vec<PluginLoadRecord>,
    /// Plugin DLLs refused during this run (audit: `plugin.reject`).
    pub plugin_rejections: Vec<PluginRejection>,
    /// Plugin extraction failures (audit: `plugin.extract_failed`).
    pub plugin_extract_failures: Vec<PluginExtractFailure>,
}

impl AnalysisExtractionExecution {
    pub fn output_read_handle(&self) -> persistence_source::store::SourceReadHandle {
        self.output.clone()
    }

    pub fn plugin_policy_identity(&self) -> String {
        crate::analysis_service::plugin_identity::policy_for_modules(
            self.plugin_loads.iter().map(|plugin| plugin.module.clone()),
        )
    }
}
#[allow(clippy::too_many_arguments)]
pub(crate) fn prepare_analysis_extraction_with_source_and_progress<E: Into<FileServiceError>>(
    conn: &mut SourceWriteSession,
    _case_id: &str,
    platform: DataSourcePlatform,
    categories: &[&str],
    baseline: Option<&super::AnalysisBaseline>,
    cancel_token: &AtomicBool,
    browser_password: Option<&str>,
    max_workers: Option<usize>,
    plugins: &dyn Fn() -> PluginLoadReport,
    progress: &mut dyn FnMut(ExtractionProgressUpdate),
    mut file_reader: impl FnMut(&EvidenceCandidate, usize) -> Result<CandidateSource, E>,
) -> Result<PreparedExtractionRun, AnalysisServiceError> {
    // An error here has joined scheduler workers and dropped any unpublished
    // generation. Only that boundary may restart; never replay finalization.
    super::scheduler::retry_payload_contention(max_workers, cancel_token, |workers| {
        prepare_analysis_extraction_inner(
            conn,
            _case_id,
            platform,
            categories,
            baseline,
            cancel_token,
            browser_password,
            workers,
            progress,
            |candidate, read_limit| file_reader(candidate, read_limit).map_err(Into::into),
            plugins,
        )
    })
}

#[allow(clippy::too_many_arguments)]
fn prepare_analysis_extraction_inner(
    conn: &mut SourceWriteSession,
    _case_id: &str,
    platform: DataSourcePlatform,
    categories: &[&str],
    baseline: Option<&super::AnalysisBaseline>,
    cancel_token: &AtomicBool,
    browser_password: Option<&str>,
    max_workers: Option<usize>,
    progress: &mut dyn FnMut(ExtractionProgressUpdate),
    mut file_reader: impl FnMut(&EvidenceCandidate, usize) -> CandidateReadResult,
    plugin_loader: &dyn Fn() -> PluginLoadReport,
) -> Result<PreparedExtractionRun, AnalysisServiceError> {
    let discovery_started = Instant::now();
    ensure_not_cancelled(cancel_token)?;
    let mut selected = analyzer_for(platform)?.select_capabilities(categories)?;
    let (plugins, plugin_loads, plugin_rejections) =
        load_run_plugins(platform, &mut selected, plugin_loader);
    let plugin_extractors = plugins.iter().collect::<Vec<_>>();
    let mut progress_reporter = ExtractionProgressReporter::new(platform, &selected, progress);
    progress_reporter.emit_discovering();
    let (candidates, linux_catalog, preparation_catalog) = {
        let mut magic_probe = build_magic_probe(&mut file_reader);
        discover_run_candidates(
            conn,
            platform,
            &selected,
            &plugin_extractors,
            cancel_token,
            &mut progress_reporter,
            &mut magic_probe,
        )?
    };
    if candidates.is_empty() && linux_catalog.is_none() {
        return Ok(PreparedExtractionRun::empty(
            selected,
            discovery_started,
            plugin_loads,
            plugin_rejections,
            progress_reporter.into_state(),
        ));
    }
    register_candidates(&mut progress_reporter, &selected, &candidates);
    progress_reporter.emit_preparing();
    prepare_discovered_candidates(
        conn,
        platform,
        &selected,
        candidates,
        linux_catalog,
        preparation_catalog,
        cancel_token,
        browser_password,
        max_workers,
        progress_reporter,
        file_reader,
        discovery_started,
        &plugin_extractors,
        plugin_loads,
        plugin_rejections,
        baseline,
    )
}

/// Preload, stream, and process a discovery result into a discardable run.
#[allow(clippy::too_many_arguments)]
fn prepare_discovered_candidates(
    conn: &mut SourceWriteSession,
    platform: DataSourcePlatform,
    selected: &[AnalysisCapability],
    mut candidates: Vec<EvidenceCandidate>,
    linux_catalog: Option<LinuxCatalogMetadata>,
    preparation_catalog: PreparationCatalog,
    cancel_token: &AtomicBool,
    browser_password: Option<&str>,
    max_workers: Option<usize>,
    mut progress_reporter: ExtractionProgressReporter<'_>,
    mut file_reader: impl FnMut(&EvidenceCandidate, usize) -> CandidateReadResult,
    discovery_started: Instant,
    plugin_extractors: &[&PluginExtractor],
    plugin_loads: Vec<PluginLoadRecord>,
    plugin_rejections: Vec<PluginRejection>,
    baseline: Option<&super::AnalysisBaseline>,
) -> Result<PreparedExtractionRun, AnalysisServiceError> {
    let checkpoint_scans = load_checkpoint_scans(conn, &mut progress_reporter, baseline)?;
    let checkpoints = checkpoint_scans.existing();
    let preloads = {
        let mut dependency_reader =
            guarded_candidate_reader(dependency_inputs::reuse(&mut file_reader));
        dependency_identity::annotate(
            &mut candidates,
            &preparation_catalog,
            browser_password,
            cancel_token,
            &mut dependency_reader,
        )?;
        prepare_run_preloads(
            platform,
            &candidates,
            selected,
            &checkpoints,
            &preparation_catalog,
            &mut progress_reporter,
            cancel_token,
            browser_password,
            &mut dependency_reader,
            max_workers,
        )?
    };
    let mut guarded_file_reader = guarded_candidate_reader(file_reader);
    preloads.systemd.annotate(&mut candidates);
    ensure_not_cancelled(cancel_token)?;
    if let Some(state) = reuse::prepare_reuse(
        reuse::ReuseRequest {
            conn: conn.read(),
            baseline,
            selected,
            candidates: &candidates,
            linux_catalog: linux_catalog.as_ref(),
            checkpoints: &checkpoints,
            preloads: &preloads,
            plugins: plugin_extractors,
            cancel: cancel_token,
        },
        &mut progress_reporter,
    )? {
        return Ok(PreparedExtractionRun::reused(
            state,
            elapsed_millis(discovery_started),
            plugin_loads,
            plugin_rejections,
            progress_reporter.into_state(),
        ));
    }
    let output = begin_streamed_output(conn, cancel_token, &mut progress_reporter, baseline)?;
    let (state, output, discovery_elapsed_ms, processing_elapsed_ms) = processing::prepare(
        conn,
        selected,
        candidates,
        linux_catalog,
        &checkpoints,
        &preloads,
        output,
        &mut guarded_file_reader,
        &mut progress_reporter,
        discovery_started,
        plugin_extractors,
        cancel_token,
        max_workers,
    )?;
    Ok(PreparedExtractionRun::pending(
        state,
        output,
        preloads.systemd,
        discovery_elapsed_ms,
        processing_elapsed_ms,
        plugin_loads,
        plugin_rejections,
        progress_reporter.into_state(),
    ))
}

/// Owned preload contexts for one extraction run.
struct RunPreloads {
    systemd: super::systemd_preload::SystemdPreload,
    registry: RegistryPreloadContext,
    browser: BrowserPreloadContext,
    linux_log_time: LinuxLogTimeContext,
    timezone_warnings: Vec<String>,
}

impl RunPreloads {
    fn as_refs(&self) -> PreloadContexts<'_> {
        PreloadContexts {
            systemd: Some(&self.systemd),
            registry: &self.registry,
            browser: &self.browser,
            linux_log_time: &self.linux_log_time,
        }
    }
}

/// Build registry/browser preloads and resolve Linux log timezone.
#[allow(clippy::too_many_arguments)]
fn prepare_run_preloads(
    platform: DataSourcePlatform,
    candidates: &[EvidenceCandidate],
    selected: &[AnalysisCapability],
    checkpoints: &ExistingCheckpoints<'_>,
    catalog: &PreparationCatalog,
    progress: &mut ExtractionProgressReporter<'_>,
    cancel_token: &AtomicBool,
    browser_password: Option<&str>,
    file_reader: &mut impl FnMut(&EvidenceCandidate, usize) -> CandidateReadResult,
    max_workers: Option<usize>,
) -> Result<RunPreloads, AnalysisServiceError> {
    let started = Instant::now();
    let registry =
        prepare_registry_preload(candidates, selected, checkpoints, cancel_token, file_reader)?;
    progress.report_work(
        AnalysisWorkStageDto::RegistryPreload,
        started,
        registry.prepared_records(),
        0,
        true,
    );
    let pending_browser = candidates
        .iter()
        .filter(|candidate| {
            candidate.category == "BrowserHistory"
                && capability_for_candidate(selected, candidate)
                    .is_some_and(|capability| !checkpoints.has_candidate(candidate, capability))
        })
        .cloned()
        .collect::<Vec<_>>();
    let started = Instant::now();
    let browser = prepare_browser_preload(
        catalog,
        &registry,
        &pending_browser,
        cancel_token,
        browser_password,
        file_reader,
    )?;
    progress.report_work(
        AnalysisWorkStageDto::BrowserPreload,
        started,
        pending_browser.len() as u64,
        0,
        true,
    );
    let started = Instant::now();
    let systemd = if platform == DataSourcePlatform::Linux
        && selected
            .iter()
            .any(|capability| capability.key == "LinuxSystemConfig")
    {
        super::systemd_preload::prepare(
            catalog,
            candidates,
            cancel_token,
            file_reader,
            max_workers,
        )?
    } else {
        super::systemd_preload::SystemdPreload::default()
    };
    progress.report_work(
        AnalysisWorkStageDto::SystemdPreload,
        started,
        systemd.identities.len() as u64,
        0,
        true,
    );
    let started = Instant::now();
    let (linux_log_time, timezone_warnings) = if platform == DataSourcePlatform::Linux {
        resolve_linux_log_time(catalog, cancel_token, file_reader)?
    } else {
        (LinuxLogTimeContext::utc(), Vec::new())
    };
    progress.report_work(AnalysisWorkStageDto::TimezonePreload, started, 0, 0, true);
    Ok(RunPreloads {
        systemd,
        registry,
        browser,
        linux_log_time,
        timezone_warnings,
    })
}

fn elapsed_millis(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
#[path = "../../../tests/unit/analysis_service/extraction/runner.rs"]
mod tests;

mod analysis_baseline;
mod artifact_query;
mod attr_mapping;
mod baseline_validation;
pub(crate) mod browser;
mod browser_catalog;
mod browser_lsa;
mod browser_preload;
mod candidate_order;
mod candidate_processing;
mod checkpoint_validation;
pub(crate) mod confirmed_result;
pub(crate) mod containerd_images;
pub(crate) mod email;
pub(crate) mod evtx;
pub(crate) mod linux;
pub(crate) use linux::uses_streaming_text_log;
mod linux_sections;
pub(crate) use linux_sections::is_linux_ssh_content_path;
mod native_output;
mod observability;
mod output_digest;
mod output_persistence;
mod plugin;
mod preparation;
mod progress;
pub(crate) mod query_source;
mod reader;
pub(crate) mod registry;
mod registry_preload;
mod replacement_index;
mod runner;
mod scheduler;
pub(crate) use scheduler::source_extraction_gate;
mod state;
mod summary;
mod systemd_preload;
pub(crate) mod windows_native;

pub use self::analysis_baseline::AnalysisBaseline;
#[cfg(feature = "test-fixtures")]
pub use self::evtx::extract_evtx_candidate;
pub use self::linux::extract_linux_candidate;
pub use self::native_output::{
    GenerationPublicationGuard, StagedGeneration as StagedSourceGeneration,
};
pub(crate) use self::progress::{ExtractionProgressUpdate, PERSISTING_DETAIL};
pub(crate) use self::reader::{encrypted_candidate_warning, CandidateReadResult, CandidateSource};
pub use self::registry::extract_registry_candidate;
pub use self::runner::AnalysisExtractionExecution;
pub(crate) use self::runner::{
    finalize_analysis_extraction, prepare_analysis_extraction_with_source_and_progress,
    PreparedExtractionRun,
};
pub use self::summary::warm_linux_artifact_summary;
pub use self::summary::{
    get_browser_history_summary, get_email_extraction_summary, get_evtx_event_summary,
    get_linux_artifact_summary, get_linux_system_config_page, get_plugin_family_entries,
    get_registry_extraction_summary, get_registry_structured_summary, list_plugin_modules,
};
#[cfg(feature = "test-fixtures")]
pub use self::windows_native::extract as extract_windows_candidate;
use super::error::AnalysisServiceError;
use domain::{Artifact, TimelineEvent};

pub fn stage_native_records(
    conn: &(impl persistence_source::SourceReadAccess + ?Sized),
    case_root: &std::path::Path,
    source_id: &str,
    artifacts: &[Artifact],
    events: &[TimelineEvent],
) -> Result<StagedSourceGeneration, AnalysisServiceError> {
    native_output::stage(conn, case_root, source_id, artifacts, events, &[])
}

/// Prepare a verified mutable generation without changing its SQL publication.
pub fn stage_source_generation(
    conn: &(impl persistence_source::SourceReadAccess + ?Sized),
    source_id: &str,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<StagedSourceGeneration, AnalysisServiceError> {
    stage_source_generation_with_progress(conn, source_id, cancel, |_| {})
}

pub fn stage_source_generation_with_progress(
    conn: &(impl persistence_source::SourceReadAccess + ?Sized),
    source_id: &str,
    cancel: &std::sync::atomic::AtomicBool,
    progress: impl FnMut(persistence_source::store::SourceCloneProgress),
) -> Result<StagedSourceGeneration, AnalysisServiceError> {
    native_output::begin_streaming(conn, source_id, cancel, progress)?.seal(cancel, |_, _| {})
}

#[derive(Default)]
pub struct ExtractionOutcome {
    pub artifacts: Vec<Artifact>,
    pub timeline_events: Vec<TimelineEvent>,
    pub warnings: Vec<String>,
    pub diagnostic_counts: domain::analysis_query::AnalysisDiagnosticCountsDto,
}

/// One plugin `meow_plugin_extract` failure during an analysis run. Surfaced
/// as a run warning and audited by the use-case layer (`plugin.extract_failed`).
#[derive(Debug, Clone)]
pub struct PluginExtractFailure {
    pub(crate) plugin_id: String,
    pub(crate) source_path: String,
    pub(crate) error: String,
}

/// One plugin DLL that passed the ABI handshake during an analysis run.
#[derive(Debug, Clone)]
pub struct PluginLoadRecord {
    pub(crate) module: analysis_plugins::plugin_loader::PluginModuleMeta,
}

impl PluginLoadRecord {
    pub fn plugin_id(&self) -> &str {
        &self.module.plugin_id
    }

    pub fn plugin_version(&self) -> &str {
        &self.module.plugin_version
    }
}

use super::*;

pub(crate) struct PreparedExtractionRun(PreparedExtractionKind);

pub(super) enum PreparedExtractionKind {
    Empty {
        selected: Vec<AnalysisCapability>,
        discovery_started: Instant,
        plugin_loads: Vec<PluginLoadRecord>,
        plugin_rejections: Vec<PluginRejection>,
        progress: ExtractionProgressState,
    },
    Reused {
        state: ExtractionState,
        discovery_elapsed_ms: u64,
        plugin_loads: Vec<PluginLoadRecord>,
        plugin_rejections: Vec<PluginRejection>,
        progress: ExtractionProgressState,
    },
    Pending {
        state: ExtractionState,
        output: Box<native_output::StreamingGeneration>,
        systemd: super::super::systemd_preload::SystemdPreload,
        discovery_elapsed_ms: u64,
        processing_elapsed_ms: u64,
        plugin_loads: Vec<PluginLoadRecord>,
        plugin_rejections: Vec<PluginRejection>,
        progress: ExtractionProgressState,
    },
}

impl PreparedExtractionRun {
    pub(super) fn empty(
        selected: Vec<AnalysisCapability>,
        discovery_started: Instant,
        plugin_loads: Vec<PluginLoadRecord>,
        plugin_rejections: Vec<PluginRejection>,
        progress: ExtractionProgressState,
    ) -> Self {
        Self(PreparedExtractionKind::Empty {
            selected,
            discovery_started,
            plugin_loads,
            plugin_rejections,
            progress,
        })
    }

    pub(super) fn reused(
        state: ExtractionState,
        discovery_elapsed_ms: u64,
        plugin_loads: Vec<PluginLoadRecord>,
        plugin_rejections: Vec<PluginRejection>,
        progress: ExtractionProgressState,
    ) -> Self {
        Self(PreparedExtractionKind::Reused {
            state,
            discovery_elapsed_ms,
            plugin_loads,
            plugin_rejections,
            progress,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn pending(
        state: ExtractionState,
        output: native_output::StreamingGeneration,
        systemd: super::super::systemd_preload::SystemdPreload,
        discovery_elapsed_ms: u64,
        processing_elapsed_ms: u64,
        plugin_loads: Vec<PluginLoadRecord>,
        plugin_rejections: Vec<PluginRejection>,
        progress: ExtractionProgressState,
    ) -> Self {
        Self(PreparedExtractionKind::Pending {
            state,
            output: Box::new(output),
            systemd,
            discovery_elapsed_ms,
            processing_elapsed_ms,
            plugin_loads,
            plugin_rejections,
            progress,
        })
    }
}

pub(crate) fn finalize_analysis_extraction(
    conn: &mut SourceWriteSession,
    baseline: Option<&super::super::AnalysisBaseline>,
    cancel_token: &AtomicBool,
    progress: &mut dyn FnMut(ExtractionProgressUpdate),
    prepared: PreparedExtractionRun,
) -> Result<AnalysisExtractionExecution, AnalysisServiceError> {
    match prepared.0 {
        PreparedExtractionKind::Empty {
            selected,
            discovery_started,
            plugin_loads,
            plugin_rejections,
            progress: state,
        } => {
            let mut reporter = ExtractionProgressReporter::from_state(state, progress);
            empty::complete_empty_run(
                empty::EmptyRun {
                    conn,
                    selected: &selected,
                    discovery_started,
                    plugin_loads,
                    plugin_rejections,
                    cancel_token,
                    baseline,
                },
                &mut reporter,
            )
        }
        PreparedExtractionKind::Reused {
            state,
            discovery_elapsed_ms,
            plugin_loads,
            plugin_rejections,
            progress: progress_state,
        } => {
            let mut reporter = ExtractionProgressReporter::from_state(progress_state, progress);
            reuse::finalize_reuse(
                conn,
                state,
                discovery_elapsed_ms,
                plugin_loads,
                plugin_rejections,
                cancel_token,
                &mut reporter,
            )
        }
        PreparedExtractionKind::Pending {
            state,
            output,
            systemd,
            discovery_elapsed_ms,
            processing_elapsed_ms,
            plugin_loads,
            plugin_rejections,
            progress: progress_state,
        } => {
            let mut reporter = ExtractionProgressReporter::from_state(progress_state, progress);
            let result = finalization::persist_processed_output(
                conn,
                state,
                *output,
                &mut reporter,
                discovery_elapsed_ms,
                processing_elapsed_ms,
                plugin_loads,
                plugin_rejections,
                cancel_token,
            )?;
            systemd.persist_markers(conn)?;
            Ok(result)
        }
    }
}

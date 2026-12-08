use std::sync::{Arc, OnceLock};

use analysis_plugins::plugin_loader::{load_all_report, PluginLoadReport};
use domain::DataSourcePlatform;
use evidence_access::bitlocker_runtime::BitLockerUnlockRegistry;
use evidence_access::file_service::SourceReadContext;

/// Runtime-only evidence capabilities available to an interactive analysis run.
///
/// Verified BitLocker keys remain in the process registry; this value never
/// contains credentials or persists plaintext material.
#[derive(Clone, Default)]
pub struct AnalysisSourceReadRuntime {
    bitlocker_runtime: Option<Arc<BitLockerUnlockRegistry>>,
    max_workers: Option<usize>,
    plugins: Arc<OnceLock<PluginLoadReport>>,
}

impl AnalysisSourceReadRuntime {
    #[must_use]
    pub fn with_bitlocker_runtime(runtime: Arc<BitLockerUnlockRegistry>) -> Self {
        Self {
            bitlocker_runtime: Some(runtime),
            ..Self::default()
        }
    }

    #[must_use]
    pub fn with_max_workers(mut self, max_workers: Option<usize>) -> Self {
        self.max_workers = max_workers;
        self
    }

    #[must_use]
    pub fn with_plugins(mut self, plugins: PluginLoadReport) -> Self {
        self.plugins = Arc::new(OnceLock::from(plugins));
        self
    }

    pub fn plugin_policy_identity(&self, platform: DataSourcePlatform) -> String {
        super::super::plugin_identity::plugin_policy_identity(
            platform,
            self.plugins.get_or_init(load_all_report),
        )
    }

    pub(crate) fn plugin_report(&self) -> PluginLoadReport {
        self.plugins.get_or_init(load_all_report).clone()
    }

    pub(super) fn max_workers(&self) -> Option<usize> {
        self.max_workers
    }

    /// Binds the runtime-only BitLocker capabilities to a source read context.
    ///
    /// Hosted by callers outside this crate (for example the app-services
    /// evidence scan) that perform their own artifact extraction loop.
    pub fn bind<'a>(&self, reader: SourceReadContext<'a>) -> SourceReadContext<'a> {
        match &self.bitlocker_runtime {
            Some(runtime) => reader.with_bitlocker_runtime(Arc::clone(runtime)),
            None => reader,
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/analysis_service/runtime.rs"]
mod tests;

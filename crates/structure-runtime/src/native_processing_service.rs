//! Individual source-processing use cases consumed by structure activities.

mod admission;
mod android;
mod artifact_categories;
mod artifact_metrics;
mod artifacts;
mod error;
mod execution;
pub(crate) mod graph;
pub(crate) mod platform;
mod progress;
mod publication;
mod record_sets;
mod result;
pub(crate) mod search;
pub(crate) mod timeline;

use std::{path::Path, sync::atomic::AtomicBool, sync::Arc};

use domain::structure::SourceCaptureRef;
use source_kernel::source_runtime::SourceReadScope;

use import_core::processing::ImportAnalysisMode;

pub use ::timeline::TimelineProjectionPolicy;
pub use error::NativeProcessingError;
pub(crate) use execution::execute_in_run;
pub use execution::execute_native_processing;
use import_core::processing::ProcessingPublicationError;
pub use progress::NativeProcessingProgress;
pub use publication::publish_processing_capability;
pub(crate) use record_sets::TimelineDigests;
pub use result::{
    NativeProcessingCounts, NativeProcessingManifest, NativeProcessingRecordSet,
    NativeProcessingResult,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NativeProcessingKind {
    Graph,
    Platform,
    Artifacts,
    Plugins,
    Search,
    Timeline,
    Email,
    Android,
}

impl NativeProcessingKind {
    pub(crate) fn uses_plugins(self) -> bool {
        matches!(self, Self::Artifacts | Self::Plugins)
    }

    pub(super) fn extracts_artifacts(self) -> bool {
        self.uses_plugins() || self == Self::Email
    }

    pub fn producer_policy(self) -> &'static str {
        match self {
            Self::Graph => "source-file-graph-v1",
            Self::Platform => "registered-platform-v1",
            Self::Artifacts | Self::Email => {
                analysis_core::analysis_service::analysis_extraction_policy_identity()
            }
            Self::Plugins => "native-plugin-analysis-v1",
            Self::Search => "complete-file-metadata-index-v3",
            Self::Timeline => "macb-only-timeline-v2",
            Self::Android => "android.system-packages.v1",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Graph => "graph",
            Self::Platform => "platform",
            Self::Artifacts => "artifacts",
            Self::Plugins => "plugins",
            Self::Search => "search",
            Self::Timeline => "timeline",
            Self::Email => "email",
            Self::Android => "android",
        }
    }
}

pub struct NativeProcessingRequest<'a> {
    pub case_conn: &'a mut persistence_sqlite::CaseWriteSession,
    pub case_root: &'a Path,
    pub capture: SourceCaptureRef,
    pub scope: SourceReadScope,
    pub cancel: Arc<AtomicBool>,
    pub run_budget: source_kernel::resources::ResourcePool,
    pub kind: NativeProcessingKind,
    pub analysis_mode: ImportAnalysisMode,
    pub projection_policy: TimelineProjectionPolicy,
    pub max_workers: Option<usize>,
    pub read_runtime: analysis_core::analysis_service::AnalysisSourceReadRuntime,
    pub run_id: &'a str,
    pub progress: Option<&'a dyn NativeProcessingProgress>,
}

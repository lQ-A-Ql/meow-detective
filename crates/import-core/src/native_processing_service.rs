//! Individual source-processing use cases consumed by structure activities.

mod admission;
mod android;
mod artifact_metrics;
mod artifacts;
mod error;
mod execution;
pub(crate) mod graph;
pub(crate) mod platform;
mod progress;
mod publication;
mod publication_error;
mod record_sets;
mod result;
pub(crate) mod search;
mod search_content;
mod search_content_budget;
mod search_content_workspace;
pub(crate) mod timeline;

use std::{path::Path, sync::atomic::AtomicBool, sync::Arc};

use domain::structure::SourceCaptureRef;
use source_kernel::source_runtime::read_scope::SourceReadScope;

use crate::import_analysis::ImportAnalysisMode;

pub use ::timeline::TimelineProjectionPolicy;
pub use error::NativeProcessingError;
pub use execution::execute_native_processing;
pub use progress::NativeProcessingProgress;
pub use publication::publish_processing_capability;
pub use publication_error::ProcessingPublicationError;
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
    pub fn producer_policy(self) -> &'static str {
        use persistence_sqlite::repositories::processing_phase_repo::ProcessingPhase;
        let phase = match self {
            Self::Graph => ProcessingPhase::Graph,
            Self::Platform => ProcessingPhase::Platform,
            Self::Artifacts | Self::Email => ProcessingPhase::Artifacts,
            Self::Plugins => return "native-plugin-analysis-v1",
            Self::Search => ProcessingPhase::Search,
            Self::Timeline => ProcessingPhase::Timeline,
            Self::Android => return "android.system-packages.v1",
        };
        crate::source_processing::fingerprint::phase_policy_version(phase)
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
    pub run_budget: source_kernel::resource_budget::ResourcePool,
    pub kind: NativeProcessingKind,
    pub analysis_mode: ImportAnalysisMode,
    pub projection_policy: TimelineProjectionPolicy,
    pub max_workers: Option<usize>,
    pub read_runtime: analysis_core::analysis_service::AnalysisSourceReadRuntime,
    pub run_id: &'a str,
    pub progress: Option<&'a dyn NativeProcessingProgress>,
}

//! Native source processing, phase coordination and search-index policy.

pub use crate::import_analysis::{
    content_budget_for_mode, current_rss_mb, default_memory_hard_limit_mb,
    default_memory_soft_limit_mb, peak_rss_mb, replace_index_generation, run_search_index_phase,
    ContentBudget, ImportAnalysisError, ImportAnalysisMode, JobOutcomeCounts,
    SearchIndexPhaseOptions, SearchIndexPhaseStats,
};
pub use crate::native_processing_service::{
    execute_native_processing, publish_processing_capability, NativeProcessingCounts,
    NativeProcessingError, NativeProcessingKind, NativeProcessingManifest,
    NativeProcessingProgress, NativeProcessingRecordSet, NativeProcessingRequest,
    NativeProcessingResult, ProcessingPublicationError, TimelineProjectionPolicy,
};
pub use crate::source_processing::{
    catalog_phase_is_current, PhaseClaim, ProcessingPhaseAttempt, ProcessingPhaseHeartbeat,
    ProcessingPhaseRunner,
};

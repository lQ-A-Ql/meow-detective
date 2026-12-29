//! Capability publication and search-index policy.

#[cfg(feature = "test-fixtures")]
pub use crate::import_analysis::run_search_index_phase;
pub use crate::import_analysis::search_policy::{
    mime_hint_for_entry, search_budget_allows_file, should_read_text_index,
};
pub use crate::import_analysis::{
    acquire_search_index_read, content_budget_for_mode, current_rss_mb, peak_rss_mb,
    quiesce_search_index_dir, register_search_index_evictor, replace_index_generation,
    run_search_index_phase_for_mode, same_search_index_dir, ContentBudget, ImportAnalysisError,
    ImportAnalysisMode, JobOutcomeCounts, SampledSearchContent, SearchIndexBuildLock,
    SearchIndexPhaseOptions, SearchIndexPhaseStats, SearchIndexPublication, SearchIndexReadGuard,
    SearchIndexReaderEvictor, SearchIndexWriteGuard,
};
pub use crate::import_pipeline::capability::mark_capability;
pub use crate::publication_error::ProcessingPublicationError;

//! Native search indexing and content selection policy.

mod budget;
mod error;
mod options;
mod search_build_lock;
mod search_content;
mod search_index_gate;
mod search_phase;
pub(crate) mod search_policy;

pub use budget::{content_budget_for_mode, ContentBudget};
pub use error::ImportAnalysisError;
pub use options::{ImportAnalysisMode, JobOutcomeCounts};
pub use options::{SearchIndexPhaseOptions, SearchIndexPhaseStats};
pub use search_build_lock::SearchIndexBuildLock;
pub use search_content::SampledSearchContent;
pub use search_index_gate::{
    acquire_search_index_read, quiesce_search_index_dir, register_search_index_evictor,
    same_search_index_dir, SearchIndexReadGuard, SearchIndexReaderEvictor, SearchIndexWriteGuard,
};
pub use search_phase::{
    replace_index_generation, run_search_index_phase, run_search_index_phase_for_mode,
    SearchIndexPublication,
};
pub use source_kernel::resources::current_rss_mb;
pub use source_kernel::resources::default_memory_hard_limit_mb;
pub use source_kernel::resources::default_memory_soft_limit_mb;
pub use source_kernel::resources::peak_rss_mb;

#[cfg(test)]
#[path = "../../tests/unit/import_analysis/mod.rs"]
mod tests;

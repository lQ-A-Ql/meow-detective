//! Native search indexing and content selection policy.

mod budget;
pub mod error;
mod options;
mod search_phase;
pub(crate) mod search_policy;

pub use budget::{content_budget_for_mode, ContentBudget};
pub use error::ImportAnalysisError;
pub use options::{ImportAnalysisMode, JobOutcomeCounts};
pub use options::{SearchIndexPhaseOptions, SearchIndexPhaseStats};
pub use search_phase::{replace_index_generation, run_search_index_phase};
pub use source_kernel::resources::current_rss_mb;
pub use source_kernel::resources::default_memory_hard_limit_mb;
pub use source_kernel::resources::default_memory_soft_limit_mb;
pub use source_kernel::resources::peak_rss_mb;

#[cfg(test)]
#[path = "../../tests/unit/import_analysis/mod.rs"]
mod tests;

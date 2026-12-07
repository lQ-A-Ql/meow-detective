use domain::{DataSourceId, DataSourcePlatform};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ImportAnalysisMode {
    #[default]
    MetadataOnly,
    BudgetedContent,
    FullContent,
}

impl ImportAnalysisMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MetadataOnly => "metadataOnly",
            Self::BudgetedContent => "budgetedContent",
            Self::FullContent => "fullContent",
        }
    }

    pub fn allows_content(self) -> bool {
        !matches!(self, Self::MetadataOnly)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobOutcomeCounts {
    pub warning_count: u32,
    pub skipped_count: u32,
    pub failed_count: u32,
}

impl JobOutcomeCounts {
    pub fn add_warnings(&mut self, count: usize) {
        self.warning_count = self.warning_count.saturating_add(count as u32);
    }

    pub fn add_skipped(&mut self, count: u32) {
        self.skipped_count = self.skipped_count.saturating_add(count);
    }

    pub fn add_failed(&mut self, count: u32) {
        self.failed_count = self.failed_count.saturating_add(count);
    }

    pub fn is_partial(&self) -> bool {
        self.warning_count > 0 || self.skipped_count > 0 || self.failed_count > 0
    }
}

#[derive(Clone)]
pub struct SearchIndexPhaseOptions {
    pub scope: source_kernel::source_runtime::read_scope::SourceReadScope,
    pub publication_lease: Option<source_kernel::source_runtime::SourcePublicationLease>,
    pub case_root: PathBuf,
    pub db_path: PathBuf,
    pub data_source_id: DataSourceId,
    pub platform: DataSourcePlatform,
    pub index_dir: PathBuf,
    pub cancel_token: Arc<AtomicBool>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SearchIndexPhaseStats {
    pub eligible_count: u64,
    pub indexed_count: u64,
    pub skipped_count: u64,
    pub failed_count: u64,
}

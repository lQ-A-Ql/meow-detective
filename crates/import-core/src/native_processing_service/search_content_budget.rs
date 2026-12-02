use domain::{DataSourcePlatform, FileEntry};
use sha2::Sha256;

use crate::import_analysis::{
    search_policy::{search_budget_allows_file, should_read_text_index},
    ContentBudget,
};

#[derive(Default)]
pub(super) struct ContentQuota {
    pub files: u64,
    pub bytes: u64,
    pub indexed: u64,
    pub skipped: u64,
    pub digest: Sha256,
}

impl ContentQuota {
    pub fn admit(
        &mut self,
        file: &FileEntry,
        platform: DataSourcePlatform,
        budget: &ContentBudget,
    ) -> bool {
        if !file.is_file() {
            return false;
        }
        let Some(size) = file.size else {
            self.skipped += 1;
            return false;
        };
        if file.encrypted
            || !should_read_text_index(file, platform)
            || !search_budget_allows_file(budget, file, platform)
            || self.indexed >= infrastructure::constants::IMPORT_TEXT_INDEX_LIMIT as u64
            || self.files >= budget.max_files
            || size > budget.max_bytes_per_file
            || size > infrastructure::constants::IMPORT_TEXT_INDEX_FILE_LIMIT_BYTES
            || self.bytes.saturating_add(size) > budget.max_bytes_total
        {
            self.skipped += 1;
            return false;
        }
        self.files += 1;
        self.bytes += size;
        true
    }
}

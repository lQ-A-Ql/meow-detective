use domain::{DataSourcePlatform, FileEntry};
use evidence_access::file_service::SourceReadSession;

use super::{
    search_policy::{mime_hint_for_entry, search_budget_allows_file, should_read_text_index},
    ContentBudget, ImportAnalysisError, ImportAnalysisMode, SearchIndexPhaseOptions,
};
use infrastructure::constants::{IMPORT_TEXT_INDEX_FILE_LIMIT_BYTES, IMPORT_TEXT_INDEX_LIMIT};

#[derive(Debug)]
pub struct SampledSearchContent {
    pub indexed_count: u64,
    pub skipped_count: u64,
    pub read_count: u64,
    pub admitted_bytes: u64,
    pub records_blake3: String,
}

pub(super) struct ContentSampler {
    reader: SourceReadSession,
    platform: DataSourcePlatform,
    budget: ContentBudget,
    quota: ContentQuota,
}

impl ContentSampler {
    pub(super) fn open(
        options: &SearchIndexPhaseOptions,
        mode: ImportAnalysisMode,
    ) -> Result<Self, ImportAnalysisError> {
        Ok(Self {
            reader: SourceReadSession::open_bound(&options.case_root, options.scope.clone())?,
            platform: options.platform,
            budget: super::content_budget_for_mode(mode),
            quota: ContentQuota::default(),
        })
    }

    pub(super) fn sample(
        &mut self,
        file: &FileEntry,
    ) -> Result<Option<String>, ImportAnalysisError> {
        if !self.quota.admit(file, self.platform, &self.budget) {
            return Ok(None);
        }
        let bytes = self.reader.with_context(|context| {
            context.read_file_header_by_id(&file.id, IMPORT_TEXT_INDEX_FILE_LIMIT_BYTES as usize)
        })?;
        let mime = mime_hint_for_entry(file, self.platform);
        let text = search::extract_text_bytes(bytes, &file.id.0, mime);
        if !text.extractable || text.content.is_empty() {
            self.quota.skipped += 1;
            return Ok(None);
        }
        for field in [&file.id.0, &file.path, &text.content, &text.encoding] {
            self.quota
                .digest
                .update(&(field.len() as u64).to_le_bytes());
            self.quota.digest.update(field.as_bytes());
        }
        self.quota.indexed += 1;
        Ok(Some(text.content))
    }

    pub(super) fn finish(self) -> SampledSearchContent {
        SampledSearchContent {
            indexed_count: self.quota.indexed,
            skipped_count: self.quota.skipped,
            read_count: self.quota.files,
            admitted_bytes: self.quota.bytes,
            records_blake3: self.quota.digest.finalize().to_hex().to_string(),
        }
    }
}

#[derive(Default)]
struct ContentQuota {
    files: u64,
    bytes: u64,
    indexed: u64,
    skipped: u64,
    digest: blake3::Hasher,
}

impl ContentQuota {
    fn admit(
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
            || self.indexed >= IMPORT_TEXT_INDEX_LIMIT as u64
            || self.files >= budget.max_files
            || size > budget.max_bytes_per_file
            || size > IMPORT_TEXT_INDEX_FILE_LIMIT_BYTES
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

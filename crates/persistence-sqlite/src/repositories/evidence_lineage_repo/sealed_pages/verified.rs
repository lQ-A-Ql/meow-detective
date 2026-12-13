use super::{LineageRepoError, LineageRepoResult, SealedLineageCursor, SealedLineagePage};
use sha2::{Digest, Sha256};

pub struct VerifiedLineagePage {
    page: SealedLineagePage,
    cursor: SealedLineageCursor,
}

impl VerifiedLineagePage {
    pub fn decode(
        bytes: &[u8],
        expected: &SealedLineageCursor,
        binding_sha256: &str,
        page_count: u64,
        max_rows: u32,
        max_bytes: u64,
    ) -> LineageRepoResult<Self> {
        if bytes.len() as u64 > max_bytes
            || expected.index >= page_count
            || hex::encode(Sha256::digest(bytes)) != expected.page_sha256
        {
            return Err(LineageRepoError::Binding("sealed lineage page bytes"));
        }
        let page: SealedLineagePage = serde_json::from_slice(bytes)?;
        if page.index != expected.index
            || page.binding_sha256 != binding_sha256
            || page.facts.is_empty()
            || page.facts.len() as u64 > u64::from(max_rows)
            || (page.index == 0) != page.previous.is_none()
            || page
                .previous
                .as_ref()
                .is_some_and(|previous| previous.index.checked_add(1) != Some(page.index))
        {
            return Err(LineageRepoError::Binding("sealed lineage page identity"));
        }
        Ok(Self {
            page,
            cursor: expected.clone(),
        })
    }

    pub fn page(&self) -> &SealedLineagePage {
        &self.page
    }

    pub fn cursor(&self) -> &SealedLineageCursor {
        &self.cursor
    }
}

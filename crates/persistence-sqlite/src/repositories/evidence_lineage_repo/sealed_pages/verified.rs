use super::{LineageRepoError, LineageRepoResult, SealedLineageCursor, SealedLineagePage};
use rayon::prelude::*;
use serde::Deserialize;
use sha2::{Digest, Sha256};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct EncodedPage<'a> {
    binding_sha256: String,
    index: u64,
    previous: Option<SealedLineageCursor>,
    #[serde(borrow)]
    facts: Vec<&'a serde_json::value::RawValue>,
}

pub struct VerifiedLineagePage {
    page: SealedLineagePage,
    cursor: SealedLineageCursor,
    fact_bytes: Vec<u32>,
}

impl VerifiedLineagePage {
    pub fn decode(
        bytes: &[u8],
        expected: &SealedLineageCursor,
        binding_sha256: &str,
        page_count: u64,
        max_rows: u32,
        max_bytes: u64,
        workers: std::num::NonZeroUsize,
    ) -> LineageRepoResult<Self> {
        if bytes.len() as u64 > max_bytes
            || expected.index >= page_count
            || hex::encode(Sha256::digest(bytes)) != expected.page_sha256
        {
            return Err(LineageRepoError::Binding("sealed lineage page bytes"));
        }
        let encoded: EncodedPage<'_> = serde_json::from_slice(bytes)?;
        if encoded.index != expected.index
            || encoded.binding_sha256 != binding_sha256
            || encoded.facts.is_empty()
            || encoded.facts.len() as u64 > u64::from(max_rows)
            || (encoded.index == 0) != encoded.previous.is_none()
            || encoded
                .previous
                .as_ref()
                .is_some_and(|previous| previous.index.checked_add(1) != Some(encoded.index))
        {
            return Err(LineageRepoError::Binding("sealed lineage page identity"));
        }
        let fact_bytes = encoded
            .facts
            .iter()
            .map(|fact| {
                u32::try_from(fact.get().len())
                    .map_err(|_| LineageRepoError::Limit("sealed lineage fact bytes"))
            })
            .collect::<LineageRepoResult<Vec<_>>>()?;
        let facts = if workers.get() == 1 {
            encoded
                .facts
                .iter()
                .map(|fact| serde_json::from_str(fact.get()))
                .collect::<Result<Vec<_>, _>>()?
        } else {
            let chunk_size = encoded.facts.len().div_ceil(workers.get());
            let batches = encoded
                .facts
                .par_chunks(chunk_size)
                .map(|facts| {
                    facts
                        .iter()
                        .map(|fact| serde_json::from_str(fact.get()))
                        .collect::<Result<Vec<_>, _>>()
                })
                .collect::<Vec<_>>();
            batches.into_iter().try_fold(
                Vec::with_capacity(encoded.facts.len()),
                |mut ordered, batch| -> LineageRepoResult<_> {
                    ordered.extend(batch?);
                    Ok(ordered)
                },
            )?
        };
        let page = SealedLineagePage {
            binding_sha256: encoded.binding_sha256,
            index: encoded.index,
            previous: encoded.previous,
            facts,
        };
        Ok(Self {
            page,
            cursor: expected.clone(),
            fact_bytes,
        })
    }

    pub fn page(&self) -> &SealedLineagePage {
        &self.page
    }

    pub fn cursor(&self) -> &SealedLineageCursor {
        &self.cursor
    }

    pub fn fact_byte_len(&self, index: usize) -> Option<usize> {
        self.fact_bytes.get(index).map(|&bytes| bytes as usize)
    }
}

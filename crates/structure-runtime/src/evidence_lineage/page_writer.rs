use std::{path::Path, sync::atomic::AtomicBool};

use domain::structure::{ResourceKind, StructureResourcePolicy};
use persistence_source::analysis_results::{ReadOnlySourcePageStorage, SourcePageStorage};
use source_kernel::resource_budget::{current_pool, ResourceError, ResourcePermit, Resources};

use super::{
    page_storage,
    pages::{
        LineageBinding, LineageManifest, LineageOrigin, LineageVerification, PreparedFact,
        StoredPage,
    },
    LineagePublicationError, LineagePublicationResult,
};

pub(super) struct PageWriter {
    pub native: SourcePageStorage,
    pub manifest: LineageManifest,
    page: StoredPage,
    fact_bytes: u64,
    permit: ResourcePermit,
}

impl PageWriter {
    pub(super) fn new(
        root: &Path,
        binding: LineageBinding,
        origin: LineageOrigin,
        verification: LineageVerification,
        policy: &StructureResourcePolicy,
        cancel: &AtomicBool,
    ) -> LineagePublicationResult<Self> {
        policy
            .validate()
            .map_err(|_| LineagePublicationError::Binding)?;
        let permit = current_pool().acquire(
            Resources {
                bytes: policy
                    .page_bytes
                    .checked_mul(2)
                    .ok_or(LineagePublicationError::Binding)?,
                ..Default::default()
            },
            Some(cancel),
        )?;
        let native = SourcePageStorage::open(
            root,
            binding.receipt.generation().source_revision(),
            origin.scope(),
        )?;
        let page = StoredPage {
            binding_sha256: page_storage::binding_digest(&binding)?,
            index: 0,
            previous: None,
            facts: vec![],
        };
        Ok(Self {
            native,
            manifest: LineageManifest {
                binding,
                page_count: 0,
                fact_count: 0,
                last_page: None,
                page_rows: policy.page_rows,
                page_bytes: policy.page_bytes,
                origin,
                verification,
            },
            page,
            fact_bytes: 0,
            permit,
        })
    }

    pub(super) fn push(&mut self, fact: PreparedFact) -> LineagePublicationResult<()> {
        let bytes = serde_json::to_vec(&fact)?.len() as u64;
        if !self.page.facts.is_empty()
            && (self.page.facts.len() >= self.manifest.page_rows as usize
                || self.encoded_size(bytes)? > self.manifest.page_bytes)
        {
            self.flush()?;
        }
        let required = self.encoded_size(bytes)?;
        if required > self.manifest.page_bytes {
            return Err(ResourceError::Limit {
                resource: ResourceKind::Bytes,
                required,
                limit: self.manifest.page_bytes,
            }
            .into());
        }
        self.fact_bytes = self
            .fact_bytes
            .checked_add(bytes)
            .ok_or(LineagePublicationError::Binding)?;
        self.page.facts.push(fact);
        Ok(())
    }

    pub(super) fn flush(&mut self) -> LineagePublicationResult<()> {
        if self.page.facts.is_empty() {
            return Ok(());
        }
        let count = self.page.facts.len() as u64;
        let cursor = page_storage::write_page(&self.native, &self.manifest.binding, &self.page)?;
        self.manifest.page_count = self
            .manifest
            .page_count
            .checked_add(1)
            .ok_or(LineagePublicationError::Binding)?;
        self.manifest.fact_count = self
            .manifest
            .fact_count
            .checked_add(count)
            .ok_or(LineagePublicationError::Binding)?;
        self.manifest.last_page = Some(cursor.clone());
        self.page.index = self.manifest.page_count;
        self.page.previous = Some(cursor);
        self.page.facts.clear();
        self.fact_bytes = 0;
        Ok(())
    }

    pub(super) fn finish(mut self) -> LineagePublicationResult<SealedPages> {
        self.flush()?;
        if self.manifest.page_count == 0 {
            return Err(LineagePublicationError::Binding);
        }
        page_storage::write_manifest(&self.native, &self.manifest)?;
        let identity = super::manifest::ManifestIdentity::new(&self.manifest)?;
        Ok(SealedPages {
            identity,
            native: self.native.into_read_only()?,
            manifest: self.manifest,
            _permit: self.permit,
        })
    }

    fn encoded_size(&self, additional: u64) -> LineagePublicationResult<u64> {
        let header = StoredPage {
            binding_sha256: self.page.binding_sha256.clone(),
            index: self.page.index,
            previous: self.page.previous.clone(),
            facts: vec![],
        };
        (serde_json::to_vec(&header)?.len() as u64)
            .checked_add(self.fact_bytes)
            .and_then(|size| size.checked_add(additional))
            .and_then(|size| size.checked_add(self.page.facts.len() as u64))
            .ok_or(LineagePublicationError::Binding)
    }
}

pub(super) struct SealedPages<Storage = ReadOnlySourcePageStorage> {
    pub identity: super::manifest::ManifestIdentity,
    pub native: Storage,
    pub manifest: LineageManifest,
    pub(super) _permit: ResourcePermit,
}

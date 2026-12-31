use std::sync::atomic::AtomicBool;

use domain::structure::{ResourceKind, StructureResourcePolicy};
use persistence_source::analysis_results::{ReadOnlySourcePageStorage, SourcePageStorage};
use persistence_source::store::MetaRecord;
use serde_json::value::RawValue;
use source_kernel::resources::current_pool;
use source_kernel::resources::ResourceError;
use source_kernel::resources::ResourcePermit;
use source_kernel::resources::Resources;

use super::{
    encoded_fact::EncodedLineageFact,
    page_storage::{self, EncodedStoredPage},
    pages::{
        LineageBinding, LineageManifest, LineageOrigin, LineagePageCursor, LineageVerification,
    },
    LineagePublicationError, LineagePublicationResult,
};

pub(super) struct PageWriter {
    pub manifest: LineageManifest,
    binding_blake3: String,
    index: u64,
    previous: Option<LineagePageCursor>,
    header_bytes: u64,
    facts: Vec<Box<RawValue>>,
    fact_bytes: u64,
    pending: Vec<(u64, MetaRecord)>,
    pending_bytes: u64,
    permit: ResourcePermit,
}

impl PageWriter {
    pub(super) fn working_set_bytes(page_bytes: u64) -> Option<u64> {
        page_bytes.checked_mul(2)
    }

    pub(super) fn new(
        binding: LineageBinding,
        origin: LineageOrigin,
        verification: LineageVerification,
        policy: &StructureResourcePolicy,
        cancel: &AtomicBool,
    ) -> LineagePublicationResult<Self> {
        policy
            .validate()
            .map_err(|_| LineagePublicationError::Binding)?;
        let permit = current_pool().try_acquire(
            Resources {
                bytes: Self::working_set_bytes(policy.page_bytes)
                    .ok_or(LineagePublicationError::Binding)?,
                ..Default::default()
            },
            Some(cancel),
        )?;
        let binding_blake3 = page_storage::binding_digest(&binding)?;
        let header_bytes = page_storage::header_byte_len(&binding_blake3, 0, None)?;
        Ok(Self {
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
            binding_blake3,
            index: 0,
            previous: None,
            header_bytes,
            facts: Vec::new(),
            fact_bytes: 0,
            pending: Vec::new(),
            pending_bytes: 0,
            permit,
        })
    }

    pub(super) fn push(
        &mut self,
        native: &SourcePageStorage,
        fact: EncodedLineageFact,
    ) -> LineagePublicationResult<()> {
        let bytes = fact.byte_len();
        if !self.facts.is_empty()
            && (self.facts.len() >= self.manifest.page_rows as usize
                || self.encoded_size(bytes)? > self.manifest.page_bytes)
        {
            self.stage_page()?;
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
        // Keep staged pages and the current page within one page of payload.
        // The second page of the reservation covers encoding and journal writes.
        if self.pending_bytes > self.manifest.page_bytes - required || self.pending.len() >= 16 {
            page_storage::write_pages(
                native,
                &self.binding_blake3,
                std::mem::take(&mut self.pending),
                None,
            )?;
            self.pending_bytes = 0;
        }
        self.fact_bytes = self
            .fact_bytes
            .checked_add(bytes)
            .ok_or(LineagePublicationError::Binding)?;
        self.facts.push(fact.into_raw());
        Ok(())
    }

    fn stage_page(&mut self) -> LineagePublicationResult<()> {
        if self.facts.is_empty() {
            return Ok(());
        }
        let count = self.facts.len() as u64;
        let encoded = EncodedStoredPage {
            binding_blake3: &self.binding_blake3,
            index: self.index,
            previous: self.previous.as_ref(),
            facts: &self.facts,
        };
        let (cursor, record) = page_storage::encode_page(&self.manifest.binding, &encoded)?;
        self.pending_bytes += record.payload.len() as u64;
        self.pending.push((self.index, record));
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
        self.index = self.manifest.page_count;
        self.previous = Some(cursor);
        self.facts.clear();
        self.fact_bytes = 0;
        self.header_bytes = page_storage::header_byte_len(
            &self.binding_blake3,
            self.index,
            self.previous.as_ref(),
        )?;
        Ok(())
    }

    pub(super) fn finish(
        mut self,
        native: SourcePageStorage,
    ) -> LineagePublicationResult<SealedPages> {
        self.stage_page()?;
        if self.manifest.page_count == 0 {
            return Err(LineagePublicationError::Binding);
        }
        let digest = page_storage::write_pages(
            &native,
            &self.binding_blake3,
            self.pending,
            Some(&self.manifest),
        )?
        .ok_or(LineagePublicationError::Binding)?;
        let identity = super::manifest::ManifestIdentity::from_digest(&self.manifest, digest)?;
        Ok(SealedPages {
            identity,
            native: native.into_read_only()?,
            manifest: self.manifest,
            binding_blake3: self.binding_blake3,
            _permit: self.permit,
        })
    }

    fn encoded_size(&self, additional: u64) -> LineagePublicationResult<u64> {
        self.header_bytes
            .checked_add(self.fact_bytes)
            .and_then(|size| size.checked_add(additional))
            .and_then(|size| size.checked_add(self.facts.len() as u64))
            .ok_or(LineagePublicationError::Binding)
    }
}

pub(super) struct SealedPages {
    pub identity: super::manifest::ManifestIdentity,
    pub native: ReadOnlySourcePageStorage,
    pub manifest: LineageManifest,
    pub(super) binding_blake3: String,
    pub(super) _permit: ResourcePermit,
}

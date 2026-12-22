use std::{collections::BTreeSet, path::Path, sync::atomic::AtomicBool};

use domain::structure::{
    canonical_identity_digest, NamespaceCoverageManifest, SnapshotAnalysisReceipt,
    VerificationReceipt,
};
use persistence_source::analysis_results::{
    AnalysisResultRef, AnalysisResultScope, ReadOnlySourcePageStorage,
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use source_kernel::resources::current_pool;
use source_kernel::resources::ResourcePermit;
use source_kernel::resources::Resources;
use source_kernel::source_runtime::NamespaceSnapshotPage;

use super::{super::RuntimeError, namespace_result::NativeNamespaceResult};

pub const NAMESPACE_RECORD_ORDER: &str = "namespace-receipt-descending-entry-descending-v1";
const INITIAL_HASH: &str = "0000000000000000000000000000000000000000000000000000000000000000";

pub struct NativeNamespacePage {
    pub reference: AnalysisResultRef,
    pub receipt: SnapshotAnalysisReceipt,
    pub page: NamespaceSnapshotPage,
    pub file_receipts: Vec<VerificationReceipt>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageBody {
    snapshot_id: String,
    query_sha256: String,
    next_ordinal: u64,
    page: NamespaceSnapshotPage,
    file_receipts: Vec<VerificationReceipt>,
    previous_receipt: Option<String>,
    previous_page_sha256: String,
    input_cursor: Option<String>,
}

pub struct NativeNamespacePages<'a> {
    result: &'a NativeNamespaceResult,
    storage: ReadOnlySourcePageStorage,
    cancel: &'a AtomicBool,
    deadline_unix_ms: Option<u64>,
    receipt: Option<String>,
    remaining: u64,
    ordinal: u64,
    cursor: Option<String>,
    hash: String,
    eof: Option<String>,
    records: Sha256,
    pages: Sha256,
    _permit: ResourcePermit,
}

pub(super) struct NamespaceSeal {
    pub coverage: NamespaceCoverageManifest,
    pub records_sha256: String,
    pub pages_sha256: String,
}

impl<'a> NativeNamespacePages<'a> {
    pub(crate) fn working_set_bytes(page_bytes: u64) -> Option<u64> {
        page_bytes.checked_mul(3)
    }

    pub(super) fn new(
        result: &'a NativeNamespaceResult,
        root: &'a Path,
        cancel: &'a AtomicBool,
        deadline_unix_ms: Option<u64>,
    ) -> Result<Self, RuntimeError> {
        let bytes = Self::working_set_bytes(result.page_bytes).ok_or(RuntimeError::Capacity)?;
        let permit = current_pool()
            .try_acquire(
                Resources {
                    bytes,
                    ..Default::default()
                },
                Some(cancel),
            )
            .map_err(|error| super::super::proof_state::classify(std::io::Error::other(error)))?;
        Ok(Self {
            result,
            storage: ReadOnlySourcePageStorage::open(
                root,
                &result.capture.source,
                AnalysisResultScope::PublishedGeneration,
                &domain::structure::StructureAttemptRef {
                    attempt_id: result.checkpoint.attempt_id.clone(),
                    owner: result.checkpoint.owner_id.clone(),
                },
            )?,
            cancel,
            deadline_unix_ms,
            receipt: result.checkpoint.output_receipt.clone(),
            remaining: result.checkpoint.next_page,
            ordinal: result.checkpoint.next_ordinal,
            cursor: result.checkpoint.next_cursor.clone(),
            hash: result
                .checkpoint
                .last_page_sha256
                .clone()
                .unwrap_or_else(|| INITIAL_HASH.into()),
            eof: None,
            records: Sha256::new(),
            pages: Sha256::new(),
            _permit: permit,
        })
    }

    pub fn next_page(&mut self) -> Result<Option<NativeNamespacePage>, RuntimeError> {
        source_kernel::source_runtime::check_active(self.cancel, self.deadline_unix_ms)
            .map_err(super::super::proof_state::classify)?;
        let Some(id) = &self.receipt else {
            if self.remaining != 0
                || self.ordinal != 0
                || self.cursor.is_some()
                || self.hash != INITIAL_HASH
            {
                return Err(RuntimeError::InvalidOutput);
            }
            return Ok(None);
        };
        if self.remaining == 0 {
            return Err(RuntimeError::InvalidOutput);
        }
        let stored = self.storage.read_result(id)?;
        if serde_json::to_vec(&stored.output)
            .map_err(|_| RuntimeError::InvalidOutput)?
            .len() as u64
            > self.result.page_bytes
        {
            return Err(RuntimeError::Capacity);
        }
        let body: PageBody =
            serde_json::from_value(stored.output).map_err(|_| RuntimeError::InvalidOutput)?;
        self.require_page(&body, &stored.receipt)?;
        super::namespace_file_receipts::validate(self.result, &body.page, &body.file_receipts)?;
        if self.remaining == self.result.checkpoint.next_page {
            self.eof = body.page.eof_witness.clone();
        }
        let encoded =
            serde_json::to_vec(&stored.reference).map_err(|_| RuntimeError::InvalidOutput)?;
        self.pages.update((encoded.len() as u64).to_le_bytes());
        self.pages.update(encoded);
        for entry in body.page.entries.iter().rev() {
            let encoded = serde_json::to_vec(entry).map_err(|_| RuntimeError::InvalidOutput)?;
            self.records.update((encoded.len() as u64).to_le_bytes());
            self.records.update(encoded);
        }
        self.remaining -= 1;
        self.ordinal = body.page.first_ordinal;
        self.receipt = body.previous_receipt;
        self.hash = body.previous_page_sha256;
        self.cursor = body.input_cursor;
        Ok(Some(NativeNamespacePage {
            reference: stored.reference,
            receipt: stored.receipt,
            page: body.page,
            file_receipts: body.file_receipts,
        }))
    }

    fn require_page(
        &self,
        body: &PageBody,
        receipt: &SnapshotAnalysisReceipt,
    ) -> Result<(), RuntimeError> {
        let page = &body.page;
        let end = page
            .first_ordinal
            .checked_add(page.entries.len() as u64)
            .ok_or(RuntimeError::InvalidOutput)?;
        if receipt.source_revision != self.result.capture.source
            || receipt.target_id != self.result.checkpoint.target_id
            || receipt.attempt.attempt_id != self.result.checkpoint.attempt_id
            || receipt.attempt.owner != self.result.checkpoint.owner_id
            || receipt.verifier_id != "namespace-page-v1"
            || receipt.policy_version != "namespace-traversal-v1"
            || receipt.input_capability_ids
                != BTreeSet::from([self.result.checkpoint.snapshot_id.clone()])
            || page.snapshot_id != self.result.checkpoint.snapshot_id
            || page.query_sha256 != self.result.checkpoint.query_sha256
            || body.snapshot_id != page.snapshot_id
            || body.query_sha256 != page.query_sha256
            || end != self.ordinal
            || body.next_ordinal != end
            || page.next_cursor != self.cursor
            || page.page_sha256 != self.hash
            || page.entries.len() as u64 > u64::from(self.result.page_rows)
            || body.previous_receipt.is_some() != (self.remaining > 1)
            || page.eof_witness.is_some()
                != (self.remaining == self.result.checkpoint.next_page
                    && self.result.checkpoint.eof)
            || page
                .entries
                .iter()
                .any(|entry| entry.data_source_id.0 != self.result.capture.source.source_id)
            || canonical_identity_digest(
                "file-namespace-page-v1",
                &(
                    &page.snapshot_id,
                    &page.query_sha256,
                    page.first_ordinal,
                    &body.previous_page_sha256,
                    &page.entries,
                    page.eof_witness.is_some(),
                ),
            )? != page.page_sha256
        {
            return Err(RuntimeError::InvalidOutput);
        }
        if let Some(eof) = &page.eof_witness {
            if canonical_identity_digest(
                "file-namespace-eof-v1",
                &(
                    &page.snapshot_id,
                    &page.query_sha256,
                    end,
                    &page.page_sha256,
                ),
            )? != *eof
            {
                return Err(RuntimeError::InvalidOutput);
            }
        } else if page.next_cursor.is_none() {
            return Err(RuntimeError::InvalidOutput);
        }
        Ok(())
    }

    pub fn finish(self) -> Result<(), RuntimeError> {
        let seal = self.seal()?;
        if self.result.coverage.manifest.as_ref() != Some(&seal.coverage)
            || self.result.records_sha256 != seal.records_sha256
            || self.result.pages_sha256 != seal.pages_sha256
        {
            return Err(RuntimeError::InvalidOutput);
        }
        Ok(())
    }

    pub(super) fn seal(&self) -> Result<NamespaceSeal, RuntimeError> {
        if self.remaining != 0
            || self.receipt.is_some()
            || self.ordinal != 0
            || self.cursor.is_some()
            || self.hash != INITIAL_HASH
        {
            return Err(RuntimeError::InvalidOutput);
        }
        let result = self.result;
        let records_sha256 = hex::encode(self.records.clone().finalize());
        let pages_sha256 = hex::encode(self.pages.clone().finalize());
        Ok(NamespaceSeal {
            coverage: NamespaceCoverageManifest {
                page_count: result.checkpoint.next_page,
                verified_objects: result.checkpoint.verified_objects,
                last_page_sha256: result
                    .checkpoint
                    .last_page_sha256
                    .clone()
                    .ok_or(RuntimeError::InvalidOutput)?,
                last_receipt_id: result
                    .checkpoint
                    .output_receipt
                    .clone()
                    .ok_or(RuntimeError::InvalidOutput)?,
                eof_witness_sha256: self.eof.clone(),
                manifest_sha256: canonical_identity_digest(
                    "native-namespace-manifest-v1",
                    &(
                        &result.capture,
                        &result.target,
                        &result.checkpoint,
                        result.verify_content,
                        result.page_bytes,
                        result.page_rows,
                        NAMESPACE_RECORD_ORDER,
                        &records_sha256,
                        &pages_sha256,
                    ),
                )?,
            },
            records_sha256,
            pages_sha256,
        })
    }
}

use std::{ops::Deref, path::Path};

use domain::structure::{NativeReadTraceBinding, ReadOperationPlan, VerificationReceipt};
use persistence_source::analysis_results::ReadOnlySourcePageStorage;

use source_kernel::resource_budget::{current_pool, ResourcePermit, Resources};

use super::{
    records::{
        NativeTraceCursor, NativeTraceManifest, NativeTracePage, NativeTraceRecord, StoredPlan,
    },
    storage, NativeTraceError, Result,
};

pub struct NativeTraceReader {
    source: ReadOnlySourcePageStorage,
    receipt: VerificationReceipt,
    manifest: NativeTraceManifest,
    next: Option<NativeTraceCursor>,
    remaining_pages: u64,
    read_events: u64,
    _reservation: ResourcePermit,
}

pub struct VerifiedNativeTracePage {
    page: NativeTracePage,
    _reservation: ResourcePermit,
}

impl Deref for VerifiedNativeTracePage {
    type Target = NativeTracePage;

    fn deref(&self) -> &Self::Target {
        &self.page
    }
}

pub struct VerifiedNativeTracePlan {
    plan: ReadOperationPlan,
    pub expansion: Option<domain::structure::NativeReadPlanExpansion>,
    _reservation: ResourcePermit,
}

impl Deref for VerifiedNativeTracePlan {
    type Target = ReadOperationPlan;

    fn deref(&self) -> &Self::Target {
        &self.plan
    }
}

impl NativeTraceReader {
    pub fn open(root: &Path, receipt: &VerificationReceipt) -> Result<Option<Self>> {
        receipt.validate().map_err(|_| NativeTraceError::Binding)?;
        let Some(reference) = &receipt.native_trace else {
            return Ok(None);
        };
        let reservation = reserve(reference.manifest_bytes)?;
        let source = ReadOnlySourcePageStorage::open(
            root,
            &receipt.source_revision,
            &reference.storage_identity_sha256,
            storage::scope(root, &receipt.source_revision)?,
        )?;
        source.require_range_inputs(receipt)?;
        let record = storage::read(
            source.store()?,
            receipt,
            storage::MANIFEST,
            "manifest",
            reference.manifest_bytes,
        )?;
        let manifest: NativeTraceManifest = serde_json::from_slice(&record.payload)?;
        let binding = receipt_binding(receipt, reference.selected_plan.clone());
        if record.record_id != reference.manifest_sha256
            || record.payload.len() as u64 != reference.manifest_bytes
            || manifest.reference(record.record_id.clone())? != *reference
            || manifest.binding != binding
            || manifest.output_sha256 != receipt.output_sha256
            || storage::store_identity(&binding.source_revision, &binding.generation_identity)?
                != reference.storage_identity_sha256
        {
            return Err(NativeTraceError::Binding);
        }
        Ok(Some(Self {
            next: Some(manifest.last_page.clone()),
            remaining_pages: manifest.page_count,
            source,
            receipt: receipt.clone(),
            manifest,
            read_events: 0,
            _reservation: reservation,
        }))
    }

    pub fn manifest(&self) -> &NativeTraceManifest {
        &self.manifest
    }

    /// Pages follow the authenticated final-page chain in reverse completion order.
    pub fn next_page(&mut self) -> Result<Option<VerifiedNativeTracePage>> {
        let Some(cursor) = self.next.clone() else {
            if self.remaining_pages != 0 || self.read_events != self.manifest.event_count {
                return Err(NativeTraceError::Coverage);
            }
            return Ok(None);
        };
        let reservation = reserve(self.manifest.page_bytes)?;
        let record = storage::read(
            self.source.store()?,
            &self.receipt,
            storage::PAGE,
            &cursor.index.to_string(),
            self.manifest.page_bytes,
        )?;
        let page: NativeTracePage = serde_json::from_slice(&record.payload)?;
        if record.record_id != cursor.page_sha256
            || page.index != cursor.index
            || page.trace_id != self.manifest.trace_id
            || page.binding_sha256 != storage::binding_digest(&self.manifest.binding)?
            || page.records.is_empty()
            || page.records.len() > self.manifest.page_rows as usize
            || page.index.checked_add(1) != Some(self.remaining_pages)
            || (page.index == 0) != page.previous.is_none()
            || page
                .previous
                .as_ref()
                .is_some_and(|previous| previous.index.checked_add(1) != Some(page.index))
        {
            return Err(NativeTraceError::Binding);
        }
        for event in &page.records {
            event.validate()?;
        }
        self.read_events = self
            .read_events
            .checked_add(page.records.len() as u64)
            .ok_or(NativeTraceError::Binding)?;
        if self.read_events > self.manifest.event_count {
            return Err(NativeTraceError::Coverage);
        }
        self.remaining_pages -= 1;
        self.next = page.previous.clone();
        Ok(Some(VerifiedNativeTracePage {
            page,
            _reservation: reservation,
        }))
    }

    pub fn plan(&self, digest: &str) -> Result<VerifiedNativeTracePlan> {
        if digest != self.manifest.binding.selected_plan.sha256 {
            return Err(NativeTraceError::Binding);
        }
        self.read_plan(digest, None)
    }

    pub fn plan_for(&self, record: &NativeTraceRecord) -> Result<VerifiedNativeTracePlan> {
        self.read_plan(
            &record.attempt.plan_sha256,
            Some(&record.plan_record_sha256),
        )
    }

    fn read_plan(
        &self,
        digest: &str,
        expected_record: Option<&str>,
    ) -> Result<VerifiedNativeTracePlan> {
        let reservation = reserve(self.manifest.page_bytes)?;
        let record = storage::read(
            self.source.store()?,
            &self.receipt,
            storage::PLAN,
            digest,
            self.manifest.page_bytes,
        )?;
        if expected_record.is_some_and(|expected| expected != record.record_id) {
            return Err(NativeTraceError::Binding);
        }
        let stored: StoredPlan = serde_json::from_slice(&record.payload)?;
        if digest == self.manifest.binding.selected_plan.sha256 && stored.expansion.is_some() {
            return Err(NativeTraceError::Binding);
        }
        let plan = stored.plan;
        plan.validate().map_err(|_| NativeTraceError::Operation)?;
        if domain::structure::canonical_identity_digest("native-executed-read-plan-v1", &plan)?
            != digest
        {
            return Err(NativeTraceError::Binding);
        }
        if let Some(expansion) = &stored.expansion {
            let selected = self.plan(&self.manifest.binding.selected_plan.sha256)?;
            expansion.validate(&selected, &plan)?;
        } else if domain::structure::NativeReadPlanRef::from_plan(&plan)?
            != self.manifest.binding.selected_plan
        {
            return Err(NativeTraceError::Binding);
        }
        Ok(VerifiedNativeTracePlan {
            plan,
            expansion: stored.expansion,
            _reservation: reservation,
        })
    }
}

pub(super) fn receipt_binding(
    receipt: &VerificationReceipt,
    selected_plan: domain::structure::NativeReadPlanRef,
) -> NativeReadTraceBinding {
    NativeReadTraceBinding {
        source_revision: receipt.source_revision.clone(),
        dependency_revisions: receipt.dependency_revisions.clone(),
        scope_fingerprint: receipt.scope_fingerprint.clone(),
        generation_identity: receipt.generation_identity.clone(),
        target_fingerprint: receipt.target_fingerprint.clone(),
        ranges: receipt.ranges.clone(),
        attempt: receipt.attempt.clone(),
        selected_plan,
    }
}

fn reserve(bytes: u64) -> Result<ResourcePermit> {
    let bytes = bytes.checked_mul(2).ok_or(NativeTraceError::Binding)?;
    Ok(current_pool().acquire(
        Resources {
            bytes,
            metadata: bytes,
            ..Default::default()
        },
        None,
    )?)
}

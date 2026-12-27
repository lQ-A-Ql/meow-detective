use std::sync::atomic::AtomicBool;

use domain::structure::{NativeReadPlanExpansion, SourceRevisionRef, VerificationReceipt};
use persistence_source::analysis_results::SourcePageStorage;
use persistence_source::store::read_meta_record;
use persistence_source::store::scan_meta_records_by_prefix;
use persistence_source::store::write_meta_record_idempotent;
use persistence_source::store::write_meta_records_batch_idempotent;
use persistence_source::store::MetaBatchEntry;
use persistence_source::store::MetaKeySegment;
use persistence_source::store::MetaRecord;
use persistence_source::store::MetaWriteOutcome;
use persistence_source::store::WriteDurability;
use serde::{de::DeserializeOwned, Deserialize, Serialize};

use super::super::{
    page_storage, pages::PreparedFact, preparation::LineagePreparation, LineagePublicationError,
    LineagePublicationResult,
};
use crate::structure_runtime::native_read_trace::{
    NativeTraceCursor, NativeTraceRecord, VerifiedNativeTracePage,
};

const EVENT: &str = "native-lineage-trace-event-v1";
const ORDER: &str = "native-lineage-trace-completion-v1";
const CHILD: &str = "native-lineage-trace-child-v1";
const CONTENT: &str = "native-lineage-trace-content-v1";
const REQUIRED: &str = "native-lineage-trace-required-v1";

#[derive(Serialize, Deserialize)]
pub(super) struct Event {
    pub record: NativeTraceRecord,
    pub page: NativeTraceCursor,
    pub offset: usize,
    pub order: u64,
}

#[derive(Serialize, Deserialize)]
pub(super) struct Content {
    pub fact: PreparedFact,
    pub emit: bool,
    pub aggregate: Option<PreparedFact>,
    pub dependencies: Vec<u64>,
    pub expansion: Option<NativeReadPlanExpansion>,
    pub root_operation_id: String,
}

pub(super) struct Spool<'a> {
    native: &'a SourcePageStorage,
    source: SourceRevisionRef,
    trace_id: String,
    binding_blake3: String,
    pub events: u64,
    remaining: u64,
    pub page_rows: u32,
    pub page_bytes: u64,
    cancel: &'a AtomicBool,
}

pub(super) struct PreparationBudget<'spool, 'cancel> {
    spool: &'spool Spool<'cancel>,
    _permit: source_kernel::resources::ResourcePermit,
}

impl PreparationBudget<'_, '_> {
    pub fn spool(&self) -> &Spool<'_> {
        self.spool
    }

    pub fn children(
        &self,
        sequence: u64,
        visit: impl FnMut(Event) -> LineagePublicationResult<()>,
    ) -> LineagePublicationResult<()> {
        self.spool.children(sequence, visit)
    }
}

impl<'a> Spool<'a> {
    pub fn new(
        receipt: &VerificationReceipt,
        prepared: &LineagePreparation<'a>,
        events: u64,
        cancel: &'a AtomicBool,
    ) -> LineagePublicationResult<Self> {
        Ok(Self {
            native: prepared.native,
            source: receipt.source_revision.clone(),
            binding_blake3: page_storage::binding_digest(prepared)?,
            trace_id: receipt
                .native_trace
                .as_ref()
                .ok_or(LineagePublicationError::Binding)?
                .trace_id
                .clone(),
            events,
            remaining: events,
            page_rows: prepared.page_rows() as u32,
            cancel,
            page_bytes: prepared.page_bytes(),
        })
    }

    pub fn authenticated_page(
        &mut self,
        page: &VerifiedNativeTracePage,
        locator: &NativeTraceCursor,
    ) -> LineagePublicationResult<()> {
        self.native.validate()?;
        let _reservation = self.reserve()?;
        let start = self
            .remaining
            .checked_sub(page.records.len() as u64)
            .ok_or(LineagePublicationError::Binding)?;
        let mut batch = Vec::new();
        let mut batch_bytes = 0u64;
        for (offset, record) in page.records.iter().enumerate() {
            let event = Event {
                record: record.clone(),
                page: locator.clone(),
                offset,
                order: start + offset as u64,
            };
            let mut entries = vec![
                self.batch_entry(EVENT, &[record.attempt.sequence], &event)?,
                self.batch_entry(ORDER, &[event.order], &record.attempt.sequence)?,
            ];
            if let Some(parent) = record.attempt.parent_sequence {
                entries.push(self.batch_entry(
                    CHILD,
                    &[parent, event.order],
                    &record.attempt.sequence,
                )?);
            }
            let bytes = entries
                .iter()
                .map(|item| item.record.payload.len() as u64)
                .sum::<u64>();
            // An event and its ordering/parent indexes always share one commit.
            if !batch.is_empty() && batch_bytes.saturating_add(bytes) > self.page_bytes {
                self.write_events(std::mem::take(&mut batch))?;
                batch_bytes = 0;
            }
            batch.extend(entries);
            batch_bytes += bytes;
        }
        self.write_events(batch)?;
        self.remaining = start;
        self.native.validate()?;
        Ok(())
    }

    fn write_events(&self, entries: Vec<MetaBatchEntry<'_>>) -> LineagePublicationResult<()> {
        self.native.validate()?;
        if write_meta_records_batch_idempotent(
            self.native.validated_store(),
            entries,
            WriteDurability::Buffered,
            true,
        )? == MetaWriteOutcome::Conflict
        {
            return Err(LineagePublicationError::Binding);
        }
        Ok(())
    }

    pub fn validate(&self) -> LineagePublicationResult<()> {
        self.native.validate()?;
        Ok(())
    }

    pub fn preparation_budget(&self) -> LineagePublicationResult<PreparationBudget<'_, 'a>> {
        let bytes = self
            .page_bytes
            .checked_mul(12)
            .ok_or(LineagePublicationError::Binding)?;
        let permit = source_kernel::resources::current_pool().try_acquire(
            source_kernel::resources::Resources {
                bytes,
                ..Default::default()
            },
            Some(self.cancel),
        )?;
        Ok(PreparationBudget {
            spool: self,
            _permit: permit,
        })
    }

    pub fn require_complete(&self) -> LineagePublicationResult<()> {
        if self.remaining != 0 {
            return Err(LineagePublicationError::Binding);
        }
        Ok(())
    }

    pub fn event_at(&self, order: u64) -> LineagePublicationResult<Event> {
        let sequence: u64 = self.read(ORDER, &[order])?;
        let event = self.event(sequence)?;
        if event.order != order {
            return Err(LineagePublicationError::Binding);
        }
        Ok(event)
    }

    pub fn event(&self, sequence: u64) -> LineagePublicationResult<Event> {
        let event: Event = self.read(EVENT, &[sequence])?;
        if event.record.attempt.sequence != sequence {
            return Err(LineagePublicationError::Binding);
        }
        Ok(event)
    }

    pub fn optional_content(&self, sequence: u64) -> LineagePublicationResult<Option<Content>> {
        let handle = self.native.validated_store();
        read_meta_record(handle, CONTENT, &self.segments(&[sequence]))?
            .map(|record| self.decode(CONTENT, record))
            .transpose()
    }

    pub fn write_content(&self, sequence: u64, content: &Content) -> LineagePublicationResult<()> {
        self.write_single(CONTENT, &[sequence], content)
    }

    pub fn require_content(&self, sequence: u64) -> LineagePublicationResult<()> {
        self.write_single(REQUIRED, &[sequence], &sequence)
    }

    pub fn is_required(&self, sequence: u64) -> LineagePublicationResult<bool> {
        let handle = self.native.validated_store();
        let record = read_meta_record(handle, REQUIRED, &self.segments(&[sequence]))?;
        if let Some(record) = record {
            if self.decode::<u64>(REQUIRED, record)? != sequence {
                return Err(LineagePublicationError::Binding);
            }
            return Ok(true);
        }
        Ok(false)
    }

    pub fn children(
        &self,
        sequence: u64,
        mut visit: impl FnMut(Event) -> LineagePublicationResult<()>,
    ) -> LineagePublicationResult<()> {
        let prefix_segments = self.segments(&[sequence]);
        let handle = self.native.validated_store();
        let mut cursor = None;
        loop {
            let page = scan_meta_records_by_prefix(
                handle,
                CHILD,
                &prefix_segments,
                cursor.as_deref(),
                self.page_rows as usize,
                self.page_bytes as usize,
            )?;
            for record in page.records {
                let child: u64 = self.decode(CHILD, record)?;
                let event = self.event(child)?;
                if event.record.attempt.parent_sequence != Some(sequence) {
                    return Err(LineagePublicationError::Binding);
                }
                visit(event)?;
            }
            cursor = page.next_cursor;
            if cursor.is_none() {
                return Ok(());
            }
        }
    }

    fn segments(&self, indices: &[u64]) -> Vec<MetaKeySegment<'_>> {
        let mut segments = Vec::with_capacity(1 + indices.len());
        segments.push(MetaKeySegment::Text(&self.binding_blake3));
        segments.extend(indices.iter().copied().map(MetaKeySegment::U64));
        segments
    }

    fn build_record(
        &self,
        kind: &str,
        value: &impl Serialize,
    ) -> LineagePublicationResult<MetaRecord> {
        let bytes = serde_json::to_vec(value)?;
        self.require_size(bytes.len())?;
        Ok(MetaRecord {
            record_kind: kind.to_owned(),
            schema_version: 1,
            record_id: self.trace_id.clone(),
            source_id: self.source.source_id.clone(),
            revision: self.source.revision,
            payload: bytes,
        })
    }

    fn batch_entry<'entry>(
        &'entry self,
        kind: &'entry str,
        indices: &[u64],
        value: &impl Serialize,
    ) -> LineagePublicationResult<MetaBatchEntry<'entry>> {
        Ok(MetaBatchEntry {
            family: kind,
            segments: self.segments(indices),
            record: self.build_record(kind, value)?,
        })
    }

    fn write_single(
        &self,
        kind: &str,
        indices: &[u64],
        value: &impl Serialize,
    ) -> LineagePublicationResult<()> {
        let record = self.build_record(kind, value)?;
        if write_meta_record_idempotent(
            self.native.validated_store(),
            kind,
            &self.segments(indices),
            record,
            WriteDurability::Buffered,
            true,
        )? == MetaWriteOutcome::Conflict
        {
            return Err(LineagePublicationError::Binding);
        }
        Ok(())
    }

    fn read<T: DeserializeOwned>(
        &self,
        kind: &str,
        indices: &[u64],
    ) -> LineagePublicationResult<T> {
        let handle = self.native.validated_store();
        let record = read_meta_record(handle, kind, &self.segments(indices))?
            .ok_or(LineagePublicationError::Binding)?;
        self.decode(kind, record)
    }

    fn decode<T: DeserializeOwned>(
        &self,
        kind: &str,
        record: MetaRecord,
    ) -> LineagePublicationResult<T> {
        self.require_size(record.payload.len())?;
        if record.record_kind != kind
            || record.schema_version != 1
            || record.source_id != self.source.source_id
            || record.revision != self.source.revision
            || record.record_id != self.trace_id
        {
            return Err(LineagePublicationError::Binding);
        }
        Ok(serde_json::from_slice(&record.payload)?)
    }

    pub fn require_size(&self, bytes: usize) -> LineagePublicationResult<()> {
        if bytes as u64 > self.page_bytes {
            return Err(source_kernel::resources::ResourceError::Limit {
                resource: domain::structure::ResourceKind::Bytes,
                required: bytes as u64,
                limit: self.page_bytes,
            }
            .into());
        }
        Ok(())
    }

    pub fn reserve(&self) -> LineagePublicationResult<source_kernel::resources::ResourcePermit> {
        Ok(source_kernel::resources::current_pool().try_acquire(
            source_kernel::resources::Resources {
                bytes: self
                    .page_bytes
                    .checked_mul(6)
                    .ok_or(LineagePublicationError::Binding)?,
                ..Default::default()
            },
            Some(self.cancel),
        )?)
    }
}

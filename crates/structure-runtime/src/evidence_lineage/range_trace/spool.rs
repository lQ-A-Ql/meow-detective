use std::{path::Path, sync::atomic::AtomicBool};

use domain::structure::{NativeReadPlanExpansion, SourceRevisionRef, VerificationReceipt};
use persistence_source::{
    analysis_results::{AnalysisResultScope, SourcePageStorage},
    fjall::{encode_key, KeyPart, KeyspaceName, PersistMode, VersionedEnvelope, WriteAction},
};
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
    native: SourcePageStorage,
    source: SourceRevisionRef,
    trace_id: String,
    binding_sha256: String,
    pub events: u64,
    remaining: u64,
    pub page_rows: u32,
    pub page_bytes: u64,
    cancel: &'a AtomicBool,
}

pub(super) struct PreparationBudget<'spool, 'cancel> {
    spool: &'spool Spool<'cancel>,
    _permit: source_kernel::resource_budget::ResourcePermit,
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
        root: &Path,
        receipt: &VerificationReceipt,
        prepared: &LineagePreparation,
        events: u64,
        cancel: &'a AtomicBool,
    ) -> LineagePublicationResult<Self> {
        let connection = persistence_sqlite::open_existing_case_read_only(&root.join("app.db"))?;
        let kind =
            persistence_sqlite::repositories::datasource_repo::DataSourceRepo::new(&connection)
                .source_kind(&domain::DataSourceId(
                    receipt.source_revision.source_id.clone(),
                ))?;
        let scope = if matches!(
            kind,
            domain::DataSourceKind::Raw | domain::DataSourceKind::E01
        ) {
            AnalysisResultScope::VerifiedPhysical
        } else {
            AnalysisResultScope::PublishedGeneration
        };
        let native = SourcePageStorage::open(root, &receipt.source_revision, scope)?;
        native.require_range_inputs(receipt)?;
        Ok(Self {
            native,
            source: receipt.source_revision.clone(),
            binding_sha256: page_storage::binding_digest(prepared)?,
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
        for (offset, record) in page.records.iter().enumerate() {
            let event = Event {
                record: record.clone(),
                page: locator.clone(),
                offset,
                order: start + offset as u64,
            };
            let mut actions = vec![
                self.action(EVENT, &[record.attempt.sequence], &event)?,
                self.action(ORDER, &[event.order], &record.attempt.sequence)?,
            ];
            if let Some(parent) = record.attempt.parent_sequence {
                actions.push(self.action(
                    CHILD,
                    &[parent, event.order],
                    &record.attempt.sequence,
                )?);
            }
            self.native
                .validated_store()
                .source_store()
                .database()
                .write_batch(&actions, PersistMode::Buffer)?;
        }
        self.remaining = start;
        self.native.validate()?;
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
        let permit = source_kernel::resource_budget::current_pool().acquire(
            source_kernel::resource_budget::Resources {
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
        handle
            .read_envelope(
                &handle.snapshot(),
                KeyspaceName::Meta,
                &self.key(CONTENT, &[sequence])?,
            )?
            .map(|record| self.decode(CONTENT, record))
            .transpose()
    }

    pub fn write_content(&self, sequence: u64, content: &Content) -> LineagePublicationResult<()> {
        let action = self.action(CONTENT, &[sequence], content)?;
        self.native
            .validated_store()
            .source_store()
            .database()
            .write_batch(&[action], PersistMode::Buffer)?;
        Ok(())
    }

    pub fn require_content(&self, sequence: u64) -> LineagePublicationResult<()> {
        let action = self.action(REQUIRED, &[sequence], &sequence)?;
        self.native
            .validated_store()
            .source_store()
            .database()
            .write_batch(&[action], PersistMode::Buffer)?;
        Ok(())
    }

    pub fn is_required(&self, sequence: u64) -> LineagePublicationResult<bool> {
        let handle = self.native.validated_store();
        let record = handle.read_envelope(
            &handle.snapshot(),
            KeyspaceName::Meta,
            &self.key(REQUIRED, &[sequence])?,
        )?;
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
        let prefix = self.key(CHILD, &[sequence])?;
        let handle = self.native.validated_store();
        let snapshot = handle.snapshot();
        let mut cursor = None;
        loop {
            let page = snapshot.keyset_bounded(
                KeyspaceName::Meta,
                &prefix,
                cursor.as_deref(),
                persistence_source::fjall::ScanDirection::Forward,
                self.page_rows as usize,
                self.page_bytes as usize,
            )?;
            for index in page.entries {
                let envelope = VersionedEnvelope::decode(&index.value)?;
                let child: u64 = self.decode(CHILD, envelope)?;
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

    fn key(&self, kind: &str, indices: &[u64]) -> LineagePublicationResult<Vec<u8>> {
        let mut parts = vec![KeyPart::Text(self.binding_sha256.clone())];
        parts.extend(indices.iter().copied().map(KeyPart::U64));
        Ok(encode_key(kind, &parts)?)
    }

    fn action(
        &self,
        kind: &str,
        indices: &[u64],
        value: &impl Serialize,
    ) -> LineagePublicationResult<WriteAction> {
        let bytes = serde_json::to_vec(value)?;
        self.require_size(bytes.len())?;
        let record = VersionedEnvelope::new(
            kind,
            1,
            &self.trace_id,
            &self.source.source_id,
            self.source.revision,
            bytes,
        );
        let key = self.key(kind, indices)?;
        let handle = self.native.validated_store();
        if let Some(prior) = handle.read_envelope(&handle.snapshot(), KeyspaceName::Meta, &key)? {
            if prior != record {
                return Err(LineagePublicationError::Binding);
            }
        }
        Ok(WriteAction::Put {
            keyspace: KeyspaceName::Meta,
            key,
            value: record.encode()?,
        })
    }

    fn read<T: DeserializeOwned>(
        &self,
        kind: &str,
        indices: &[u64],
    ) -> LineagePublicationResult<T> {
        let handle = self.native.validated_store();
        let record = handle
            .read_envelope(
                &handle.snapshot(),
                KeyspaceName::Meta,
                &self.key(kind, indices)?,
            )?
            .ok_or(LineagePublicationError::Binding)?;
        self.decode(kind, record)
    }

    fn decode<T: DeserializeOwned>(
        &self,
        kind: &str,
        record: VersionedEnvelope,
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
            return Err(source_kernel::resource_budget::ResourceError::Limit {
                resource: domain::structure::ResourceKind::Bytes,
                required: bytes as u64,
                limit: self.page_bytes,
            }
            .into());
        }
        Ok(())
    }

    pub fn reserve(
        &self,
    ) -> LineagePublicationResult<source_kernel::resource_budget::ResourcePermit> {
        Ok(source_kernel::resource_budget::current_pool().acquire(
            source_kernel::resource_budget::Resources {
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

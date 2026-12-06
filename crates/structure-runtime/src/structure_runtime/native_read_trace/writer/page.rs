use domain::structure::{NativeReadTraceKind, ReadOperation, ResourceKind};
use persistence_source::fjall::{KeyspaceName, PersistMode, VersionedEnvelope, WriteAction};
use serde::de::DeserializeOwned;

use source_kernel::resource_budget::ResourceError;

use super::super::{
    records::{
        EventIndex, NativeTraceCursor, NativeTraceOutcome, NativeTracePage, NativeTraceRecord,
    },
    storage, NativeTraceError, Result,
};
use super::{state::WriterState, NativeTraceWriter};

impl WriterState {
    pub(super) fn append(
        &mut self,
        writer: &NativeTraceWriter,
        record: NativeTraceRecord,
    ) -> Result<()> {
        let bytes = serde_json::to_vec(&record)?.len() as u64;
        let limit = writer.configuration.policy.page_bytes;
        if !self.page.records.is_empty()
            && (self.page.records.len() >= writer.configuration.policy.page_rows as usize
                || self.encoded_size(bytes)? > limit)
        {
            self.flush(writer)?;
        }
        let required = self.encoded_size(bytes)?;
        if required > limit {
            return Err(ResourceError::Limit {
                resource: ResourceKind::Bytes,
                required,
                limit,
            }
            .into());
        }
        self.page_bytes += bytes + u64::from(!self.page.records.is_empty());
        self.page.records.push(record);
        self.events = self
            .events
            .checked_add(1)
            .ok_or(NativeTraceError::Binding)?;
        Ok(())
    }

    fn encoded_size(&self, bytes: u64) -> Result<u64> {
        let header = NativeTracePage {
            binding_sha256: self.page.binding_sha256.clone(),
            trace_id: self.page.trace_id.clone(),
            index: self.page.index,
            previous: self.page.previous.clone(),
            records: vec![],
        };
        (serde_json::to_vec(&header)?.len() as u64)
            .checked_add(self.page_bytes)
            .and_then(|length| length.checked_add(bytes))
            .and_then(|length| length.checked_add(u64::from(!self.page.records.is_empty())))
            .ok_or(NativeTraceError::Binding)
    }

    pub(super) fn flush(&mut self, writer: &NativeTraceWriter) -> Result<()> {
        if self.page.records.is_empty() {
            return Ok(());
        }
        let source = &writer.binding.source_revision;
        let envelope = storage::envelope(source, storage::PAGE, &self.page)?;
        let cursor = NativeTraceCursor {
            index: self.page.index,
            page_sha256: envelope.record_id.clone(),
        };
        let mut actions = vec![WriteAction::Put {
            keyspace: KeyspaceName::Meta,
            key: storage::key(
                &writer.trace_id,
                storage::PAGE,
                &self.page.index.to_string(),
            )?,
            value: envelope.encode()?,
        }];
        for (offset, record) in self.page.records.iter().enumerate() {
            let index = EventIndex {
                page: cursor.clone(),
                offset: offset as u32,
            };
            let envelope = storage::envelope(source, storage::EVENT, &index)?;
            actions.push(WriteAction::Put {
                keyspace: KeyspaceName::Meta,
                key: storage::key(
                    &writer.trace_id,
                    storage::EVENT,
                    &record.attempt.sequence.to_string(),
                )?,
                value: envelope.encode()?,
            });
        }
        self.native(writer)?
            .store()?
            .source_store()
            .database()
            .write_batch(&actions, PersistMode::Buffer)?;
        self.page = NativeTracePage {
            binding_sha256: self.page.binding_sha256.clone(),
            trace_id: writer.trace_id.clone(),
            index: cursor
                .index
                .checked_add(1)
                .ok_or(NativeTraceError::Binding)?,
            previous: Some(cursor),
            records: vec![],
        };
        self.page_bytes = 0;
        Ok(())
    }

    pub(super) fn write_envelope(
        &mut self,
        writer: &NativeTraceWriter,
        kind: &str,
        item: &str,
        envelope: VersionedEnvelope,
    ) -> Result<bool> {
        if envelope.payload.len() as u64 > writer.configuration.policy.page_bytes {
            return Err(ResourceError::Limit {
                resource: ResourceKind::Bytes,
                required: envelope.payload.len() as u64,
                limit: writer.configuration.policy.page_bytes,
            }
            .into());
        }
        let key = storage::key(&writer.trace_id, kind, item)?;
        let native = self.native(writer)?.store()?;
        if let Some(prior) = native.read_envelope(&native.snapshot(), KeyspaceName::Meta, &key)? {
            if prior != envelope {
                return Err(NativeTraceError::Binding);
            }
            return Ok(false);
        }
        native.source_store().write_envelope(
            KeyspaceName::Meta,
            key,
            &envelope,
            if kind == storage::PLAN {
                PersistMode::Buffer
            } else {
                PersistMode::SyncAll
            },
        )?;
        Ok(true)
    }

    pub(super) fn read_value<T: DeserializeOwned>(
        &mut self,
        writer: &NativeTraceWriter,
        kind: &str,
        item: &str,
    ) -> Result<Option<T>> {
        let native = self.native(writer)?.store()?;
        native
            .read_envelope(
                &native.snapshot(),
                KeyspaceName::Meta,
                &storage::key(&writer.trace_id, kind, item)?,
            )?
            .map(|record| {
                storage::validate_envelope(
                    &record,
                    &writer.binding.source_revision,
                    kind,
                    writer.configuration.policy.page_bytes,
                )?;
                Ok(serde_json::from_slice(&record.payload)?)
            })
            .transpose()
    }

    pub(super) fn has_event(&mut self, writer: &NativeTraceWriter, sequence: u64) -> Result<bool> {
        if self
            .page
            .records
            .iter()
            .any(|record| record.attempt.sequence == sequence)
        {
            return Ok(true);
        }
        Ok(self
            .read_value::<EventIndex>(writer, storage::EVENT, &sequence.to_string())?
            .is_some())
    }

    fn event(&mut self, writer: &NativeTraceWriter, sequence: u64) -> Result<NativeTraceRecord> {
        if let Some(record) = self
            .page
            .records
            .iter()
            .find(|record| record.attempt.sequence == sequence)
        {
            return Ok(record.clone());
        }
        let index = self
            .read_value::<EventIndex>(writer, storage::EVENT, &sequence.to_string())?
            .ok_or(NativeTraceError::Operation)?;
        let page = self
            .read_value::<NativeTracePage>(writer, storage::PAGE, &index.page.index.to_string())?
            .ok_or(NativeTraceError::Binding)?;
        if page.index != index.page.index
            || storage::digest(&serde_json::to_vec(&page)?) != index.page.page_sha256
        {
            return Err(NativeTraceError::Binding);
        }
        let record = page
            .records
            .get(index.offset as usize)
            .ok_or(NativeTraceError::Binding)?;
        if record.attempt.sequence != sequence {
            return Err(NativeTraceError::Binding);
        }
        Ok(record.clone())
    }

    pub(super) fn validate_operation(
        &mut self,
        writer: &NativeTraceWriter,
        record: &NativeTraceRecord,
    ) -> Result<String> {
        let cached = self
            .plan_record(&record.attempt.plan_sha256)
            .ok_or(NativeTraceError::Operation)?;
        let plan = &cached.stored.plan;
        let record_sha256 = cached.record_sha256.clone();
        let operation = plan
            .operations
            .iter()
            .find(|node| node.id == record.attempt.operation_id)
            .ok_or(NativeTraceError::Operation)?;
        record
            .attempt
            .validate_native_inputs(&operation.operation, &writer.binding.dependency_revisions)?;
        if record.attempt.range.start() < operation.output_range.start()
            || record.attempt.range.end() > operation.output_range.end()
        {
            return Err(NativeTraceError::Operation);
        }
        if record.attempt.kind == NativeReadTraceKind::Leaf {
            let ReadOperation::ReadBackingRange { backing, .. } = &operation.operation else {
                return Err(NativeTraceError::Operation);
            };
            if record.attempt.backing.as_ref() != Some(backing) {
                return Err(NativeTraceError::Operation);
            }
        }
        if let NativeTraceOutcome::Succeeded { result } = &record.outcome {
            if let Some(previous) = result.cached_from {
                let prior = self.event(writer, previous)?;
                if !matches!(prior.outcome, NativeTraceOutcome::Succeeded { .. })
                    || prior.attempt.range.start() > record.attempt.range.start()
                    || prior.attempt.range.end() < record.attempt.range.end()
                {
                    return Err(NativeTraceError::Operation);
                }
            }
        }
        Ok(record_sha256)
    }
}

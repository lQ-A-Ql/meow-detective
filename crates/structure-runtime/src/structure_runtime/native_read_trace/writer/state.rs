use std::collections::BTreeSet;

use domain::structure::{
    NativeReadPlanExpansion, NativeReadPlanRef, NativeReadTraceBinding, NativeReadTraceRef,
    ReadOperation, ReadOperationPlan,
};
use persistence_source::analysis_results::SourcePageStorage;

use super::super::{
    records::{
        NativeTraceManifest, NativeTraceOutcome, NativeTracePage, NativeTraceRecord, StoredPlan,
    },
    storage, NativeTraceError, Result,
};
use super::NativeTraceWriter;

pub(super) struct RecordedPlan {
    pub digest: String,
    pub stored: StoredPlan,
    pub record_sha256: String,
    pub _reservation: source_kernel::resources::ResourcePermit,
}

pub(super) struct WriterState {
    pub native: Option<SourcePageStorage>,
    pub page: NativeTracePage,
    pub page_bytes: u64,
    pub events: u64,
    pub plans: u64,
    pub selected: Option<RecordedPlan>,
    pub expanded: Option<RecordedPlan>,
    pub pending_parents: BTreeSet<u64>,
    pub required_range: usize,
    pub required_offset: u64,
    pub sealed: bool,
}

impl WriterState {
    pub(super) fn new(binding: &NativeReadTraceBinding, trace_id: &str) -> Result<Self> {
        Ok(Self {
            native: None,
            page: NativeTracePage {
                binding_sha256: storage::binding_digest(binding)?,
                trace_id: trace_id.into(),
                index: 0,
                previous: None,
                records: vec![],
            },
            page_bytes: 0,
            events: 0,
            plans: 0,
            selected: None,
            expanded: None,
            pending_parents: BTreeSet::new(),
            required_range: 0,
            required_offset: binding
                .ranges
                .ranges()
                .first()
                .map_or(0, |range| range.start()),
            sealed: false,
        })
    }

    pub(super) fn native(&mut self, writer: &NativeTraceWriter) -> Result<&SourcePageStorage> {
        if self.native.is_none() {
            self.native = Some(SourcePageStorage::open(
                &writer.configuration.root,
                &writer.binding.source_revision,
                storage::scope(&writer.configuration.root, &writer.binding.source_revision)?,
                &writer.binding.attempt,
            )?);
        }
        self.native.as_ref().ok_or(NativeTraceError::Binding)
    }

    pub(super) fn record_plan(
        &mut self,
        writer: &NativeTraceWriter,
        digest: &str,
        plan: &ReadOperationPlan,
        expansion: Option<&NativeReadPlanExpansion>,
    ) -> Result<()> {
        if self.sealed {
            return Err(NativeTraceError::Binding);
        }
        if let Some(prior) = self.plan_record(digest) {
            return if prior.stored.plan == *plan && prior.stored.expansion.as_ref() == expansion {
                Ok(())
            } else {
                Err(NativeTraceError::Binding)
            };
        }
        let reference = NativeReadPlanRef::from_plan(plan)?;
        if reference.sha256 != digest {
            return Err(NativeTraceError::Binding);
        }
        match expansion {
            None if reference != writer.binding.selected_plan => {
                return Err(NativeTraceError::Binding);
            }
            Some(expansion) => {
                let selected = self
                    .selected
                    .as_ref()
                    .map(|plan| &plan.stored.plan)
                    .ok_or(NativeTraceError::Binding)?;
                expansion.validate(selected, plan)?;
            }
            _ => {}
        }
        for node in &plan.operations {
            if let ReadOperation::ReadBackingRange { backing, .. } = &node.operation {
                if !writer
                    .binding
                    .dependency_revisions
                    .contains(&backing.capture.source)
                {
                    return Err(NativeTraceError::Binding);
                }
            }
        }
        let record = StoredPlan {
            plan: plan.clone(),
            expansion: expansion.cloned(),
        };
        let envelope = storage::envelope(&writer.binding.source_revision, storage::PLAN, &record)?;
        if expansion.is_some() {
            self.expanded = None;
        }
        let reservation = super::super::reader::reserve(envelope.payload.len() as u64)?;
        let record_sha256 = envelope.record_id.clone();
        if self.write_envelope(writer, storage::PLAN, digest, envelope)? {
            self.plans = self.plans.checked_add(1).ok_or(NativeTraceError::Binding)?;
        }
        let cached = RecordedPlan {
            digest: digest.into(),
            stored: record,
            record_sha256,
            _reservation: reservation,
        };
        if expansion.is_none() {
            self.selected = Some(cached);
        } else {
            self.expanded = Some(cached);
        }
        Ok(())
    }

    pub(super) fn plan_record(&self, digest: &str) -> Option<&RecordedPlan> {
        self.selected
            .iter()
            .chain(self.expanded.iter())
            .find(|plan| plan.digest == digest)
    }

    pub(super) fn record(
        &mut self,
        writer: &NativeTraceWriter,
        mut record: NativeTraceRecord,
    ) -> Result<()> {
        if self.sealed || self.has_event(writer, record.attempt.sequence)? {
            return Err(NativeTraceError::Binding);
        }
        record.plan_record_sha256 = self.validate_operation(writer, &record)?;
        record.validate()?;
        self.pending_parents.remove(&record.attempt.sequence);
        if let Some(parent) = record.attempt.parent_sequence {
            if self.has_event(writer, parent)? {
                return Err(NativeTraceError::Operation);
            }
            self.pending_parents.insert(parent);
        } else {
            self.advance_coverage(writer, &record)?;
        }
        if self.pending_parents.len() > 512 {
            return Err(NativeTraceError::Operation);
        }
        self.append(writer, record)
    }

    fn advance_coverage(
        &mut self,
        writer: &NativeTraceWriter,
        record: &NativeTraceRecord,
    ) -> Result<()> {
        if matches!(record.outcome, NativeTraceOutcome::Failed { .. }) {
            return Ok(());
        }
        let Some(required) = writer.binding.ranges.ranges().get(self.required_range) else {
            return Err(NativeTraceError::Coverage);
        };
        if record.attempt.range.start() != self.required_offset
            || record.attempt.range.end() > required.end()
        {
            return Err(NativeTraceError::Coverage);
        }
        self.required_offset = record.attempt.range.end();
        if self.required_offset == required.end() {
            self.required_range += 1;
            self.required_offset = writer
                .binding
                .ranges
                .ranges()
                .get(self.required_range)
                .map_or(0, |range| range.start());
        }
        Ok(())
    }

    pub(super) fn finish(
        &mut self,
        writer: &NativeTraceWriter,
        output_sha256: &str,
    ) -> Result<NativeReadTraceRef> {
        if self.sealed
            || !self.pending_parents.is_empty()
            || self.required_range != writer.binding.ranges.ranges().len()
        {
            return Err(NativeTraceError::Coverage);
        }
        self.flush(writer)?;
        let manifest = NativeTraceManifest {
            binding: writer.binding.clone(),
            storage_identity_sha256: writer.storage_identity.clone(),
            trace_id: writer.trace_id.clone(),
            event_count: self.events,
            plan_count: self.plans,
            page_count: self.page.index,
            page_rows: writer.configuration.policy.page_rows,
            page_bytes: writer.configuration.policy.page_bytes,
            last_page: self
                .page
                .previous
                .clone()
                .ok_or(NativeTraceError::Coverage)?,
            output_sha256: output_sha256.into(),
        };
        let envelope = storage::envelope(
            &writer.binding.source_revision,
            storage::MANIFEST,
            &manifest,
        )?;
        let reference = manifest.reference(envelope.record_id.clone())?;
        self.write_envelope(writer, storage::MANIFEST, "manifest", envelope)?;
        self.sealed = true;
        Ok(reference)
    }
}

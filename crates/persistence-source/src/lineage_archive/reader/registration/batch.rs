use std::collections::HashMap;

use domain::evidence_lineage::{
    AssertionIdentity, EvidenceKind, EvidenceRef, GenerationRef, LineageRelationKind,
};
use persistence_sqlite::repositories::ArchivedOutputAssertion;

use super::super::verification::demand::{InputSlot, UniqueParent};
use super::super::verification::demand_outputs::{CompactOutput, CompactRef};
use super::batch_cost::{
    compact_ref_to_evidence, estimate_compact_cost, estimate_record_cost, MAX_OUTPUTS_PER_SUBJECT,
};
use super::{
    budget, Error, RegistrationInput, Result, MAX_ROW_BYTES, REGISTRATION_BATCH_BYTES,
    REGISTRATION_BATCH_ROWS,
};

#[derive(Clone, PartialEq, Eq)]
pub(super) enum DictEntry {
    File(String),
    Artifact(String),
    Timeline(String),
    Source,
    Assertion(String, String),
    Other(Box<EvidenceRef>),
}

impl std::hash::Hash for DictEntry {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            Self::File(id) | Self::Artifact(id) | Self::Timeline(id) => id.hash(state),
            Self::Source => {}
            Self::Assertion(key, ver) => {
                key.hash(state);
                ver.hash(state);
            }
            Self::Other(reference) => reference.canonical_id_str().hash(state),
        }
    }
}

impl DictEntry {
    pub(super) fn from_ref(generation: &GenerationRef, reference: &EvidenceRef) -> Self {
        if reference.generation() == Some(generation) {
            if let Some(id) = reference.local_id() {
                match reference.kind() {
                    EvidenceKind::File => return Self::File(id.to_owned()),
                    EvidenceKind::Artifact => return Self::Artifact(id.to_owned()),
                    EvidenceKind::Timeline => return Self::Timeline(id.to_owned()),
                    _ => {}
                }
            }
        }
        if reference.kind() == EvidenceKind::SourceRevision
            && reference.source() == Some(generation.source_revision())
        {
            return Self::Source;
        }
        if let Some(identity) = reference.assertion_identity() {
            if identity.case_id() == generation.case_id() {
                return Self::Assertion(
                    identity.logical_key().to_owned(),
                    identity.version_id().to_owned(),
                );
            }
        }
        Self::Other(Box::new(reference.clone()))
    }

    pub(super) fn estimated_bytes(&self, generation: &GenerationRef) -> usize {
        let src = generation.source_revision();
        match self {
            Self::File(id) | Self::Artifact(id) | Self::Timeline(id) => {
                size_of::<EvidenceRef>()
                    + src.case_id.len() * 2
                    + src.source_id.len()
                    + generation.generation().len()
                    + id.len() * 2
                    + 80
            }
            Self::Source => {
                size_of::<EvidenceRef>() + src.case_id.len() * 2 + src.source_id.len() + 64
            }
            Self::Assertion(key, ver) => {
                size_of::<EvidenceRef>() + src.case_id.len() * 2 + key.len() + ver.len() * 2
            }
            Self::Other(reference) => budget::reference(reference),
        }
    }
}

pub(super) struct DictOutput {
    pub(super) assertion_idx: u32,
    pub(super) relation: LineageRelationKind,
    pub(super) ledger_sequence: u64,
    /// `None` means the output shares the owning row's exact `inputs`.
    pub(super) inputs: Option<Vec<u32>>,
}

pub(super) struct DictRow {
    pub(super) exec_idx: u32,
    pub(super) subject_idx: u32,
    pub(super) inputs: Vec<u32>,
    pub(super) historical_parents: Vec<bool>,
    pub(super) outputs: Option<Vec<DictOutput>>,
}

/// Compact dictionary-encoded batch that avoids constructing `EvidenceRef`
/// (and its BLAKE3 canonical IDs) when spilling directly to disk.
pub(super) struct RegistrationBatchFrame {
    pub(super) dict: Vec<DictEntry>,
    pub(super) rows: Vec<DictRow>,
    pub(super) live_bytes: usize,
    pub(super) raw_ref_uses: u64,
}

#[derive(Default)]
pub(super) struct BatchBuilder {
    dict: Vec<DictEntry>,
    index: HashMap<DictEntry, u32>,
    rows: Vec<DictRow>,
    expanded_bytes: usize,
    dict_bytes: usize,
    rows_bytes: usize,
    raw_ref_uses: u64,
}

impl BatchBuilder {
    pub(super) fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub(super) fn finish(&mut self) -> RegistrationBatchFrame {
        let dict = std::mem::take(&mut self.dict);
        let rows = std::mem::take(&mut self.rows);
        let live_bytes = self.dict_bytes.saturating_add(self.rows_bytes);
        let raw_ref_uses = self.raw_ref_uses;
        self.index.clear();
        self.expanded_bytes = 0;
        self.dict_bytes = 0;
        self.rows_bytes = 0;
        self.raw_ref_uses = 0;
        RegistrationBatchFrame {
            dict,
            rows,
            live_bytes,
            raw_ref_uses,
        }
    }

    fn has_room(&self, row_cost: usize) -> Result<bool> {
        if row_cost > MAX_ROW_BYTES {
            return Err(Error::Limit(budget::EXPANSION_LIMIT));
        }
        Ok(self.rows.is_empty()
            || (self.rows.len() < REGISTRATION_BATCH_ROWS
                && self.expanded_bytes.saturating_add(row_cost) <= REGISTRATION_BATCH_BYTES))
    }

    fn commit_row(&mut self, row: DictRow, row_cost: usize, raw_uses: u64) {
        let mut mem = size_of::<DictRow>()
            + row.inputs.len().saturating_mul(size_of::<u32>())
            + row.historical_parents.len();
        if let Some(outputs) = &row.outputs {
            mem = mem.saturating_add(outputs.len().saturating_mul(size_of::<DictOutput>()));
            for out in outputs {
                if let Some(inputs) = &out.inputs {
                    mem = mem.saturating_add(inputs.len().saturating_mul(size_of::<u32>()));
                }
            }
        }
        self.rows.push(row);
        self.expanded_bytes = self.expanded_bytes.saturating_add(row_cost);
        self.rows_bytes = self.rows_bytes.saturating_add(mem);
        self.raw_ref_uses = self.raw_ref_uses.saturating_add(raw_uses);
    }

    fn intern_entry(&mut self, generation: &GenerationRef, entry: DictEntry) -> Result<u32> {
        if let Some(&idx) = self.index.get(&entry) {
            return Ok(idx);
        }
        let idx = u32::try_from(self.dict.len())
            .map_err(|_| Error::Limit("archive registration dictionary"))?;
        self.dict_bytes = self
            .dict_bytes
            .saturating_add(entry.estimated_bytes(generation));
        self.dict.push(entry.clone());
        self.index.insert(entry, idx);
        Ok(idx)
    }

    fn intern_ref(&mut self, generation: &GenerationRef, reference: &EvidenceRef) -> Result<u32> {
        self.intern_entry(generation, DictEntry::from_ref(generation, reference))
    }

    /// Returns `Ok(false)` without mutating state if the current batch must be flushed first.
    pub(super) fn try_push_record(
        &mut self,
        record: &impl RegistrationInput,
        historical_parents: &[bool],
        archived: Option<&[ArchivedOutputAssertion]>,
    ) -> Result<bool> {
        let fixed_inputs = record.fixed_inputs();
        if fixed_inputs.len() != historical_parents.len() {
            return Err(Error::Conflict("archive parent proof count"));
        }
        let subject = record.subject();
        if !matches!(
            subject.kind(),
            EvidenceKind::Artifact | EvidenceKind::Timeline
        ) {
            return Err(Error::Binding("processing archive evidence"));
        }
        let exec = record.execution().subject();
        let generation = record.execution().verification().receipt().generation();
        let row_cost =
            estimate_record_cost(exec, subject, fixed_inputs, historical_parents, archived)?;
        if !self.has_room(row_cost)? {
            return Ok(false);
        }
        let exec_idx = self.intern_ref(generation, exec)?;
        let subject_idx = self.intern_ref(generation, subject)?;
        let inputs: Vec<u32> = fixed_inputs
            .iter()
            .map(|r| self.intern_ref(generation, r))
            .collect::<Result<_>>()?;
        let mut raw_uses = 2u64 + inputs.len() as u64;
        let outputs = archived
            .map(|rows| {
                let mut out = Vec::with_capacity(rows.len());
                for prior in rows {
                    if prior.subject != *subject {
                        return Err(Error::Conflict("archive output subject"));
                    }
                    let assertion_idx = self.intern_ref(generation, &prior.assertion)?;
                    let prior_inputs = if prior.fixed_inputs == fixed_inputs {
                        None
                    } else {
                        Some(
                            prior
                                .fixed_inputs
                                .iter()
                                .map(|r| self.intern_ref(generation, r))
                                .collect::<Result<Vec<_>>>()?,
                        )
                    };
                    raw_uses += 2 + prior.fixed_inputs.len() as u64;
                    out.push(DictOutput {
                        assertion_idx,
                        relation: prior.relation,
                        ledger_sequence: prior.ledger_sequence,
                        inputs: prior_inputs,
                    });
                }
                Ok::<_, Error>(out)
            })
            .transpose()?;
        self.commit_row(
            DictRow {
                exec_idx,
                subject_idx,
                inputs,
                historical_parents: historical_parents.to_vec(),
                outputs,
            },
            row_cost,
            raw_uses,
        );
        Ok(true)
    }

    /// Returns `Ok(false)` without mutating state if the current batch must be flushed first.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn try_push_compact(
        &mut self,
        generation: &GenerationRef,
        exec_key: &str,
        exec_ver: &str,
        subject_kind: u8,
        subject_local: &str,
        slots: &[InputSlot],
        parents: &[UniqueParent],
        other_inputs: &[EvidenceRef],
        historical_parents: &[bool],
        archived: Option<&[CompactOutput]>,
        output_gens: &[GenerationRef],
    ) -> Result<bool> {
        if slots.len() != historical_parents.len() {
            return Err(Error::Conflict("archive parent proof count"));
        }
        if let Some(rows) = archived {
            if rows.len() > MAX_OUTPUTS_PER_SUBJECT {
                return Err(Error::Limit("availability references"));
            }
        }
        let subject_entry = match subject_kind {
            0 => DictEntry::Artifact(subject_local.to_owned()),
            1 => DictEntry::Timeline(subject_local.to_owned()),
            _ => return Err(Error::Binding("processing archive evidence")),
        };
        let row_cost = estimate_compact_cost(
            generation,
            exec_key,
            exec_ver,
            subject_local,
            slots,
            parents,
            other_inputs,
            historical_parents,
            archived,
            output_gens,
        )?;
        if !self.has_room(row_cost)? {
            return Ok(false);
        }
        let exec_idx = self.intern_entry(
            generation,
            DictEntry::Assertion(exec_key.to_owned(), exec_ver.to_owned()),
        )?;
        let subject_idx = self.intern_entry(generation, subject_entry)?;
        let inputs = self.intern_slots(generation, slots, parents, other_inputs)?;
        let mut raw_uses = 2u64 + inputs.len() as u64;
        let outputs = archived
            .map(|rows| {
                self.intern_compact_outputs(generation, rows, &inputs, output_gens, &mut raw_uses)
            })
            .transpose()?;
        self.commit_row(
            DictRow {
                exec_idx,
                subject_idx,
                inputs,
                historical_parents: historical_parents.to_vec(),
                outputs,
            },
            row_cost,
            raw_uses,
        );
        Ok(true)
    }

    fn intern_slots(
        &mut self,
        generation: &GenerationRef,
        slots: &[InputSlot],
        parents: &[UniqueParent],
        other_inputs: &[EvidenceRef],
    ) -> Result<Vec<u32>> {
        slots
            .iter()
            .map(|slot| match *slot {
                InputSlot::Parent(idx) => {
                    let id = parents[idx as usize].file_entry_id.0.clone();
                    self.intern_entry(generation, DictEntry::File(id))
                }
                InputSlot::Other(idx) => self.intern_ref(generation, &other_inputs[idx as usize]),
            })
            .collect()
    }

    fn intern_compact_outputs(
        &mut self,
        generation: &GenerationRef,
        rows: &[CompactOutput],
        row_inputs: &[u32],
        output_gens: &[GenerationRef],
        raw_uses: &mut u64,
    ) -> Result<Vec<DictOutput>> {
        let mut out = Vec::with_capacity(rows.len());
        for prior in rows {
            let assertion_entry = match &prior.assertion_other {
                Some(other) => DictEntry::from_ref(generation, other),
                None if prior.assertion_case == generation.case_id() => {
                    DictEntry::Assertion(prior.assertion_key.clone(), prior.assertion_ver.clone())
                }
                None => {
                    let id = AssertionIdentity::new(
                        &prior.assertion_case,
                        &prior.assertion_key,
                        &prior.assertion_ver,
                    )?;
                    DictEntry::Other(Box::new(EvidenceRef::assertion(id)?))
                }
            };
            let assertion_idx = self.intern_entry(generation, assertion_entry)?;
            let decoded: Vec<u32> = prior
                .fixed_inputs
                .iter()
                .map(|r| self.intern_compact_ref(generation, r, output_gens))
                .collect::<Result<_>>()?;
            *raw_uses += 2 + decoded.len() as u64;
            let inputs = (decoded != row_inputs).then_some(decoded);
            out.push(DictOutput {
                assertion_idx,
                relation: prior.relation,
                ledger_sequence: prior.ledger_sequence,
                inputs,
            });
        }
        Ok(out)
    }

    fn intern_compact_ref(
        &mut self,
        generation: &GenerationRef,
        input: &CompactRef,
        output_gens: &[GenerationRef],
    ) -> Result<u32> {
        let entry = match input {
            CompactRef::File(g, id) if output_gens.get(usize::from(*g)) == Some(generation) => {
                DictEntry::File(id.clone())
            }
            CompactRef::Artifact(g, id) if output_gens.get(usize::from(*g)) == Some(generation) => {
                DictEntry::Artifact(id.clone())
            }
            CompactRef::Timeline(g, id) if output_gens.get(usize::from(*g)) == Some(generation) => {
                DictEntry::Timeline(id.clone())
            }
            CompactRef::SourceRevision(case_id, source_id, revision) => {
                let src = generation.source_revision();
                if case_id == &src.case_id
                    && source_id == &src.source_id
                    && *revision == src.revision
                {
                    DictEntry::Source
                } else {
                    DictEntry::Other(Box::new(compact_ref_to_evidence(input, output_gens)?))
                }
            }
            _ => DictEntry::Other(Box::new(compact_ref_to_evidence(input, output_gens)?)),
        };
        self.intern_entry(generation, entry)
    }
}

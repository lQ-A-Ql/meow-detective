use domain::evidence_lineage::{EvidenceRef, GenerationRef};
use domain::structure::{ObjectVersionId, SourceRevisionRef};
use domain::{ArtifactId, FileEntryId, TimelineEventId};
use persistence_sqlite::repositories::ArchivedOutputAssertion;

use super::super::verification::demand::{InputSlot, UniqueParent};
use super::super::verification::demand_outputs::{CompactOutput, CompactRef};
use super::{budget, Error, Result};

pub(super) const MAX_OUTPUTS_PER_SUBJECT: usize = 4096;

pub(super) fn compact_ref_to_evidence(
    input: &CompactRef,
    output_gens: &[GenerationRef],
) -> Result<EvidenceRef> {
    Ok(match input {
        CompactRef::File(g, id) => EvidenceRef::file(
            output_gens
                .get(usize::from(*g))
                .ok_or(Error::Conflict("archive output spill"))?
                .clone(),
            FileEntryId(id.clone()),
        )?,
        CompactRef::Artifact(g, id) => EvidenceRef::artifact(
            output_gens
                .get(usize::from(*g))
                .ok_or(Error::Conflict("archive output spill"))?
                .clone(),
            ArtifactId(id.clone()),
        )?,
        CompactRef::Timeline(g, id) => EvidenceRef::timeline(
            output_gens
                .get(usize::from(*g))
                .ok_or(Error::Conflict("archive output spill"))?
                .clone(),
            TimelineEventId(id.clone()),
        )?,
        CompactRef::SourceRevision(case_id, source_id, revision) => {
            EvidenceRef::source_revision(SourceRevisionRef {
                case_id: case_id.clone(),
                source_id: source_id.clone(),
                revision: *revision,
            })?
        }
        CompactRef::ObjectVersion(case_id, id) => {
            EvidenceRef::object_version(case_id.clone(), ObjectVersionId(id.clone()))?
        }
        CompactRef::Other(json) => serde_json::from_slice(json)?,
    })
}

pub(super) fn estimate_record_cost(
    exec: &EvidenceRef,
    subject: &EvidenceRef,
    fixed_inputs: &[EvidenceRef],
    historical_parents: &[bool],
    archived: Option<&[ArchivedOutputAssertion]>,
) -> Result<usize> {
    let mut expanded = budget::reference(exec)
        .saturating_add(budget::reference(subject))
        .saturating_add(fixed_inputs.iter().map(budget::reference).sum::<usize>());
    budget::charge(&mut expanded, historical_parents.len())?;
    if let Some(rows) = archived {
        if rows.len() > MAX_OUTPUTS_PER_SUBJECT {
            return Err(Error::Limit("availability references"));
        }
        for row in rows {
            budget::charge(&mut expanded, budget::output(row))?;
        }
    }
    Ok(expanded)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn estimate_compact_cost(
    generation: &GenerationRef,
    exec_key: &str,
    exec_ver: &str,
    subject_local: &str,
    slots: &[InputSlot],
    parents: &[UniqueParent],
    other_inputs: &[EvidenceRef],
    historical_parents: &[bool],
    archived: Option<&[CompactOutput]>,
    output_gens: &[GenerationRef],
) -> Result<usize> {
    let src = generation.source_revision();
    let exec_cost = size_of::<EvidenceRef>()
        + generation.case_id().len() * 2
        + exec_key.len()
        + exec_ver.len() * 2;
    let subject_cost = size_of::<EvidenceRef>()
        + src.case_id.len() * 2
        + src.source_id.len()
        + generation.generation().len()
        + subject_local.len() * 2
        + 80;
    let mut expanded = exec_cost.saturating_add(subject_cost);
    for slot in slots {
        let cost = match *slot {
            InputSlot::Parent(idx) => {
                let p = &parents[idx as usize];
                let src = generation.source_revision();
                size_of::<EvidenceRef>()
                    + src.case_id.len() * 2
                    + src.source_id.len()
                    + generation.generation().len()
                    + p.canonical_id.len()
                    + p.file_entry_id.0.len() * 2
            }
            InputSlot::Other(idx) => budget::reference(&other_inputs[idx as usize]),
        };
        budget::charge(&mut expanded, cost)?;
    }
    budget::charge(&mut expanded, historical_parents.len())?;
    if let Some(rows) = archived {
        for prior in rows {
            let assertion_cost = match &prior.assertion_other {
                Some(other) => budget::reference(other),
                None => {
                    size_of::<EvidenceRef>()
                        + prior.assertion_case.len() * 2
                        + prior.assertion_key.len()
                        + prior.assertion_ver.len() * 2
                }
            };
            let mut cost = size_of::<ArchivedOutputAssertion>()
                .saturating_sub(2 * size_of::<EvidenceRef>())
                .saturating_add(subject_cost)
                .saturating_add(assertion_cost);
            for input in &prior.fixed_inputs {
                cost = cost.saturating_add(estimate_compact_ref_cost(input, output_gens)?);
            }
            budget::charge(&mut expanded, cost)?;
        }
    }
    Ok(expanded)
}

fn estimate_compact_ref_cost(input: &CompactRef, output_gens: &[GenerationRef]) -> Result<usize> {
    Ok(match input {
        CompactRef::File(g, id) | CompactRef::Artifact(g, id) | CompactRef::Timeline(g, id) => {
            let gen = output_gens
                .get(usize::from(*g))
                .ok_or(Error::Conflict("archive output spill"))?;
            let src = gen.source_revision();
            size_of::<EvidenceRef>()
                + src.case_id.len() * 2
                + src.source_id.len()
                + gen.generation().len()
                + id.len() * 2
                + 80
        }
        CompactRef::SourceRevision(case_id, source_id, _) => {
            size_of::<EvidenceRef>() + case_id.len() * 2 + source_id.len() + 64
        }
        CompactRef::ObjectVersion(case_id, id) => {
            size_of::<EvidenceRef>() + case_id.len() * 2 + id.len() * 2 + 64
        }
        CompactRef::Other(json) => size_of::<EvidenceRef>() + json.len(),
    })
}

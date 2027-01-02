use std::borrow::Cow;

use domain::evidence_lineage::{
    AssertionIdentity, EvidenceKind, EvidenceRef, GenerationRef, LineageRelationKind,
};
use domain::{ArtifactId, FileEntryId, TimelineEventId};
use persistence_sqlite::repositories::ArchivedOutputAssertion;
use serde::{Deserialize, Serialize};

use super::{budget, Error, PreparedRow, RegistrationInput, Result};

// The execution receipt owns the common generation. Keep the full identity for
// references outside that generation, including cross-generation dependencies.
#[derive(PartialEq, Eq, Serialize, Deserialize)]
enum Reference<'a> {
    File(Cow<'a, str>),
    Artifact(Cow<'a, str>),
    Timeline(Cow<'a, str>),
    Source,
    Assertion(Cow<'a, str>, Cow<'a, str>),
    Other(Cow<'a, EvidenceRef>),
}

impl<'a> Reference<'a> {
    fn from_ref(reference: &'a EvidenceRef, generation: &GenerationRef) -> Self {
        if reference.generation() == Some(generation) {
            if let Some(id) = reference.local_id() {
                match reference.kind() {
                    EvidenceKind::File => return Self::File(id.into()),
                    EvidenceKind::Artifact => return Self::Artifact(id.into()),
                    EvidenceKind::Timeline => return Self::Timeline(id.into()),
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
                    identity.logical_key().into(),
                    identity.version_id().into(),
                );
            }
        }
        Self::Other(Cow::Borrowed(reference))
    }

    fn restore(self, generation: &GenerationRef) -> Result<EvidenceRef> {
        Ok(match self {
            Self::File(id) => EvidenceRef::file(generation.clone(), FileEntryId(id.into_owned()))?,
            Self::Artifact(id) => {
                EvidenceRef::artifact(generation.clone(), ArtifactId(id.into_owned()))?
            }
            Self::Timeline(id) => {
                EvidenceRef::timeline(generation.clone(), TimelineEventId(id.into_owned()))?
            }
            Self::Source => EvidenceRef::source_revision(generation.source_revision().clone())?,
            Self::Assertion(key, id) => EvidenceRef::assertion(AssertionIdentity::new(
                generation.case_id(),
                key.into_owned(),
                id.into_owned(),
            )?)?,
            Self::Other(reference) => reference.into_owned(),
        })
    }
}

#[derive(Serialize, Deserialize)]
struct Row<'a>(
    Reference<'a>,
    Reference<'a>,
    Vec<Reference<'a>>,
    Vec<bool>,
    Option<Vec<PriorOutput<'a>>>,
);

#[derive(Serialize, Deserialize)]
struct PriorOutput<'a> {
    assertion: Option<Reference<'a>>,
    inputs: Option<Vec<Reference<'a>>>,
    relation: LineageRelationKind,
    sequence: u64,
}

pub(super) fn encode(
    bytes: &mut Vec<u8>,
    record: &impl RegistrationInput,
    historical_parents: Vec<bool>,
    archived: Option<&[ArchivedOutputAssertion]>,
) -> Result<()> {
    let link = record.execution();
    let generation = link.verification().receipt().generation();
    encode_prepared(
        bytes,
        generation,
        link.subject(),
        record.subject(),
        record.fixed_inputs(),
        historical_parents,
        archived,
    )
}

pub(super) fn encode_prepared(
    bytes: &mut Vec<u8>,
    generation: &GenerationRef,
    execution_subject: &EvidenceRef,
    subject: &EvidenceRef,
    fixed_inputs: &[EvidenceRef],
    historical_parents: Vec<bool>,
    archived: Option<&[ArchivedOutputAssertion]>,
) -> Result<()> {
    let inputs = fixed_inputs
        .iter()
        .map(|input| Reference::from_ref(input, generation))
        .collect();
    let prior = archived
        .map(|rows| {
            rows.iter()
                .map(|prior| {
                    if prior.subject != *subject {
                        return Err(Error::Conflict("archive output subject"));
                    }
                    Ok(PriorOutput {
                        assertion: (prior.assertion != *execution_subject)
                            .then(|| Reference::from_ref(&prior.assertion, generation)),
                        inputs: (prior.fixed_inputs != fixed_inputs).then(|| {
                            prior
                                .fixed_inputs
                                .iter()
                                .map(|input| Reference::from_ref(input, generation))
                                .collect()
                        }),
                        relation: prior.relation,
                        sequence: prior.ledger_sequence,
                    })
                })
                .collect::<Result<Vec<_>>>()
        })
        .transpose()?;
    let row = Row(
        Reference::from_ref(execution_subject, generation),
        Reference::from_ref(subject, generation),
        inputs,
        historical_parents,
        prior,
    );
    bytes.clear();
    serde_json::to_writer(bytes, &row)?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(super) fn encode_compact(
    bytes: &mut Vec<u8>,
    generation: &GenerationRef,
    exec_key: &str,
    exec_ver: &str,
    subject_kind: u8,
    subject_local: &str,
    slots: &[super::super::verification::demand::InputSlot],
    parents: &[super::super::verification::demand::UniqueParent],
    other_inputs: &[EvidenceRef],
    historical_parents: Vec<bool>,
    archived: Option<&[super::super::verification::demand_outputs::CompactOutput]>,
    output_gens: &[GenerationRef],
) -> Result<()> {
    use super::super::verification::demand::InputSlot;

    let exec_ref = Reference::Assertion(Cow::Borrowed(exec_key), Cow::Borrowed(exec_ver));
    let subj_ref = if subject_kind == 0 {
        Reference::Artifact(Cow::Borrowed(subject_local))
    } else {
        Reference::Timeline(Cow::Borrowed(subject_local))
    };
    let inputs: Vec<Reference<'_>> = slots
        .iter()
        .map(|slot| match *slot {
            InputSlot::Parent(idx) => Reference::File(Cow::Borrowed(
                parents[idx as usize].file_entry_id.0.as_str(),
            )),
            InputSlot::Other(idx) => Reference::from_ref(&other_inputs[idx as usize], generation),
        })
        .collect();
    let prior = archived
        .map(|rows| {
            rows.iter()
                .map(|row| {
                    let assertion_ref = match &row.assertion_other {
                        Some(other) => Reference::from_ref(other, generation),
                        None if row.assertion_case == generation.case_id() => Reference::Assertion(
                            Cow::Borrowed(row.assertion_key.as_str()),
                            Cow::Borrowed(row.assertion_ver.as_str()),
                        ),
                        None => Reference::Other(Cow::Owned(EvidenceRef::assertion(
                            AssertionIdentity::new(
                                row.assertion_case.as_str(),
                                row.assertion_key.as_str(),
                                row.assertion_ver.as_str(),
                            )?,
                        )?)),
                    };
                    let decoded_inputs: Vec<Reference<'_>> = row
                        .fixed_inputs
                        .iter()
                        .map(|r| compact_to_reference(r, generation, output_gens))
                        .collect::<Result<_>>()?;
                    Ok(PriorOutput {
                        assertion: (assertion_ref != exec_ref).then_some(assertion_ref),
                        inputs: (decoded_inputs != inputs).then_some(decoded_inputs),
                        relation: row.relation,
                        sequence: row.ledger_sequence,
                    })
                })
                .collect::<Result<Vec<_>>>()
        })
        .transpose()?;
    let row = Row(exec_ref, subj_ref, inputs, historical_parents, prior);
    bytes.clear();
    serde_json::to_writer(bytes, &row)?;
    Ok(())
}

fn compact_to_reference<'a>(
    input: &'a super::super::verification::demand_outputs::CompactRef,
    generation: &GenerationRef,
    output_gens: &'a [GenerationRef],
) -> Result<Reference<'a>> {
    use super::super::verification::demand_outputs::CompactRef;
    Ok(match input {
        CompactRef::File(g, id) => {
            let gen = output_gens
                .get(usize::from(*g))
                .ok_or(Error::Conflict("archive output spill"))?;
            if gen == generation {
                Reference::File(Cow::Borrowed(id.as_str()))
            } else {
                Reference::Other(Cow::Owned(EvidenceRef::file(
                    gen.clone(),
                    FileEntryId(id.clone()),
                )?))
            }
        }
        CompactRef::Artifact(g, id) => {
            let gen = output_gens
                .get(usize::from(*g))
                .ok_or(Error::Conflict("archive output spill"))?;
            if gen == generation {
                Reference::Artifact(Cow::Borrowed(id.as_str()))
            } else {
                Reference::Other(Cow::Owned(EvidenceRef::artifact(
                    gen.clone(),
                    ArtifactId(id.clone()),
                )?))
            }
        }
        CompactRef::Timeline(g, id) => {
            let gen = output_gens
                .get(usize::from(*g))
                .ok_or(Error::Conflict("archive output spill"))?;
            if gen == generation {
                Reference::Timeline(Cow::Borrowed(id.as_str()))
            } else {
                Reference::Other(Cow::Owned(EvidenceRef::timeline(
                    gen.clone(),
                    TimelineEventId(id.clone()),
                )?))
            }
        }
        CompactRef::SourceRevision(case_id, source_id, revision) => {
            let src = generation.source_revision();
            if case_id == &src.case_id && source_id == &src.source_id && *revision == src.revision {
                Reference::Source
            } else {
                Reference::Other(Cow::Owned(EvidenceRef::source_revision(
                    domain::structure::SourceRevisionRef {
                        case_id: case_id.clone(),
                        source_id: source_id.clone(),
                        revision: *revision,
                    },
                )?))
            }
        }
        CompactRef::ObjectVersion(case_id, id) => {
            Reference::Other(Cow::Owned(EvidenceRef::object_version(
                case_id.clone(),
                domain::structure::ObjectVersionId(id.clone()),
            )?))
        }
        CompactRef::Other(json) => Reference::Other(Cow::Owned(serde_json::from_slice(json)?)),
    })
}

pub(super) fn decode(bytes: &[u8], generation: &GenerationRef) -> Result<(PreparedRow, usize)> {
    let Row(execution, subject, inputs, historical_parents, prior) = serde_json::from_slice(bytes)?;
    if inputs.len() != historical_parents.len() {
        return Err(Error::Conflict("archive parent proof count"));
    }
    let execution_subject = execution.restore(generation)?;
    let subject = subject.restore(generation)?;
    let fixed_inputs = inputs
        .into_iter()
        .map(|input| input.restore(generation))
        .collect::<Result<Vec<_>>>()?;
    let mut expanded = budget::reference(&execution_subject)
        + budget::reference(&subject)
        + fixed_inputs.iter().map(budget::reference).sum::<usize>();
    budget::charge(&mut expanded, historical_parents.len())?;
    let historical_outputs = prior
        .map(|rows| {
            if rows.len() > 4096 {
                return Err(Error::Limit("availability references"));
            }
            rows.into_iter()
                .map(|row| {
                    let output = ArchivedOutputAssertion {
                        assertion: match row.assertion {
                            Some(value) => value.restore(generation)?,
                            None => execution_subject.clone(),
                        },
                        subject: subject.clone(),
                        fixed_inputs: match row.inputs {
                            Some(inputs) => inputs
                                .into_iter()
                                .map(|input| input.restore(generation))
                                .collect::<Result<_>>()?,
                            None => fixed_inputs.clone(),
                        },
                        relation: row.relation,
                        ledger_sequence: row.sequence,
                    };
                    budget::charge(&mut expanded, budget::output(&output))?;
                    Ok(output)
                })
                .collect::<Result<Vec<_>>>()
        })
        .transpose()?;
    Ok((
        PreparedRow {
            execution_subject,
            subject,
            fixed_inputs,
            historical_parents,
            historical_outputs,
        },
        expanded,
    ))
}

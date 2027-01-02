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
#[derive(Serialize, Deserialize)]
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
    let inputs = record
        .fixed_inputs()
        .iter()
        .map(|input| Reference::from_ref(input, generation))
        .collect();
    let prior = archived
        .map(|rows| {
            rows.iter()
                .map(|prior| {
                    if prior.subject != *record.subject() {
                        return Err(Error::Conflict("archive output subject"));
                    }
                    Ok(PriorOutput {
                        assertion: (prior.assertion != *link.subject())
                            .then(|| Reference::from_ref(&prior.assertion, generation)),
                        inputs: (prior.fixed_inputs != record.fixed_inputs()).then(|| {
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
        Reference::from_ref(link.subject(), generation),
        Reference::from_ref(record.subject(), generation),
        inputs,
        historical_parents,
        prior,
    );
    bytes.clear();
    serde_json::to_writer(bytes, &row)?;
    Ok(())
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

use std::borrow::Cow;

use domain::evidence_lineage::{AssertionIdentity, EvidenceKind, EvidenceRef, GenerationRef};
use domain::{ArtifactId, FileEntryId, TimelineEventId};
use serde::{Deserialize, Serialize};

use super::{Error, PreparedRow, RegistrationInput, Result};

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
struct Row<'a>(Reference<'a>, Reference<'a>, Vec<Reference<'a>>, Vec<bool>);

pub(super) fn encode(
    bytes: &mut Vec<u8>,
    record: &impl RegistrationInput,
    historical_parents: Vec<bool>,
) -> Result<()> {
    let link = record.execution();
    let generation = link.verification().receipt().generation();
    let inputs = record
        .fixed_inputs()
        .iter()
        .map(|input| Reference::from_ref(input, generation))
        .collect();
    let row = Row(
        Reference::from_ref(link.subject(), generation),
        Reference::from_ref(record.subject(), generation),
        inputs,
        historical_parents,
    );
    bytes.clear();
    serde_json::to_writer(bytes, &row)?;
    Ok(())
}

pub(super) fn decode(bytes: &[u8], generation: &GenerationRef) -> Result<PreparedRow> {
    let Row(execution, subject, inputs, historical_parents) = serde_json::from_slice(bytes)?;
    if inputs.len() != historical_parents.len() {
        return Err(Error::Conflict("archive parent proof count"));
    }
    Ok(PreparedRow {
        execution_subject: execution.restore(generation)?,
        subject: subject.restore(generation)?,
        fixed_inputs: inputs
            .into_iter()
            .map(|input| input.restore(generation))
            .collect::<Result<_>>()?,
        historical_parents,
    })
}

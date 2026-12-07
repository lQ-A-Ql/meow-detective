use domain::{
    evidence_lineage::{EvidenceKind, EvidenceRef, GenerationRef},
    ArtifactId, FileEntryId, TimelineEventId,
};
use thiserror::Error;

use crate::proto::meow::evidence::v1 as wire;

#[derive(Debug, Error)]
pub enum EvidenceReferenceError {
    #[error("evidence reference is incomplete")]
    Incomplete,
    #[error("evidence reference must identify a catalog file")]
    NotFile,
    #[error("evidence reference kind is unsupported")]
    UnsupportedKind,
    #[error(transparent)]
    Identity(#[from] domain::evidence_lineage::EvidenceLineageError),
}

pub fn from_proto(value: &wire::EvidenceRef) -> Result<EvidenceRef, EvidenceReferenceError> {
    use wire::evidence_ref::Target;
    let target = value
        .target
        .as_ref()
        .ok_or(EvidenceReferenceError::Incomplete)?;
    let (generation, local_id) = match target {
        Target::File(value) => (&value.generation, &value.file_entry_id),
        Target::Artifact(value) => (&value.generation, &value.artifact_id),
        Target::Timeline(value) => (&value.generation, &value.timeline_event_id),
    };
    let generation = generation
        .as_ref()
        .ok_or(EvidenceReferenceError::Incomplete)?;
    let source = generation
        .source_revision
        .as_ref()
        .ok_or(EvidenceReferenceError::Incomplete)?;
    let generation = GenerationRef::new(
        domain::structure::SourceRevisionRef {
            case_id: source.case_id.clone(),
            source_id: source.source_id.clone(),
            revision: source.revision,
        },
        generation.generation.clone(),
    )?;
    Ok(match target {
        Target::File(_) => EvidenceRef::file(generation, FileEntryId(local_id.clone()))?,
        Target::Artifact(_) => EvidenceRef::artifact(generation, ArtifactId(local_id.clone()))?,
        Target::Timeline(_) => {
            EvidenceRef::timeline(generation, TimelineEventId(local_id.clone()))?
        }
    })
}

pub fn file_from_proto(value: &wire::EvidenceRef) -> Result<EvidenceRef, EvidenceReferenceError> {
    if !matches!(
        value.target.as_ref(),
        Some(wire::evidence_ref::Target::File(_))
    ) {
        return Err(EvidenceReferenceError::NotFile);
    }
    from_proto(value)
}

pub fn to_proto(value: &EvidenceRef) -> Result<wire::EvidenceRef, EvidenceReferenceError> {
    use wire::evidence_ref::Target;
    value.validate()?;
    let generation = value
        .generation()
        .ok_or(EvidenceReferenceError::Incomplete)?;
    let generation = Some(wire::GenerationRef {
        source_revision: Some(crate::binding::revision_to_proto(
            generation.source_revision(),
        )),
        generation: generation.generation().to_owned(),
    });
    let local_id = value
        .local_id()
        .ok_or(EvidenceReferenceError::Incomplete)?
        .to_owned();
    let target = match value.kind() {
        EvidenceKind::File => Target::File(wire::FileEvidenceRef {
            generation,
            file_entry_id: local_id,
        }),
        EvidenceKind::Artifact => Target::Artifact(wire::ArtifactEvidenceRef {
            generation,
            artifact_id: local_id,
        }),
        EvidenceKind::Timeline => Target::Timeline(wire::TimelineEvidenceRef {
            generation,
            timeline_event_id: local_id,
        }),
        _ => return Err(EvidenceReferenceError::UnsupportedKind),
    };
    Ok(wire::EvidenceRef {
        target: Some(target),
    })
}

use domain::{
    evidence_lineage::{EvidenceKind, EvidenceRef, GenerationRef},
    FileEntryId,
};
use thiserror::Error;

use crate::proto::meow::{common::v1 as common, evidence::v1 as wire};

#[derive(Debug, Error)]
pub enum EvidenceReferenceError {
    #[error("file evidence reference is incomplete")]
    Incomplete,
    #[error("evidence reference must identify a catalog file")]
    NotFile,
    #[error(transparent)]
    Identity(#[from] domain::evidence_lineage::EvidenceLineageError),
}

pub fn from_proto(value: &wire::EvidenceRef) -> Result<EvidenceRef, EvidenceReferenceError> {
    let Some(wire::evidence_ref::Target::File(file)) = value.target.as_ref() else {
        return Err(EvidenceReferenceError::Incomplete);
    };
    let generation = file
        .generation
        .as_ref()
        .ok_or(EvidenceReferenceError::Incomplete)?;
    let source = generation
        .source_revision
        .as_ref()
        .ok_or(EvidenceReferenceError::Incomplete)?;
    Ok(EvidenceRef::file(
        GenerationRef::new(
            domain::structure::SourceRevisionRef {
                case_id: source.case_id.clone(),
                source_id: source.source_id.clone(),
                revision: source.revision,
            },
            generation.generation.clone(),
        )?,
        FileEntryId(file.file_entry_id.clone()),
    )?)
}

pub fn to_proto(value: &EvidenceRef) -> Result<wire::EvidenceRef, EvidenceReferenceError> {
    if value.kind() != EvidenceKind::File {
        return Err(EvidenceReferenceError::NotFile);
    }
    let generation = value
        .generation()
        .ok_or(EvidenceReferenceError::Incomplete)?;
    let source = generation.source_revision();
    Ok(wire::EvidenceRef {
        target: Some(wire::evidence_ref::Target::File(wire::FileEvidenceRef {
            generation: Some(wire::GenerationRef {
                source_revision: Some(common::SourceRevisionRef {
                    case_id: source.case_id.clone(),
                    source_id: source.source_id.clone(),
                    revision: source.revision,
                }),
                generation: generation.generation().to_owned(),
            }),
            file_entry_id: value
                .local_id()
                .ok_or(EvidenceReferenceError::Incomplete)?
                .to_owned(),
        })),
    })
}

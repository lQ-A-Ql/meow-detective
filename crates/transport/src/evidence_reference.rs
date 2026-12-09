use domain::{
    evidence_lineage::{EvidenceKind, EvidenceRef, GenerationRef},
    ArtifactId, FileEntryId, TimelineEventId,
};
use thiserror::Error;

use crate::proto::meow::evidence::v1 as wire;

#[derive(Debug, Error)]
pub enum EvidenceReferenceDecodeError {
    #[error("evidence reference is incomplete")]
    Incomplete,
    #[error("evidence reference must identify a catalog file")]
    NotFile,
    #[error(transparent)]
    Identity(#[from] domain::evidence_lineage::EvidenceLineageError),
}

impl domain::error::ServiceErrorCategory for EvidenceReferenceDecodeError {
    fn category(&self) -> domain::error::ErrorCategory {
        domain::error::ErrorCategory::Validation
    }
}

#[derive(Debug, Error)]
pub enum EvidenceReferenceEncodeError {
    #[error("evidence reference is incomplete")]
    Incomplete,
    #[error("evidence reference kind is unsupported")]
    UnsupportedKind,
    #[error(transparent)]
    Identity(#[from] domain::evidence_lineage::EvidenceLineageError),
}

impl domain::error::ServiceErrorCategory for EvidenceReferenceEncodeError {
    fn category(&self) -> domain::error::ErrorCategory {
        domain::error::ErrorCategory::Internal
    }
}

pub fn from_proto(value: &wire::EvidenceRef) -> Result<EvidenceRef, EvidenceReferenceDecodeError> {
    use wire::evidence_ref::Target;
    let target = value
        .target
        .as_ref()
        .ok_or(EvidenceReferenceDecodeError::Incomplete)?;
    match target {
        Target::SourceRevision(source) => {
            return Ok(EvidenceRef::source_revision(revision(source))?)
        }
        Target::Observation(value) => {
            return Ok(EvidenceRef::observation(
                revision(
                    value
                        .source_revision
                        .as_ref()
                        .ok_or(EvidenceReferenceDecodeError::Incomplete)?,
                ),
                domain::structure::ObservationId(value.observation_id.clone()),
            )?)
        }
        Target::ObjectVersion(value) => {
            return Ok(EvidenceRef::object_version(
                value.case_id.clone(),
                domain::structure::ObjectVersionId(value.object_version_id.clone()),
            )?)
        }
        Target::Assertion(value) => {
            return Ok(EvidenceRef::assertion(
                domain::evidence_lineage::AssertionIdentity::new(
                    &value.case_id,
                    &value.logical_key,
                    &value.version_id,
                )?,
            )?)
        }
        Target::Receipt(value) => {
            return Ok(EvidenceRef::receipt(
                crate::receipt_reference::from_proto(value.clone())
                    .map_err(|_| EvidenceReferenceDecodeError::Incomplete)?,
            )?)
        }
        _ => {}
    }
    let (generation, local_id) = match target {
        Target::File(value) => (&value.generation, &value.file_entry_id),
        Target::Artifact(value) => (&value.generation, &value.artifact_id),
        Target::Timeline(value) => (&value.generation, &value.timeline_event_id),
        Target::StructureTarget(value) => (&value.generation, &value.target_id),
        Target::Finding(value) => (&value.generation, &value.finding_id),
        Target::Report(value) => (&value.generation, &value.report_id),
        _ => unreachable!(),
    };
    let generation = generation
        .as_ref()
        .ok_or(EvidenceReferenceDecodeError::Incomplete)?;
    let source = generation
        .source_revision
        .as_ref()
        .ok_or(EvidenceReferenceDecodeError::Incomplete)?;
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
        Target::StructureTarget(_) => EvidenceRef::target(generation, local_id)?,
        Target::Finding(_) => EvidenceRef::finding(generation, local_id)?,
        Target::Report(_) => EvidenceRef::report(generation, local_id)?,
        _ => unreachable!(),
    })
}

pub fn file_from_proto(
    value: &wire::EvidenceRef,
) -> Result<EvidenceRef, EvidenceReferenceDecodeError> {
    if !matches!(
        value.target.as_ref(),
        Some(wire::evidence_ref::Target::File(_))
    ) {
        return Err(EvidenceReferenceDecodeError::NotFile);
    }
    from_proto(value)
}

pub fn to_proto(value: &EvidenceRef) -> Result<wire::EvidenceRef, EvidenceReferenceEncodeError> {
    use wire::evidence_ref::Target;
    value.validate()?;
    if value.kind() == EvidenceKind::SourceRevision {
        return Ok(wire::EvidenceRef {
            target: Some(Target::SourceRevision(crate::binding::revision_to_proto(
                value
                    .source()
                    .ok_or(EvidenceReferenceEncodeError::Incomplete)?,
            ))),
        });
    }
    let special = match value.kind() {
        EvidenceKind::Observation => Some(Target::Observation(wire::ObservationRef {
            source_revision: Some(crate::binding::revision_to_proto(
                value
                    .source()
                    .ok_or(EvidenceReferenceEncodeError::Incomplete)?,
            )),
            observation_id: value
                .observation_id()
                .ok_or(EvidenceReferenceEncodeError::Incomplete)?
                .0
                .clone(),
        })),
        EvidenceKind::ObjectVersion => Some(Target::ObjectVersion(wire::ObjectVersionRef {
            case_id: value.case_id().into(),
            object_version_id: value
                .object_version_id()
                .ok_or(EvidenceReferenceEncodeError::Incomplete)?
                .0
                .clone(),
        })),
        EvidenceKind::Assertion => {
            let identity = value
                .assertion_identity()
                .ok_or(EvidenceReferenceEncodeError::Incomplete)?;
            Some(Target::Assertion(wire::AssertionRef {
                case_id: identity.case_id().into(),
                logical_key: identity.logical_key().into(),
                version_id: identity.version_id().into(),
            }))
        }
        EvidenceKind::Receipt => Some(Target::Receipt(crate::receipt_reference::to_proto(
            value
                .receipt_ref()
                .ok_or(EvidenceReferenceEncodeError::Incomplete)?,
        ))),
        _ => None,
    };
    if let Some(target) = special {
        return Ok(wire::EvidenceRef {
            target: Some(target),
        });
    }
    let generation = value
        .generation()
        .ok_or(EvidenceReferenceEncodeError::Incomplete)?;
    let generation = Some(wire::GenerationRef {
        source_revision: Some(crate::binding::revision_to_proto(
            generation.source_revision(),
        )),
        generation: generation.generation().to_owned(),
    });
    let local_id = value
        .local_id()
        .ok_or(EvidenceReferenceEncodeError::Incomplete)?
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
        EvidenceKind::Target => Target::StructureTarget(wire::StructureTargetRef {
            generation,
            target_id: local_id,
        }),
        EvidenceKind::Finding => Target::Finding(wire::FindingRef {
            generation,
            finding_id: local_id,
        }),
        EvidenceKind::Report => Target::Report(wire::ReportRef {
            generation,
            report_id: local_id,
        }),
        _ => return Err(EvidenceReferenceEncodeError::UnsupportedKind),
    };
    Ok(wire::EvidenceRef {
        target: Some(target),
    })
}

fn revision(
    value: &crate::proto::meow::common::v1::SourceRevisionRef,
) -> domain::structure::SourceRevisionRef {
    domain::structure::SourceRevisionRef {
        case_id: value.case_id.clone(),
        source_id: value.source_id.clone(),
        revision: value.revision,
    }
}

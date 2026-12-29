use serde::{Deserialize, Deserializer, Serialize};

use crate::structure::{canonical_identity, ObjectVersionId, ObservationId, SourceRevisionRef};
use crate::{ArtifactId, FileEntryId, TimelineEventId};

use super::{validation, AssertionIdentity, EvidenceLineageError, GenerationRef, ReceiptRef};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceKind {
    SourceRevision,
    Observation,
    ObjectVersion,
    File,
    Artifact,
    Timeline,
    Finding,
    Report,
    Receipt,
    Assertion,
    Target,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct EvidenceRef(EvidenceRefRecord, #[serde(skip)] String);

impl EvidenceRef {
    pub fn source_revision(
        source_revision: SourceRevisionRef,
    ) -> Result<Self, EvidenceLineageError> {
        Self::checked(EvidenceRefRecord::SourceRevision { source_revision })
    }

    pub fn observation(
        source_revision: SourceRevisionRef,
        observation_id: ObservationId,
    ) -> Result<Self, EvidenceLineageError> {
        Self::checked(EvidenceRefRecord::Observation {
            source_revision,
            observation_id,
        })
    }

    pub fn object_version(
        case_id: impl Into<String>,
        object_version_id: ObjectVersionId,
    ) -> Result<Self, EvidenceLineageError> {
        Self::checked(EvidenceRefRecord::ObjectVersion {
            case_id: case_id.into(),
            object_version_id,
        })
    }

    pub fn file(
        generation: GenerationRef,
        file_entry_id: FileEntryId,
    ) -> Result<Self, EvidenceLineageError> {
        Self::checked(EvidenceRefRecord::File {
            generation,
            file_entry_id,
        })
    }

    pub fn artifact(
        generation: GenerationRef,
        artifact_id: ArtifactId,
    ) -> Result<Self, EvidenceLineageError> {
        Self::checked(EvidenceRefRecord::Artifact {
            generation,
            artifact_id,
        })
    }

    pub fn timeline(
        generation: GenerationRef,
        timeline_event_id: TimelineEventId,
    ) -> Result<Self, EvidenceLineageError> {
        Self::checked(EvidenceRefRecord::Timeline {
            generation,
            timeline_event_id,
        })
    }

    pub fn finding(
        generation: GenerationRef,
        finding_id: impl Into<String>,
    ) -> Result<Self, EvidenceLineageError> {
        Self::checked(EvidenceRefRecord::Finding {
            generation,
            finding_id: finding_id.into(),
        })
    }

    pub fn report(
        generation: GenerationRef,
        report_id: impl Into<String>,
    ) -> Result<Self, EvidenceLineageError> {
        Self::checked(EvidenceRefRecord::Report {
            generation,
            report_id: report_id.into(),
        })
    }

    pub fn receipt(receipt: ReceiptRef) -> Result<Self, EvidenceLineageError> {
        Self::checked(EvidenceRefRecord::Receipt { receipt })
    }

    pub fn assertion(identity: AssertionIdentity) -> Result<Self, EvidenceLineageError> {
        Self::checked(EvidenceRefRecord::Assertion { identity })
    }

    pub fn target(
        generation: GenerationRef,
        target_id: impl Into<String>,
    ) -> Result<Self, EvidenceLineageError> {
        Self::checked(EvidenceRefRecord::Target {
            generation,
            target_id: target_id.into(),
        })
    }

    pub fn kind(&self) -> EvidenceKind {
        match &self.0 {
            EvidenceRefRecord::SourceRevision { .. } => EvidenceKind::SourceRevision,
            EvidenceRefRecord::Observation { .. } => EvidenceKind::Observation,
            EvidenceRefRecord::ObjectVersion { .. } => EvidenceKind::ObjectVersion,
            EvidenceRefRecord::File { .. } => EvidenceKind::File,
            EvidenceRefRecord::Artifact { .. } => EvidenceKind::Artifact,
            EvidenceRefRecord::Timeline { .. } => EvidenceKind::Timeline,
            EvidenceRefRecord::Finding { .. } => EvidenceKind::Finding,
            EvidenceRefRecord::Report { .. } => EvidenceKind::Report,
            EvidenceRefRecord::Receipt { .. } => EvidenceKind::Receipt,
            EvidenceRefRecord::Assertion { .. } => EvidenceKind::Assertion,
            EvidenceRefRecord::Target { .. } => EvidenceKind::Target,
        }
    }

    pub fn case_id(&self) -> &str {
        match &self.0 {
            EvidenceRefRecord::SourceRevision { source_revision }
            | EvidenceRefRecord::Observation {
                source_revision, ..
            } => &source_revision.case_id,
            EvidenceRefRecord::ObjectVersion { case_id, .. } => case_id,
            EvidenceRefRecord::File { generation, .. }
            | EvidenceRefRecord::Artifact { generation, .. }
            | EvidenceRefRecord::Timeline { generation, .. }
            | EvidenceRefRecord::Finding { generation, .. }
            | EvidenceRefRecord::Report { generation, .. }
            | EvidenceRefRecord::Target { generation, .. } => generation.case_id(),
            EvidenceRefRecord::Receipt { receipt } => receipt.generation().case_id(),
            EvidenceRefRecord::Assertion { identity } => identity.case_id(),
        }
    }

    pub fn generation(&self) -> Option<&GenerationRef> {
        match &self.0 {
            EvidenceRefRecord::File { generation, .. }
            | EvidenceRefRecord::Artifact { generation, .. }
            | EvidenceRefRecord::Timeline { generation, .. }
            | EvidenceRefRecord::Finding { generation, .. }
            | EvidenceRefRecord::Report { generation, .. }
            | EvidenceRefRecord::Target { generation, .. } => Some(generation),
            EvidenceRefRecord::Receipt { receipt } => Some(receipt.generation()),
            _ => None,
        }
    }

    pub fn source(&self) -> Option<&SourceRevisionRef> {
        match &self.0 {
            EvidenceRefRecord::SourceRevision { source_revision }
            | EvidenceRefRecord::Observation {
                source_revision, ..
            } => Some(source_revision),
            _ => self.generation().map(GenerationRef::source_revision),
        }
    }

    pub fn object_version_id(&self) -> Option<&ObjectVersionId> {
        match &self.0 {
            EvidenceRefRecord::ObjectVersion {
                object_version_id, ..
            } => Some(object_version_id),
            _ => None,
        }
    }

    pub fn observation_id(&self) -> Option<&ObservationId> {
        match &self.0 {
            EvidenceRefRecord::Observation { observation_id, .. } => Some(observation_id),
            _ => None,
        }
    }

    pub fn assertion_identity(&self) -> Option<&AssertionIdentity> {
        match &self.0 {
            EvidenceRefRecord::Assertion { identity } => Some(identity),
            _ => None,
        }
    }

    pub fn local_id(&self) -> Option<&str> {
        match &self.0 {
            EvidenceRefRecord::File { file_entry_id, .. } => Some(&file_entry_id.0),
            EvidenceRefRecord::Artifact { artifact_id, .. } => Some(&artifact_id.0),
            EvidenceRefRecord::Timeline {
                timeline_event_id, ..
            } => Some(&timeline_event_id.0),
            EvidenceRefRecord::Finding { finding_id, .. } => Some(finding_id),
            EvidenceRefRecord::Report { report_id, .. } => Some(report_id),
            EvidenceRefRecord::Target { target_id, .. } => Some(target_id),
            _ => None,
        }
    }

    pub fn receipt_ref(&self) -> Option<&ReceiptRef> {
        match &self.0 {
            EvidenceRefRecord::Receipt { receipt } => Some(receipt),
            _ => None,
        }
    }

    pub fn canonical_id(&self) -> Result<String, EvidenceLineageError> {
        Ok(self.1.clone())
    }

    pub fn canonical_id_str(&self) -> &str {
        &self.1
    }

    pub fn validate(&self) -> Result<(), EvidenceLineageError> {
        validation::text(self.case_id(), "case_id")?;
        if let Some(source) = self.source() {
            validation::revision(source)?;
        }
        if let Some(generation) = self.generation() {
            generation.validate()?;
        }
        if let Some(id) = self.local_id() {
            validation::text(id, "local_id")?;
        }
        match &self.0 {
            EvidenceRefRecord::Observation { observation_id, .. } => {
                validation::text(&observation_id.0, "observation_id")
            }
            EvidenceRefRecord::ObjectVersion {
                object_version_id, ..
            } => validation::text(&object_version_id.0, "object_version_id"),
            EvidenceRefRecord::Receipt { receipt } => receipt.validate(),
            EvidenceRefRecord::Assertion { identity } => identity.validate(),
            _ => Ok(()),
        }
    }

    pub(super) fn validate_semantic(&self) -> Result<(), EvidenceLineageError> {
        self.validate()?;
        if self.kind() == EvidenceKind::Receipt {
            return Err(EvidenceLineageError::ExecutionSpecificFact);
        }
        Ok(())
    }

    fn checked(record: EvidenceRefRecord) -> Result<Self, EvidenceLineageError> {
        let mut value = Self(record, String::new());
        value.validate()?;
        value.1 = canonical_identity("evidence-ref-v1", &value.0)?;
        Ok(value)
    }
}

impl<'de> Deserialize<'de> for EvidenceRef {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::checked(EvidenceRefRecord::deserialize(deserializer)?)
            .map_err(serde::de::Error::custom)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum EvidenceRefRecord {
    SourceRevision {
        #[serde(deserialize_with = "validation::deserialize_revision")]
        source_revision: SourceRevisionRef,
    },
    Observation {
        #[serde(deserialize_with = "validation::deserialize_revision")]
        source_revision: SourceRevisionRef,
        observation_id: ObservationId,
    },
    ObjectVersion {
        case_id: String,
        object_version_id: ObjectVersionId,
    },
    File {
        generation: GenerationRef,
        file_entry_id: FileEntryId,
    },
    Artifact {
        generation: GenerationRef,
        artifact_id: ArtifactId,
    },
    Timeline {
        generation: GenerationRef,
        timeline_event_id: TimelineEventId,
    },
    Finding {
        generation: GenerationRef,
        finding_id: String,
    },
    Report {
        generation: GenerationRef,
        report_id: String,
    },
    Receipt {
        receipt: ReceiptRef,
    },
    Assertion {
        identity: AssertionIdentity,
    },
    Target {
        generation: GenerationRef,
        target_id: String,
    },
}

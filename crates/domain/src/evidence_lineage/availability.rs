use serde::{Deserialize, Deserializer, Serialize};

use super::{validation, EvidenceLineageError, EvidenceRef};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnavailableReason {
    SourceDeleted,
    RevisionChanged,
    GenerationUnavailable,
    ReceiptMissing,
    ReceiptMismatch,
    VersionConflict,
    LegacyUnlinked,
    RequiredInputUnavailable,
    NotCaptured,
    ParserChanged,
    PolicyChanged,
    NativeVersionChanged,
}

pub enum AvailabilityCheck<'a> {
    Assertion(&'a super::AssertionDefinition),
    ObjectVersion(
        &'a crate::structure::StorageObjectVersion,
        &'a crate::structure::SourceRevisionContent,
    ),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", try_from = "GapRecord")]
pub struct AvailabilityGap {
    subject: EvidenceRef,
    reason: UnavailableReason,
}

impl AvailabilityGap {
    pub fn new(
        subject: EvidenceRef,
        reason: UnavailableReason,
    ) -> Result<Self, EvidenceLineageError> {
        subject.validate()?;
        Ok(Self { subject, reason })
    }

    pub fn subject(&self) -> &EvidenceRef {
        &self.subject
    }

    pub fn reason(&self) -> UnavailableReason {
        self.reason
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct EvidenceAvailability(AvailabilityRecord);

impl EvidenceAvailability {
    pub fn available() -> Self {
        Self(AvailabilityRecord::Available {})
    }

    pub fn unavailable(gaps: Vec<AvailabilityGap>) -> Result<Self, EvidenceLineageError> {
        if gaps.is_empty() {
            return Err(EvidenceLineageError::MissingAvailabilityGap);
        }
        validation::bounded(gaps.len(), validation::MAX_FACT_INPUTS, "availability_gaps")?;
        let case_id = gaps[0].subject.case_id();
        for gap in &gaps {
            validation::same_case(case_id, gap.subject.case_id())?;
        }
        Ok(Self(AvailabilityRecord::Unavailable {
            gaps: validation::canonical_set(
                gaps,
                validation::MAX_FACT_INPUTS,
                "availability_gaps",
            )?,
        }))
    }

    pub fn is_available(&self) -> bool {
        matches!(self.0, AvailabilityRecord::Available {})
    }

    pub fn gaps(&self) -> &[AvailabilityGap] {
        match &self.0 {
            AvailabilityRecord::Available {} => &[],
            AvailabilityRecord::Unavailable { gaps } => gaps,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct GapRecord {
    subject: EvidenceRef,
    reason: UnavailableReason,
}

impl TryFrom<GapRecord> for AvailabilityGap {
    type Error = EvidenceLineageError;

    fn try_from(record: GapRecord) -> Result<Self, Self::Error> {
        Self::new(record.subject, record.reason)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
enum AvailabilityRecord {
    Available {},
    Unavailable { gaps: Vec<AvailabilityGap> },
}

impl<'de> Deserialize<'de> for EvidenceAvailability {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match AvailabilityRecord::deserialize(deserializer)? {
            AvailabilityRecord::Available {} => Ok(Self::available()),
            AvailabilityRecord::Unavailable { gaps } => {
                Self::unavailable(gaps).map_err(serde::de::Error::custom)
            }
        }
    }
}

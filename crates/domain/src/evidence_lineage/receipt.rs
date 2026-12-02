use serde::{Deserialize, Serialize};

use crate::structure::{SnapshotAnalysisReceipt, VerificationReceipt};

use super::{validation, EvidenceLineageError, GenerationRef};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReceiptKind {
    ReadVerification,
    SnapshotAnalysis,
    SourcePublication,
    ObservationPublication,
}

/// Identifies an existing receipt. Resolving it and admitting its claims remain
/// publication/query responsibilities.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", try_from = "ReceiptRecord")]
pub struct ReceiptRef {
    kind: ReceiptKind,
    generation: GenerationRef,
    id: String,
}

impl ReceiptRef {
    pub fn new(
        kind: ReceiptKind,
        generation: GenerationRef,
        id: impl Into<String>,
    ) -> Result<Self, EvidenceLineageError> {
        let value = Self {
            kind,
            generation,
            id: id.into(),
        };
        value.validate()?;
        Ok(value)
    }

    pub fn from_verification(receipt: &VerificationReceipt) -> Result<Self, EvidenceLineageError> {
        Self::new(
            ReceiptKind::ReadVerification,
            GenerationRef::new(
                receipt.source_revision.clone(),
                receipt.generation_identity.clone(),
            )?,
            receipt.id.clone(),
        )
    }

    pub fn from_snapshot(receipt: &SnapshotAnalysisReceipt) -> Result<Self, EvidenceLineageError> {
        receipt.validate()?;
        Self::new(
            ReceiptKind::SnapshotAnalysis,
            GenerationRef::new(
                receipt.source_revision.clone(),
                receipt.generation_identity.clone(),
            )?,
            receipt.id.clone(),
        )
    }

    pub fn kind(&self) -> ReceiptKind {
        self.kind
    }

    pub fn generation(&self) -> &GenerationRef {
        &self.generation
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn validate(&self) -> Result<(), EvidenceLineageError> {
        self.generation.validate()?;
        validation::text(&self.id, "receipt_id")
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ReceiptRecord {
    kind: ReceiptKind,
    generation: GenerationRef,
    id: String,
}

impl TryFrom<ReceiptRecord> for ReceiptRef {
    type Error = EvidenceLineageError;

    fn try_from(value: ReceiptRecord) -> Result<Self, Self::Error> {
        Self::new(value.kind, value.generation, value.id)
    }
}

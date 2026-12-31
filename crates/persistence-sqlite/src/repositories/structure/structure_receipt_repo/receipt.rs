use domain::structure::{
    SnapshotAnalysisReceipt, SourceRevisionRef, StructureAttemptRef, VerificationReceipt,
};
use serde::{Deserialize, Serialize};

use super::{StructureReceiptError, StructureReceiptResult, MAX_STRUCTURE_RECEIPT_BYTES};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "receipt",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum StoredStructureReceipt {
    Range(VerificationReceipt),
    Snapshot(SnapshotAnalysisReceipt),
}

impl StoredStructureReceipt {
    pub fn validate(&self) -> StructureReceiptResult<()> {
        match self {
            Self::Range(receipt) => receipt
                .validate()
                .map_err(|error| StructureReceiptError::InvalidReceipt(error.to_string())),
            Self::Snapshot(receipt) => receipt
                .validate()
                .map_err(|error| StructureReceiptError::InvalidReceipt(error.to_string())),
        }
    }

    pub fn id(&self) -> &str {
        match self {
            Self::Range(receipt) => &receipt.id,
            Self::Snapshot(receipt) => &receipt.id,
        }
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Self::Range(_) => "range",
            Self::Snapshot(_) => "snapshot",
        }
    }

    pub fn source_revision(&self) -> &SourceRevisionRef {
        match self {
            Self::Range(receipt) => &receipt.source_revision,
            Self::Snapshot(receipt) => &receipt.source_revision,
        }
    }

    pub fn dependency_revisions(&self) -> &[SourceRevisionRef] {
        match self {
            Self::Range(receipt) => &receipt.dependency_revisions,
            Self::Snapshot(receipt) => &receipt.dependency_revisions,
        }
    }

    pub fn attempt(&self) -> &StructureAttemptRef {
        match self {
            Self::Range(receipt) => &receipt.attempt,
            Self::Snapshot(receipt) => &receipt.attempt,
        }
    }

    pub(super) fn encode(&self) -> StructureReceiptResult<String> {
        self.validate()?;
        let json = serde_json::to_string(self)
            .map_err(|_| StructureReceiptError::Invalid("receipt serialization"))?;
        if json.len() > MAX_STRUCTURE_RECEIPT_BYTES {
            return Err(StructureReceiptError::Limit("receipt bytes"));
        }
        Ok(json)
    }

    pub(super) fn decode(json: &str) -> StructureReceiptResult<Self> {
        if json.len() > MAX_STRUCTURE_RECEIPT_BYTES {
            return Err(StructureReceiptError::Invalid("stored receipt bound"));
        }
        serde_json::from_str(json)
            .map_err(|_| StructureReceiptError::Invalid("stored receipt JSON"))
    }
}

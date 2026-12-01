use serde::{Deserialize, Serialize};

use crate::structure::TargetCoverage;

use super::{EvidenceLineageError, EvidenceScope, EvidenceScopeKind, ReceiptKind, ReceiptRef};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerificationKind {
    ContentDigest,
    NativeChecksum,
    RangeCoverage,
    NamespaceCoverage,
    KeyCoverage,
    EventCoverage,
    RuntimeCoverage,
    MetadataAnalysis,
    NativeConsistency,
    SemanticRelation,
    LedgerConsistency,
}

/// A scoped claim attributed to a receipt, with no automatic confidence change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", try_from = "ClaimRecord")]
pub struct VerificationClaim {
    receipt: ReceiptRef,
    kind: VerificationKind,
    scope: EvidenceScope,
    #[serde(skip_serializing_if = "Option::is_none")]
    coverage: Option<TargetCoverage>,
}

impl VerificationClaim {
    pub fn new(
        receipt: ReceiptRef,
        kind: VerificationKind,
        scope: EvidenceScope,
        coverage: Option<TargetCoverage>,
    ) -> Result<Self, EvidenceLineageError> {
        let value = Self {
            receipt,
            kind,
            scope,
            coverage,
        };
        value.validate()?;
        Ok(value)
    }

    pub fn receipt(&self) -> &ReceiptRef {
        &self.receipt
    }

    pub fn kind(&self) -> VerificationKind {
        self.kind
    }

    pub fn scope(&self) -> &EvidenceScope {
        &self.scope
    }

    pub fn coverage(&self) -> Option<&TargetCoverage> {
        self.coverage.as_ref()
    }

    pub fn validate(&self) -> Result<(), EvidenceLineageError> {
        self.receipt.validate()?;
        self.scope.validate()?;
        if self.receipt.kind() == ReceiptKind::ReadVerification
            && !matches!(
                self.kind,
                VerificationKind::ContentDigest
                    | VerificationKind::NativeChecksum
                    | VerificationKind::RangeCoverage
            )
        {
            return Err(EvidenceLineageError::VerificationScopeMismatch);
        }
        let expected = match self.kind {
            VerificationKind::ContentDigest
            | VerificationKind::NativeChecksum
            | VerificationKind::RangeCoverage => {
                if self.receipt.kind() != ReceiptKind::ReadVerification {
                    return Err(EvidenceLineageError::VerificationScopeMismatch);
                }
                Some(EvidenceScopeKind::Bytes)
            }
            VerificationKind::NamespaceCoverage => Some(EvidenceScopeKind::Namespace),
            VerificationKind::KeyCoverage => Some(EvidenceScopeKind::Keys),
            VerificationKind::EventCoverage => Some(EvidenceScopeKind::Events),
            VerificationKind::RuntimeCoverage => Some(EvidenceScopeKind::Runtime),
            VerificationKind::SemanticRelation => Some(EvidenceScopeKind::Relation),
            VerificationKind::MetadataAnalysis => {
                if self.receipt.kind() != ReceiptKind::SnapshotAnalysis {
                    return Err(EvidenceLineageError::VerificationScopeMismatch);
                }
                None
            }
            VerificationKind::NativeConsistency | VerificationKind::LedgerConsistency => None,
        };
        if expected.is_some_and(|expected| expected != self.scope.kind()) {
            return Err(EvidenceLineageError::VerificationScopeMismatch);
        }
        self.validate_coverage()
    }

    fn validate_coverage(&self) -> Result<(), EvidenceLineageError> {
        let coverage_required = matches!(
            self.kind,
            VerificationKind::RangeCoverage
                | VerificationKind::NamespaceCoverage
                | VerificationKind::KeyCoverage
                | VerificationKind::EventCoverage
                | VerificationKind::RuntimeCoverage
        );
        let Some(coverage) = &self.coverage else {
            return if coverage_required {
                Err(EvidenceLineageError::VerificationScopeMismatch)
            } else {
                Ok(())
            };
        };
        if EvidenceScope::for_coverage(coverage)? != self.scope {
            return Err(EvidenceLineageError::VerificationScopeMismatch);
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ClaimRecord {
    receipt: ReceiptRef,
    kind: VerificationKind,
    scope: EvidenceScope,
    coverage: Option<TargetCoverage>,
}

impl TryFrom<ClaimRecord> for VerificationClaim {
    type Error = EvidenceLineageError;

    fn try_from(record: ClaimRecord) -> Result<Self, Self::Error> {
        Self::new(record.receipt, record.kind, record.scope, record.coverage)
    }
}

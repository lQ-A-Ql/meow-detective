use domain::evidence_lineage::{EvidenceScope, ReceiptRef, VerificationKind};
use domain::structure::{RunOwner, StructureResourcePolicy, TargetCoverage};
use persistence_source::analysis_results::{AnalysisResultRef, AnalysisResultScope};
use serde::{Deserialize, Serialize};

use super::{LineagePublicationError, LineagePublicationResult};

pub use persistence_sqlite::repositories::evidence_lineage_repo::SealedLineageCursor as LineagePageCursor;
pub(super) use persistence_sqlite::repositories::evidence_lineage_repo::{
    ExecutionBinding, SealedLineageFact as PreparedFact,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LineageBinding {
    pub owner: RunOwner,
    pub work_key: String,
    pub definition_sha256: String,
    pub receipt: ReceiptRef,
    pub parser_id: String,
    pub parser_version: String,
    pub policy_version: String,
}

impl LineageBinding {
    pub(super) fn execution_binding(&self) -> ExecutionBinding {
        ExecutionBinding::new(
            self.owner.clone(),
            self.work_key.clone(),
            self.definition_sha256.clone(),
            self.receipt.clone(),
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LineageManifest {
    pub binding: LineageBinding,
    pub page_count: u64,
    pub fact_count: u64,
    pub last_page: Option<LineagePageCursor>,
    pub page_rows: u32,
    pub page_bytes: u64,
    pub origin: LineageOrigin,
    pub verification: LineageVerification,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LineageVerification {
    pub kind: VerificationKind,
    pub scope: EvidenceScope,
    pub coverage: Option<TargetCoverage>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum LineageOrigin {
    Range {
        scope: AnalysisResultScope,
    },
    Snapshot {
        reference: AnalysisResultRef,
        scope: AnalysisResultScope,
        native_kind: Option<String>,
        analysis_profile: Option<String>,
    },
}

impl LineageOrigin {
    pub(super) fn scope(&self) -> AnalysisResultScope {
        match self {
            Self::Range { scope } | Self::Snapshot { scope, .. } => *scope,
        }
    }
}

impl LineageManifest {
    pub(super) fn require_policy(
        &self,
        policy: &StructureResourcePolicy,
    ) -> LineagePublicationResult<()> {
        if self.page_rows != policy.page_rows
            || self.page_bytes != policy.page_bytes
            || self.page_count == 0
            || self.fact_count < self.page_count
            || self
                .last_page
                .as_ref()
                .is_none_or(|last| last.index.checked_add(1) != Some(self.page_count))
        {
            return Err(LineagePublicationError::Binding);
        }
        Ok(())
    }
}

use serde::{Deserialize, Serialize};

use super::{
    CarvingSummary, ContentIndexSummary, EvidenceDigest, NestedMaterialized, RegistrySearchPage,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "result",
    rename_all = "camelCase",
    deny_unknown_fields
)]
pub enum EvidenceTaskResult {
    CarvePng(CarvingSummary),
    CarveZip(CarvingSummary),
    Digest(EvidenceDigest),
    NestedImport(NestedMaterialized),
    ContentIndex(ContentIndexSummary),
    RegistrySearch(RegistrySearchPage),
}

impl EvidenceTaskResult {
    pub fn kind(&self) -> super::EvidenceTaskKind {
        match self {
            Self::CarvePng(_) => super::EvidenceTaskKind::CarvePng,
            Self::CarveZip(_) => super::EvidenceTaskKind::CarveZip,
            Self::Digest(_) => super::EvidenceTaskKind::Digest,
            Self::NestedImport(_) => super::EvidenceTaskKind::NestedImport,
            Self::ContentIndex(_) => super::EvidenceTaskKind::ContentIndex,
            Self::RegistrySearch(_) => super::EvidenceTaskKind::RegistrySearch,
        }
    }

    pub fn processed(&self) -> u64 {
        match self {
            Self::CarvePng(summary) | Self::CarveZip(summary) => summary.scanned_bytes,
            Self::Digest(digest) => digest.byte_length,
            Self::NestedImport(nested) => nested.lineage.length,
            Self::ContentIndex(index) => index.expected,
            Self::RegistrySearch(page) => {
                u64::from(page.scanned_keys) + u64::from(page.scanned_values)
            }
        }
    }
}

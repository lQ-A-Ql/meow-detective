use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalysisRecordIdentityDto {
    pub evidence_ref: crate::evidence_lineage::EvidenceRef,
    pub origin: crate::query_page::ResultOrigin,
}

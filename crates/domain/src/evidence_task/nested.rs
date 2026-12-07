use crate::evidence_lineage::EvidenceRef;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NestedImportRequest {
    pub file_ref: EvidenceRef,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NestedLineage {
    pub parent_file_ref: EvidenceRef,
    pub nested_file_path: String,
    pub derived_data_source_id: Option<String>,
    pub offset: u64,
    pub length: u64,
    pub probe_kind: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NestedMaterialized {
    pub lineage: NestedLineage,
    pub derived_data_source_id: String,
    pub import_state: String,
    pub import_job_id: Option<String>,
}

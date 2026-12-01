use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InfrastructureGraphNodeDto {
    pub id: String,
    pub domain: String,
    pub kind: String,
    pub name: String,
    pub status: String,
    pub confidence: String,
    pub provenance_json: String,
    pub source_ids: Vec<String>,
    pub evidence: Vec<InfrastructureEvidenceDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InfrastructureGraphEdgeDto {
    pub source_id: String,
    pub target_id: String,
    pub relation_kind: String,
    pub confidence: String,
    pub provenance_json: String,
    pub evidence: Vec<InfrastructureEvidenceDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InfrastructureEvidenceDto {
    pub data_source_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_number: Option<u64>,
    pub parser: String,
    pub assertion_kind: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InfrastructureGraphDto {
    pub nodes: Vec<InfrastructureGraphNodeDto>,
    pub edges: Vec<InfrastructureGraphEdgeDto>,
    pub network_facts: Vec<InfrastructureNetworkFactDto>,
    pub network_diagnostics: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InfrastructureNetworkFactDto {
    pub id: String,
    pub data_source_id: String,
    pub environment_object_id: String,
    pub file_id: String,
    pub source_path: String,
    pub line_number: u64,
    pub fact_kind: String,
    pub subject: String,
    pub value: String,
    pub assertion_kind: String,
    pub confidence: String,
    pub parser: String,
}

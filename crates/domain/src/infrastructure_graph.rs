use crate::evidence_lineage::EvidenceRef;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InfrastructureGraphNode {
    pub id: String,
    pub domain: String,
    pub kind: String,
    pub name: String,
    pub status: String,
    pub confidence: String,
    pub provenance_json: String,
    pub source_ids: Vec<String>,
    pub evidence: Vec<InfrastructureEvidence>,
    pub version: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InfrastructureGraphEdge {
    pub source_id: String,
    pub target_id: String,
    pub relation_kind: String,
    pub confidence: String,
    pub provenance_json: String,
    pub evidence: Vec<InfrastructureEvidence>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InfrastructureEvidence {
    pub data_source_id: String,
    pub evidence_ref: Option<EvidenceRef>,
    pub source_path: Option<String>,
    pub line_number: Option<u64>,
    pub parser: String,
    pub assertion_kind: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InfrastructureGraph {
    pub nodes: Vec<InfrastructureGraphNode>,
    pub edges: Vec<InfrastructureGraphEdge>,
    pub network_facts: Vec<InfrastructureNetworkFact>,
    pub network_diagnostics: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InfrastructureNetworkFact {
    pub id: String,
    pub data_source_id: String,
    pub environment_object_id: String,
    pub evidence_ref: EvidenceRef,
    pub source_path: String,
    pub line_number: u64,
    pub fact_kind: String,
    pub subject: String,
    pub value: String,
    pub assertion_kind: String,
    pub confidence: String,
    pub parser: String,
}

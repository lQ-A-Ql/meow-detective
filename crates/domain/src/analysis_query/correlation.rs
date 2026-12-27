use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum VerificationGuaranteeLevelDto {
    Guaranteed,
    BestEffort,
    Experimental,
    NotGuaranteed,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum CorrelationCoverageStatusDto {
    Covered,
    Review,
    Missing,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CorrelationFamilyCoverageDto {
    pub family: String,
    pub display_name: String,
    pub status: CorrelationCoverageStatusDto,
    pub lead_count: u32,
    pub high_confidence_lead_count: u32,
    pub review_lead_count: u32,
    pub cluster_count: u32,
    pub sample_signals: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
pub enum CorrelationConfidence {
    Direct,
    Strong,
    Weak,
    Heuristic,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
pub enum CorrelationNodeKind {
    File,
    Artifact,
    TimelineEvent,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
pub enum CorrelationEdgeKind {
    SourceReference,
    SharedSourceObject,
    TemporalContext,
    PathMatch,
    NameMatch,
    RecoveredOriginalPath,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CorrelationJumpTarget {
    pub route: String,
    pub target_id: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub evidence_ref: Option<crate::evidence_lineage::EvidenceRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CorrelationProvenance {
    pub source_kind: String,
    pub source_record_id: String,
    pub source_label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub producer: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub producer_version: Option<String>,
    pub guarantee_level: VerificationGuaranteeLevelDto,
    pub warning_summary: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CorrelationNode {
    pub id: String,
    pub kind: CorrelationNodeKind,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_object_id: Option<String>,
    pub related_count: u32,
    pub badges: Vec<String>,
    pub jumps: Vec<CorrelationJumpTarget>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CorrelationEdge {
    pub id: String,
    pub kind: CorrelationEdgeKind,
    pub from_node_id: String,
    pub to_node_id: String,
    pub summary: String,
    pub confidence: CorrelationConfidence,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CorrelationCluster {
    pub id: String,
    pub title: String,
    pub summary: String,
    pub confidence: CorrelationConfidence,
    pub families: Vec<String>,
    pub primary_file_id: String,
    pub artifact_count: u32,
    pub timeline_count: u32,
    pub node_ids: Vec<String>,
    pub edge_ids: Vec<String>,
    pub provenance: Vec<CorrelationProvenance>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CorrelationLead {
    pub id: String,
    pub title: String,
    pub summary: String,
    pub confidence: CorrelationConfidence,
    pub families: Vec<String>,
    pub primary_file_id: String,
    pub supporting_node_ids: Vec<String>,
    pub match_signals: Vec<String>,
    pub jumps: Vec<CorrelationJumpTarget>,
    pub provenance: Vec<CorrelationProvenance>,
    pub caveats: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CorrelationSnapshot {
    pub generated_at: String,
    pub node_count: u32,
    pub edge_count: u32,
    pub cluster_count: u32,
    pub lead_count: u32,
    pub family_coverage: Vec<CorrelationFamilyCoverageDto>,
    pub nodes: Vec<CorrelationNode>,
    pub edges: Vec<CorrelationEdge>,
    pub clusters: Vec<CorrelationCluster>,
    pub leads: Vec<CorrelationLead>,
}

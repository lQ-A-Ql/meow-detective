use std::collections::BTreeMap;

#[derive(Debug, Clone)]
pub struct ArtifactRow {
    pub id: String,
    pub artifact_type: String,
    pub title: String,
    pub summary: String,
    pub source_object_id: Option<String>,
    pub extractor_id: Option<String>,
    pub extractor_version: Option<String>,
    pub confidence: Option<f32>,
    pub source_attribution: Option<String>,
    pub created_at: String,
    pub attrs: BTreeMap<String, serde_json::Value>,
    pub evidence_ref: Option<crate::evidence_lineage::EvidenceRef>,
    pub origin: Option<crate::query_page::ResultOrigin>,
    pub source_ref: Option<crate::evidence_lineage::EvidenceRef>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct FamilyCount {
    pub family: String,
    pub count: u64,
}

#[derive(Debug, Clone)]
pub struct ArtifactQuery {
    pub family: Option<String>,
    pub offset: u64,
    pub limit: u32,
    pub cursor: Option<String>,
}

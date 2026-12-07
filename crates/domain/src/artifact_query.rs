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
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct FamilyCount {
    pub family: String,
    pub count: u64,
}

use crate::evidence_lineage::EvidenceRef;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RegistrySearchRequest {
    pub file_ref: EvidenceRef,
    pub session_id: String,
    pub query: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RegistryOverlaySource {
    Base,
    Recovered,
    Merged,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RegistrySearchHit {
    pub kind: String,
    pub path: String,
    pub name: String,
    pub cell_offset: u32,
    pub matched_field: String,
    pub preview: String,
    pub key_cell_offset: u32,
    pub value_index: Option<u32>,
    pub data_offset: Option<u64>,
    pub overlay_source: RegistryOverlaySource,
    pub data_overlay_source: RegistryOverlaySource,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RegistrySearchPage {
    pub hits: Vec<RegistrySearchHit>,
    pub scanned_keys: u32,
    pub scanned_values: u32,
    pub skipped_count: u32,
    pub truncated: bool,
    pub total_matches: u64,
    pub complete: bool,
}

use crate::structure::SourceRevisionRef;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CarvingRequest {
    pub source_revision: SourceRevisionRef,
    pub offset: Option<u64>,
    pub length: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CarvedArtifact {
    pub artifact_id: String,
    pub source_revision: SourceRevisionRef,
    pub input_fingerprint: String,
    pub view: String,
    pub offset: u64,
    pub length: u64,
    pub sha256: String,
    pub validator_version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CarvingRejection {
    pub offset: u64,
    pub status: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CarvingSummary {
    pub scanned_bytes: u64,
    pub range_offset: u64,
    pub range_length: u64,
    pub candidates: u32,
    pub complete: u32,
    pub partial: u32,
    pub rejected: u32,
    pub artifacts: Vec<CarvedArtifact>,
    pub artifacts_truncated: bool,
    pub rejections: Vec<CarvingRejection>,
}

use crate::evidence_task::EvidenceDigest;

#[derive(Debug, Clone)]
pub struct DigestResultsRequest {
    pub data_source_id: String,
    pub file_id: Option<String>,
    pub partition_index: Option<u32>,
}

#[derive(Debug, Clone)]
pub struct DigestResult {
    pub digest: EvidenceDigest,
    pub input_fingerprint: String,
    pub stale: bool,
}

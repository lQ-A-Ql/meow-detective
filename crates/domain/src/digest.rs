use crate::evidence_task::EvidenceDigest;

#[derive(Debug, Clone)]
pub struct DigestResultsRequest {
    pub data_source_id: String,
    pub file_ref: Option<crate::evidence_lineage::EvidenceRef>,
    pub partition_index: Option<u32>,
}

pub use is_digest_256 as is_valid_sha256;

pub fn is_digest_256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

#[derive(Debug, Clone)]
pub struct DigestResult {
    pub digest: EvidenceDigest,
    pub input_fingerprint: String,
    pub stale: bool,
}

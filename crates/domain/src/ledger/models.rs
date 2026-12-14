use super::MerkleProof;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedgerEntry {
    pub id: String,
    pub scope_key: String,
    pub case_id: Option<String>,
    pub audit_id: String,
    pub sequence: u64,
    pub actor_id: String,
    pub action: String,
    pub resource_type: String,
    pub resource_id: Option<String>,
    pub details: String,
    pub previous_hash: String,
    pub entry_hash: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedgerVerification {
    pub valid: bool,
    pub entry_count: u64,
    pub head_hash: Option<String>,
    pub first_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedgerBatch {
    pub id: String,
    pub scope_key: String,
    pub case_id: Option<String>,
    pub start_sequence: u64,
    pub end_sequence: u64,
    pub entry_count: u64,
    pub merkle_root: String,
    pub head_hash: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedgerBatchVerification {
    pub valid: bool,
    pub batch_count: u64,
    pub first_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedgerProof {
    pub batch: LedgerBatch,
    pub sequence: u64,
    pub entry_hash: String,
    pub proof: MerkleProof,
}

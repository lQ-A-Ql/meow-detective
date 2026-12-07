#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryScanState {
    Complete,
    Partial,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryCompleteness {
    MetadataOnly,
    Partial,
    Complete,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryAllocationState {
    Unverified,
    Free,
    Allocated,
    PartiallyOverwritten,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryIssueSeverity {
    Info,
    Warning,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryHashAlgorithm {
    Md5,
    Sha1,
    Sha256,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryProvenanceRange {
    pub ordinal: u32,
    pub range_role: String,
    pub source_kind: String,
    pub logical_offset: u64,
    pub source_offset: u64,
    pub physical_offset: Option<u64>,
    pub length: u64,
    pub allocation_state: RecoveryAllocationState,
    pub sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryIssue {
    pub ordinal: u32,
    pub severity: RecoveryIssueSeverity,
    pub code: String,
    pub message: String,
    pub log_offset: Option<u64>,
    pub sequence: Option<u64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DeletedFileRecovery {
    pub id: String,
    pub data_source_id: String,
    pub partition_index: u32,
    pub filesystem_type: String,
    pub filesystem_uuid: Option<String>,
    pub inode: String,
    pub original_path: Option<String>,
    pub entry_type: Option<String>,
    pub mode: Option<u16>,
    pub mft_sequence: Option<u16>,
    pub deleted_at_unix: Option<u64>,
    pub declared_size: u64,
    pub recoverable_bytes: u64,
    pub completeness: RecoveryCompleteness,
    pub allocation_state: RecoveryAllocationState,
    pub recovery_method: String,
    pub confidence: f64,
    pub transaction_id: Option<String>,
    pub log_sequence: Option<u64>,
    pub log_cycle: Option<u64>,
    pub content_md5: Option<String>,
    pub content_sha1: Option<String>,
    pub content_sha256: Option<String>,
    pub provenance_ranges: Vec<RecoveryProvenanceRange>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeletedRecoveryScan {
    pub id: String,
    pub data_source_id: String,
    pub partition_index: u32,
    pub filesystem_type: String,
    pub filesystem_uuid: Option<String>,
    pub parser_version: String,
    pub log_kind: String,
    pub snapshot_identity_sha256: String,
    pub state: RecoveryScanState,
    pub transaction_count: u64,
    pub candidate_count: u64,
    pub warnings: Vec<String>,
    pub started_at: String,
    pub completed_at: String,
    pub issues: Vec<RecoveryIssue>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DeletedRecoveryPage {
    pub scan: DeletedRecoveryScan,
    pub recoveries: Vec<DeletedFileRecovery>,
    pub offset: u64,
    pub limit: u32,
    pub total: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DeletedRecoveryHashSearch {
    pub algorithm: RecoveryHashAlgorithm,
    pub normalized_hash: String,
    pub matches: Vec<DeletedFileRecovery>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeletedRecoveryFailure {
    pub partition_index: u32,
    pub filesystem_type: String,
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeletedRecoveryRun {
    pub data_source_id: String,
    pub scans: Vec<DeletedRecoveryScan>,
    pub failures: Vec<DeletedRecoveryFailure>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeletedRecoveryContentRange {
    pub recovery_id: String,
    pub offset: u64,
    pub data: Vec<u8>,
    pub bytes_read: u32,
    pub declared_size: u64,
    pub eof: bool,
    pub verified_range_ordinals: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeletedRecoveryExport {
    pub recovery_id: String,
    pub bytes_written: u64,
    pub sha256: String,
}

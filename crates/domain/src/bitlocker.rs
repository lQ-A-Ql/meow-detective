#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BitLockerProtector {
    pub code: u16,
    pub kind: String,
    pub label: String,
    pub unlockable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryPasswordReconstruction {
    pub status: String,
    pub password: Option<String>,
    pub volume_guid: Option<String>,
    pub protector_guid: Option<String>,
    pub reverse_datum_fingerprint: Option<String>,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BitLockerVolumeStatus {
    pub binding: crate::structure::SourceBinding,
    pub data_source_id: String,
    pub partition_index: u32,
    pub unlocked: bool,
    pub encryption_method: String,
    pub encryption_method_code: u16,
    pub decryptable: bool,
    pub bytes_per_sector: u16,
    pub metadata_fingerprint: String,
    pub metadata_copy_count: u32,
    pub protectors: Vec<BitLockerProtector>,
    pub supports_password: bool,
    pub supports_recovery_password: bool,
    pub stored_key_available: bool,
    pub plaintext_filesystem: Option<String>,
    pub recovery_password_reconstruction: Option<RecoveryPasswordReconstruction>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BitLockerCatalogImport {
    pub volume: BitLockerVolumeStatus,
    pub imported: bool,
    pub file_count: Option<u64>,
    pub directory_count: Option<u64>,
    pub total_size: Option<u64>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BitLockerDictionaryBackend {
    Cpu,
    Gpu,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BitLockerDictionaryPhase {
    Queued,
    Running,
    Cancelling,
    Found,
    Exhausted,
    Cancelled,
    Failed,
}

impl BitLockerDictionaryPhase {
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Found | Self::Exhausted | Self::Cancelled | Self::Failed
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BitLockerDictionaryAttack {
    pub binding: crate::structure::SourceBinding,
    pub partition_index: u32,
    pub task_id: String,
    pub phase: BitLockerDictionaryPhase,
    pub backend: BitLockerDictionaryBackend,
    pub tested_candidates: u64,
    pub bytes_processed: u64,
    pub total_bytes: u64,
    pub error: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BitLockerVolumeTarget {
    pub source_revision: crate::structure::SourceRevisionRef,
    pub partition_index: u32,
}

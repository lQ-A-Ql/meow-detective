#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmulationBypassAction {
    ClearPassword,
    EnableAndClearPassword,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmulationBypassAccount {
    pub rid: u32,
    pub username: String,
    pub disabled: bool,
    pub locked_out: bool,
    pub has_password: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmulationBypassResult {
    pub session_id: String,
    pub data_source_id: String,
    pub partition_index: u32,
    pub rid: u32,
    pub username: String,
    pub password_cleared: bool,
    pub account_enabled: bool,
    pub already_passwordless: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmulationOsdataCleanupState {
    Removed,
    Absent,
    RefusedNonEmpty,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmulationOsdataCleanup {
    pub session_id: String,
    pub data_source_id: String,
    pub partition_index: u32,
    pub state: EmulationOsdataCleanupState,
    pub edits_applied: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmulationLinuxAccount {
    pub username: String,
    pub has_password: bool,
    pub locked: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmulationLinuxBypassStatus {
    Applied,
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmulationLinuxBypassMethod {
    HostInPlace,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmulationLinuxBypassBlocker {
    SharedExtents,
    DirtyLog,
    EncryptedVolume,
    UnsupportedLayout,
    AccountNotFound,
    HashSchemeUnknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmulationLinuxBypassResult {
    pub session_id: String,
    pub data_source_id: String,
    pub partition_index: u32,
    pub username: String,
    pub password_set: bool,
    pub already_configured: bool,
    pub status: EmulationLinuxBypassStatus,
    pub method: EmulationLinuxBypassMethod,
    pub reason: Option<EmulationLinuxBypassBlocker>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmulationLinuxBypassInspection {
    pub session_id: String,
    pub data_source_id: String,
    pub partition_index: u32,
    pub filesystem: String,
    pub volume_reflink_enabled: bool,
    pub target_inode_reflink: Option<bool>,
    pub log_clean: bool,
    pub recommended_method: EmulationLinuxBypassMethod,
    pub blockers: Vec<EmulationLinuxBypassBlocker>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmulationEfiFallbackStrategy {
    Shim,
    Grub,
    SystemdBoot,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmulationEfiFallbackResult {
    pub session_id: String,
    pub data_source_id: String,
    pub esp_partition_index: u32,
    pub strategy: Option<EmulationEfiFallbackStrategy>,
    pub files_written: Vec<String>,
    pub already_present: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmulationFsVolumeState {
    Clean,
    Dirty,
    Unsupported,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmulationFsRepairItem {
    pub partition_index: u32,
    pub initial_state: EmulationFsVolumeState,
    pub state: EmulationFsVolumeState,
    pub repaired: bool,
    pub log_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmulationFsRepairResult {
    pub session_id: String,
    pub data_source_id: String,
    pub items: Vec<EmulationFsRepairItem>,
}

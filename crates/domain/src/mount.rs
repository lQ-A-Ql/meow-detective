#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MountMode {
    LogicalPartition,
    PhysicalDisk,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MountState {
    Preparing,
    Mounted,
    Unmounting,
    Released,
    Failed,
}

#[derive(Debug, Clone)]
pub struct MountTarget {
    pub mount_id: String,
    pub data_source_id: String,
    pub partition_index: u32,
    pub filesystem: String,
    pub mount_point: String,
    pub read_only: bool,
    pub mode: MountMode,
    pub physical_device_path: Option<String>,
    pub target_address: Option<String>,
}

#[derive(Debug, Clone)]
pub struct MountStatus {
    pub target: MountTarget,
    pub state: MountState,
    pub active_handle_count: u64,
    pub error: Option<String>,
}

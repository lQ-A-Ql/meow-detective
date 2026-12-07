use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum EmulationBootRoute {
    RecoveryMedia,
    DirectSystem,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum EmulationInstallPlatform {
    Windows,
    Linux,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EmulationInstall {
    pub partition_index: u32,
    pub platform: EmulationInstallPlatform,
    pub osdata_present: bool,
    pub sam_present: bool,
    pub utilman_bypass_available: bool,
    pub osdata_empty: Option<bool>,
    pub os_release_pretty_name: Option<String>,
    pub kernel_present: Option<bool>,
    pub fstab_present: Option<bool>,
    pub boot_risk_notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DirectNtfsVolume {
    pub bytes_per_sector: u32,
    pub logical_media_bytes: u64,
    pub declared_volume_bytes: u64,
    pub verified_extent_bytes: Option<u64>,
    pub volume_serial: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DerivedNtfsDisk {
    pub layout_version: u32,
    pub source_media_bytes: u64,
    pub source_volume_offset: u64,
    pub source_volume_bytes: u64,
    pub source_volume_serial: String,
    pub guest_partition_index: u32,
    pub guest_partition_offset: u64,
    pub guest_disk_bytes: u64,
    pub generated_disk_signature: u32,
    pub source_hidden_sectors: u32,
    pub guest_hidden_sectors: u32,
    pub generated_mbr_sha256: String,
    pub boot_repair_required: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EmulationMedia {
    pub data_source_id: String,
    pub name: String,
    pub kind: String,
    pub source_revision: u64,
    pub logical_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EmulationMediaPlan {
    pub media: Vec<EmulationMedia>,
    pub boot_data_source_id: Option<String>,
    pub firmware: String,
    pub blockers: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EmulationPreflight {
    pub data_source_id: String,
    pub media_plan: Option<EmulationMediaPlan>,
    pub direct_volume: Option<DirectNtfsVolume>,
    pub installs: Vec<EmulationInstall>,
    pub recommended_boot_route: EmulationBootRoute,
    pub maintenance_tool_available: bool,
}

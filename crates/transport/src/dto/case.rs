use serde::{Deserialize, Serialize};

mod data_source_derivation;
pub use data_source_derivation::{
    DataSourceDerivationDto, DataSourceDerivationLocatorDto, DataSourceDerivationParentDto,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaseSummaryDto {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub number: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub examiner: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaseMetricsDto {
    pub data_source_count: u64,
    pub indexed_file_count: u64,
    pub timeline_event_count: u64,
    pub artifact_count: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentObjectDto {
    pub id: String,
    pub title: String,
    pub detail: String,
    pub time: String,
    pub kind: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DataSourceSummaryDto {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub source_path: String,
    pub imported_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_count: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub storage_model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_db_rel_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub index_rel_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub staging_rel_path: Option<String>,
    pub platform: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub import_state: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub schema_version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub processing: Option<DataSourceProcessingSummaryDto>,
    #[serde(rename = "sourceHash", skip_serializing_if = "Option::is_none")]
    pub source_hash: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hash_status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_disk_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_disk_hash_status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub canonical_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub evidence_size: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reader_kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provenance_status: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub partitions: Vec<DataSourcePartitionDto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpt_disk_guid: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub linux_root_mounts: Vec<LinuxRootMountDto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub derivation: Option<DataSourceDerivationDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinuxRootMountDto {
    pub fstab_partition_index: u32,
    pub source_spec: String,
    pub evidence_path: String,
    pub evidence_line: u32,
    /// `confirmed`, `ambiguous`, or `unresolved`.
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved_partition_index: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filesystem_uuid: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpt_partition_uuid: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DataSourceProcessingSummaryDto {
    pub state: String,
    pub total_count: u32,
    pub ready_count: u32,
    pub pending_count: u32,
    pub running_count: u32,
    pub failed_count: u32,
    pub deferred_count: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    pub phases: Vec<DataSourceProcessingPhaseDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DataSourceProcessingPhaseDto {
    pub phase: String,
    pub state: String,
    pub version: u32,
    pub stats: serde_json::Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub completed_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub heartbeat_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lease_expires_at: Option<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DataSourcePartitionDto {
    pub index: u32,
    pub name: String,
    pub kind_label: String,
    pub status: String,
    pub offset: u64,
    pub length: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub type_guid: Option<String>,
    /// Unique GPT partition GUID (Linux PARTUUID), distinct from type and filesystem IDs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpt_partition_uuid: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filesystem_uuid: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filesystem: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unlock_hint: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NestedEvidenceLineageDto {
    pub parent_data_source_id: String,
    pub nested_file_path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_file_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub derived_data_source_id: Option<String>,
    pub offset: u64,
    pub length: u64,
    pub probe_kind: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NestedEvidenceMaterializedDto {
    pub lineage: NestedEvidenceLineageDto,
    pub derived_data_source_id: String,
    pub import_state: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub import_job_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentCaseDto {
    pub case_root: String,
    pub name: String,
    pub opened_at: String,
}

mod derived_ntfs_disk;
mod direct_ntfs_volume;
pub use derived_ntfs_disk::DerivedNtfsDiskDto;
#[cfg(test)]
#[path = "../../tests/unit/dto/case.rs"]
mod tests;
pub use direct_ntfs_volume::DirectNtfsVolumeDto;

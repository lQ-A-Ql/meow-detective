use serde::{Deserialize, Serialize};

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

mod derived_ntfs_disk;
mod direct_ntfs_volume;
pub use derived_ntfs_disk::DerivedNtfsDiskDto;
pub use direct_ntfs_volume::DirectNtfsVolumeDto;

#[cfg(test)]
#[path = "../../tests/unit/dto/case.rs"]
mod tests;

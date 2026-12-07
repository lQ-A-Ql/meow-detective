use crate::{
    evidence_lineage::EvidenceRef,
    structure::{RunState, SourceCaptureRef},
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default)]
pub struct CaseMetrics {
    pub data_source_count: u64,
    pub indexed_file_count: u64,
    pub timeline_event_count: u64,
    pub artifact_count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunReference {
    pub run_id: String,
    pub attempt_id: String,
    pub state: RunState,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DataSourceSummary {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub source_path: String,
    pub imported_at: String,
    pub file_count: Option<u64>,
    pub storage_model: Option<String>,
    pub source_db_rel_path: Option<String>,
    pub index_rel_path: Option<String>,
    pub staging_rel_path: Option<String>,
    pub platform: String,
    pub profile: Option<String>,
    pub import_state: Option<String>,
    pub schema_version: Option<String>,
    pub last_error: Option<String>,
    pub structure_run: Option<RunReference>,
    pub catalog_version: Option<String>,
    pub source_hash: Option<String>,
    pub hash_status: Option<String>,
    pub original_disk_sha256: Option<String>,
    pub original_disk_hash_status: Option<String>,
    pub canonical_path: Option<String>,
    pub evidence_size: Option<u64>,
    pub reader_kind: Option<String>,
    pub provenance_status: Option<String>,
    pub warnings: Vec<String>,
    pub partitions: Vec<DataSourcePartition>,
    pub gpt_disk_guid: Option<String>,
    pub linux_root_mounts: Vec<LinuxRootMount>,
    pub derivation: Option<DataSourceDerivation>,
    pub capture: Option<SourceCaptureRef>,
    pub catalog_generation: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DataSourcePartition {
    pub index: u32,
    pub name: String,
    pub kind_label: String,
    pub status: String,
    pub offset: u64,
    pub length: u64,
    pub type_guid: Option<String>,
    pub gpt_partition_uuid: Option<String>,
    pub filesystem_uuid: Option<String>,
    pub filesystem: Option<String>,
    pub unlock_hint: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinuxRootMount {
    pub fstab_partition_index: u32,
    pub source_spec: String,
    pub evidence_path: String,
    pub evidence_line: u32,
    pub status: String,
    pub resolved_partition_index: Option<u32>,
    pub filesystem_uuid: Option<String>,
    pub gpt_partition_uuid: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DataSourceDerivationParent {
    pub data_source_id: String,
    pub name: String,
    pub kind: String,
    pub revision: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DataSourceDerivationLocator {
    pub parent_data_source_id: String,
    pub parent_file_id: Option<String>,
    pub nested_file_path: String,
    pub offset: u64,
    pub length: u64,
    pub probe_kind: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DataSourceDerivation {
    pub relation_kind: String,
    pub parents: Vec<DataSourceDerivationParent>,
    pub locator: Option<DataSourceDerivationLocator>,
}

#[derive(Debug, Clone)]
pub struct RecentObject {
    pub id: String,
    pub title: String,
    pub detail: String,
    pub time: String,
    pub kind: String,
    pub file_ref: Option<EvidenceRef>,
}

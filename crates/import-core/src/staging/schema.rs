use super::error::StagingError;
use infrastructure::constants::{MANIFEST_FILE_NAME, STAGING_DIR_NAME};
use persistence_source::staging::StagingSession;
use persistence_sqlite::DbResult;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ImportPhase {
    Enumerating,
    Merging,
    PostProcessing,
    Completed,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum PartitionStatus {
    Pending,
    Running,
    Done,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PartitionOutput {
    Staged,
    Direct {
        merged_rows: u64,
        directory_index_failures: u64,
    },
    Metadata,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartitionEntry {
    pub index: usize,
    pub name: String,
    pub fs_kind: String,
    pub output: PartitionOutput,
    pub status: PartitionStatus,
    pub file_count: u64,
    pub dir_count: u64,
    pub total_size: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub completed_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StagingManifest {
    pub version: u32,
    pub attempt: String,
    pub generation: String,
    pub build_id: String,
    pub ranges: Vec<(u64, Option<u64>)>,
    pub data_source_id: String,
    pub source_path: String,
    pub source_kind: String,
    pub created_at: String,
    pub phase: ImportPhase,
    pub partitions: Vec<PartitionEntry>,
}

impl StagingManifest {
    pub(crate) fn has_completed_staging(&self) -> bool {
        self.partitions.iter().any(|p| {
            p.status == PartitionStatus::Done && matches!(p.output, PartitionOutput::Staged)
        })
    }

    pub fn create(data_source_id: &str, source_path: &str, source_kind: &str) -> Self {
        Self {
            version: 2,
            attempt: String::new(),
            generation: String::new(),
            build_id: uuid::Uuid::new_v4().to_string(),
            ranges: Vec::new(),
            data_source_id: data_source_id.to_string(),
            source_path: source_path.to_string(),
            source_kind: source_kind.to_string(),
            created_at: chrono::Utc::now().to_rfc3339(),
            phase: ImportPhase::Enumerating,
            partitions: Vec::new(),
        }
    }

    pub fn load(case_root: &Path, data_source_id: &str) -> Result<Option<Self>, StagingError> {
        let path = manifest_path(case_root, data_source_id);
        if !path.try_exists()? {
            return Ok(None);
        }
        let data = std::fs::read(path)?;
        let value: serde_json::Value = serde_json::from_slice(&data)?;
        if value.get("version").is_none()
            && value["dataSourceId"] == data_source_id
            && value["partitions"]
                .as_array()
                .is_some_and(|partitions| partitions.iter().all(|p| p["stagingDb"].is_string()))
        {
            return Ok(None);
        }
        let manifest: Self = serde_json::from_value(value)?;
        if manifest.version != 2 || manifest.data_source_id != data_source_id {
            return Err(StagingError::InvalidState(
                "enumeration manifest identity".into(),
            ));
        }
        Ok(Some(manifest))
    }

    pub fn save(&self, case_root: &Path) -> Result<(), StagingError> {
        let path = manifest_path(case_root, &self.data_source_id);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self)?;
        let tmp_path = path.with_extension("json.tmp");
        std::fs::write(&tmp_path, json)?;
        std::fs::rename(tmp_path, path)?;
        Ok(())
    }
}

pub fn staging_dir(case_root: &Path, data_source_id: &str) -> PathBuf {
    case_root.join(STAGING_DIR_NAME).join(data_source_id)
}

fn manifest_path(case_root: &Path, data_source_id: &str) -> PathBuf {
    staging_dir(case_root, data_source_id).join(MANIFEST_FILE_NAME)
}

pub fn staging_db_path(case_root: &Path, data_source_id: &str, partition_index: usize) -> PathBuf {
    persistence_source::staging::StagingRepo::partition_path(
        case_root,
        data_source_id,
        partition_index,
    )
}

pub fn open_partition_staging(
    case_root: &Path,
    data_source_id: &str,
    partition_index: usize,
) -> DbResult<StagingSession> {
    StagingSession::open_partition_with_cache_reservation(
        case_root,
        data_source_id,
        partition_index,
        |bytes| {
            use source_kernel::resources::{current_pool, ResourceError, Resources};
            current_pool()
                .try_acquire(
                    Resources {
                        bytes,
                        ..Default::default()
                    },
                    None,
                )
                .map(|hold| Box::new(hold) as Box<dyn Send + Sync>)
                .map_err(ResourceError::into_io)
        },
    )
}

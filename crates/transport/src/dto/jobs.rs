use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobActivityDto {
    #[serde(flatten)]
    pub job: JobSnapshotDto,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warning: Option<WarningItemDto>,
    pub trace: TraceItemDto,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobSnapshotDto {
    pub id: String,
    pub name: String,
    pub scope: String,
    pub progress: u32,
    pub status: String,
    pub detail: String,
    #[serde(default)]
    pub warning_count: u32,
    #[serde(default)]
    pub skipped_count: u32,
    #[serde(default)]
    pub failed_count: u32,
    #[serde(default)]
    pub partial: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_partition: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub completed_partitions: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_partitions: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub partition_progress: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub structure_run: Option<super::StructureRunSubmissionResultDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WarningItemDto {
    pub id: String,
    pub title: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TraceItemDto {
    pub id: String,
    pub ts: String,
    pub message: String,
}

#[cfg(test)]
#[path = "../../tests/unit/dto/jobs.rs"]
mod tests;

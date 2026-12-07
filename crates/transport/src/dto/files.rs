use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LocalDiskDto {
    pub disk_number: u32,
    pub path: String,
    pub size: u64,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum FileExtractionPhaseDto {
    Preparing,
    Copying,
    Finalizing,
    Completed,
    CompletedWithWarning,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FileExtractionProgressDto {
    pub operation_id: String,
    pub file_id: String,
    pub phase: FileExtractionPhaseDto,
    pub bytes_written: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub percent: Option<u32>,
}

#[cfg(test)]
#[path = "../../tests/unit/dto/files.rs"]
mod tests;

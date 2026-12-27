use crate::artifact_query::FamilyCount;
use serde::{Deserialize, Serialize};

use super::CorrelationFamilyCoverageDto;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaseOverviewSnapshotDto {
    pub generated_at: String,
    pub data_sources: Vec<crate::source_query::DataSourceSummary>,
    pub timeline_event_count: u64,
    pub artifact_family_counts: Vec<FamilyCount>,
    pub correlation_statistics: CorrelationOverviewDto,
    pub platform_coverage: PlatformCoverageDto,
    pub batch_status: BatchStatusDto,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CorrelationOverviewDto {
    pub node_count: u32,
    pub edge_count: u32,
    pub cluster_count: u32,
    pub lead_count: u32,
    pub family_coverage: Vec<CorrelationFamilyCoverageDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PlatformCoverageDto {
    pub windows_artifact_families: u32,
    pub linux_artifact_families: u32,
    pub cross_platform_artifact_families: u32,
    pub unknown_artifact_families: u32,
    pub total_families: u32,
    pub windows_families: Vec<String>,
    pub linux_families: Vec<String>,
    pub cross_platform_families: Vec<String>,
    pub unknown_families: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BatchStatusDto {
    pub active_jobs: u32,
    pub completed_jobs: u32,
    pub failed_jobs: u32,
    pub queued_jobs: u32,
    pub total_jobs: u32,
}

#[cfg(test)]
#[path = "../../tests/unit/analysis_query/case_overview.rs"]
mod tests;

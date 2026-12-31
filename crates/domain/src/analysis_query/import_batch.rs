#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportBatchListItemDto {
    pub batch_id: String,
    pub name: String,
    pub state: String,
    pub member_count: u32,
    pub ready_count: u32,
    pub failed_count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportBatchSummaryDto {
    pub batch_id: String,
    pub capability_level: String,
    pub manifest_digest: Option<String>,
    pub source_ids: Vec<String>,
    pub diagnostics: Vec<String>,
}

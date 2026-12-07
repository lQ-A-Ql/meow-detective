use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum AnalysisParseStatusDto {
    Parsed,
    Partial,
    NotParsed,
    Unavailable,
    CandidateFound,
    NotFound,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AnalysisProvenanceDto {
    pub data_source_id: String,
    pub artifact_path: String,
    pub parser: String,
    pub parsed_at: String,
    pub status: AnalysisParseStatusDto,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AnalysisFieldProvenanceDto {
    pub field: String,
    pub value_name: String,
    pub key_path: String,
    pub hive_path: String,
    pub parser: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalysisExtractionSectionRunDto {
    pub key: String,
    pub label: String,
    pub status: AnalysisParseStatusDto,
    pub scanned_count: u64,
    pub artifact_count: u64,
    pub timeline_event_count: u64,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum AnalysisExtractionPhaseDto {
    Discovering,
    Preparing,
    Extracting,
    Persisting,
    Completed,
    Failed,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
pub enum AnalysisWorkStageDto {
    Admission,
    Discovery,
    CheckpointValidation,
    RegistryPreload,
    BrowserPreload,
    SystemdPreload,
    TimezonePreload,
    GenerationVerify,
    GenerationClone,
    ReplacementDelete,
    Processing,
    CountRebuild,
    GenerationSeal,
    Publication,
    ResultBuilding,
    Audit,
    LocatorFlush,
    Completion,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AnalysisWorkProgressDto {
    pub stage: AnalysisWorkStageDto,
    pub elapsed_ms: u64,
    pub records: u64,
    pub bytes: u64,
    pub complete: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AnalysisExtractionProgressDto {
    pub run_id: String,
    pub case_id: String,
    pub data_source_id: String,
    pub category: String,
    pub label: String,
    pub phase: AnalysisExtractionPhaseDto,
    pub total_candidates: u64,
    pub processed_candidates: u64,
    pub structured_candidates: u64,
    pub unsupported_candidates: u64,
    pub text_fallback_candidates: u64,
    pub warning_candidates: u64,
    pub checkpoint_hit_count: u64,
    pub artifact_count: u64,
    pub timeline_event_count: u64,
    pub current_path: Option<String>,
    pub detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub work: Option<AnalysisWorkProgressDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalysisExtractionRunDto {
    pub status: AnalysisParseStatusDto,
    pub scanned_count: u64,
    pub checkpoint_hit_count: u64,
    pub artifact_count: u64,
    pub timeline_event_count: u64,
    pub sections: Vec<AnalysisExtractionSectionRunDto>,
    pub generated_at: String,
    pub warnings: Vec<String>,
    pub diagnostic_counts: super::AnalysisDiagnosticCountsDto,
}

#[cfg(test)]
#[path = "../../tests/unit/analysis_query/analysis_base.rs"]
mod tests;

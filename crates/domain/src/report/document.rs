use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ReportEntity {
    pub identity: String,
    pub fields: BTreeMap<String, String>,
    pub counts: BTreeMap<String, u64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ReportSection {
    pub record_count: u64,
    pub partial: bool,
    pub entities: Vec<ReportEntity>,
    pub counts: BTreeMap<String, u64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ReportSourceSummary {
    pub operating_system: ReportSection,
    pub hardware: ReportSection,
    pub browsers: ReportSection,
    pub email: ReportSection,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportSource {
    pub data_source_id: String,
    pub name: String,
    pub platform: String,
    pub generation: String,
    pub analysis_receipt: crate::evidence_lineage::ReceiptRef,
    pub result_sha256: String,
    pub result_manifest_sha256: String,
    pub hash_status: String,
    pub summary_available: bool,
    pub summary: ReportSourceSummary,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportDocument {
    pub case_id: String,
    pub case_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub case_number: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub examiner: Option<String>,
    pub generated_at: String,
    pub scope: super::ReportScope,
    pub sources: Vec<ReportSource>,
}

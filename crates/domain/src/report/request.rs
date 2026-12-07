use super::ReportFormat;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReportScope {
    pub operating_system: bool,
    pub hardware: bool,
    pub browsers: bool,
    pub email: bool,
}

impl Default for ReportScope {
    fn default() -> Self {
        Self {
            operating_system: true,
            hardware: true,
            browsers: true,
            email: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExportReportRequest {
    pub case_id: String,
    pub format: ReportFormat,
    #[serde(default)]
    pub scope: ReportScope,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data_source_id: Option<String>,
    pub analysis_receipts: Vec<crate::evidence_lineage::ReceiptRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SaveReportRequest {
    pub case_id: String,
    pub report_id: String,
    pub destination: String,
    #[serde(default)]
    pub overwrite: bool,
}

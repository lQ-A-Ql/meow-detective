use serde::{Deserialize, Serialize};

use super::AnalysisParseStatusDto;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserHistorySummaryDto {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<crate::evidence_lineage::ReceiptRef>,
    pub status: AnalysisParseStatusDto,
    pub visit_total: u64,
    pub download_total: u64,
    pub cookie_total: u64,
    pub session_total: u64,
    pub password_total: u64,
    pub extension_total: u64,
    pub visits: Vec<BrowserVisitDto>,
    pub downloads: Vec<BrowserDownloadDto>,
    pub cookies: Vec<BrowserCookieDto>,
    pub sessions: Vec<BrowserSessionTabDto>,
    pub passwords: Vec<BrowserPasswordDto>,
    pub extensions: Vec<BrowserExtensionDto>,
    pub generated_at: String,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserExtensionDto {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identity: Option<super::AnalysisRecordIdentityDto>,
    pub artifact_id: String,
    pub file_id: String,
    pub source_path: String,
    pub browser: String,
    pub profile: String,
    pub source_profile: String,
    pub id: String,
    pub name: String,
    pub version: String,
    pub active: bool,
    pub user_disabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub install_date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub update_date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub signed_state: Option<String>,
    pub permissions: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserVisitDto {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identity: Option<super::AnalysisRecordIdentityDto>,
    pub artifact_id: String,
    pub file_id: String,
    pub source_path: String,
    pub browser: String,
    pub profile: String,
    pub url: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub visit_time: Option<String>,
    pub visit_count: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub record_kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub row_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub visit_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub raw_timestamp: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub raw_time_basis: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserDownloadDto {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identity: Option<super::AnalysisRecordIdentityDto>,
    pub artifact_id: String,
    pub file_id: String,
    pub source_path: String,
    pub browser: String,
    pub profile: String,
    #[serde(default)]
    pub source_profile: String,
    pub url: String,
    pub target_path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_time: Option<String>,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserCookieDto {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identity: Option<super::AnalysisRecordIdentityDto>,
    pub artifact_id: String,
    pub file_id: String,
    pub source_path: String,
    pub browser: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    pub domain: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value_preview: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expiry: Option<String>,
    pub secure: bool,
    pub http_only: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub same_site: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decryption_status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decryption_detail: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserSessionTabDto {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identity: Option<super::AnalysisRecordIdentityDto>,
    pub artifact_id: String,
    pub file_id: String,
    pub source_path: String,
    pub browser: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub window_index: i32,
    pub tab_index: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_active: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserPasswordDto {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identity: Option<super::AnalysisRecordIdentityDto>,
    pub artifact_id: String,
    pub file_id: String,
    pub source_path: String,
    pub browser: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    pub url: String,
    pub username: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub password_preview: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_at: Option<String>,
    pub times_used: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decryption_status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decryption_detail: Option<String>,
}

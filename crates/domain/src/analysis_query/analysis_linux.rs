use serde::{Deserialize, Serialize};

use super::AnalysisParseStatusDto;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinuxArtifactSummaryDto {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<crate::evidence_lineage::ReceiptRef>,
    pub status: AnalysisParseStatusDto,
    pub journal_count: u64,
    /// Generic text-log fallback lines (syslog/messages/auth/audit/pve) that
    /// share the `LinuxJournal` artifact type but are not systemd journal
    /// entries.
    pub text_log_count: u64,
    pub login_count: u64,
    pub bash_command_count: u64,
    pub apt_event_count: u64,
    pub cron_job_count: u64,
    pub sudo_event_count: u64,
    pub system_config_count: u64,
    pub web_site_count: u64,
    pub web_access_log_count: u64,
    pub web_error_log_count: u64,
    pub web_finding_count: u64,
    pub mysql_config_count: u64,
    pub mysql_log_count: u64,
    pub mysql_finding_count: u64,
    pub total_count: u64,
    pub truncated: bool,
    pub coverage_ratio: f32,
    pub journal_entries: Vec<LinuxJournalEntryDto>,
    pub login_records: Vec<LinuxLoginRecordDto>,
    pub bash_commands: Vec<LinuxBashCommandDto>,
    pub apt_events: Vec<LinuxAptEventDto>,
    pub cron_jobs: Vec<LinuxCronJobDto>,
    pub sudo_events: Vec<LinuxSudoEventDto>,
    pub system_configs: Vec<LinuxSystemConfigDto>,
    pub web_sites: Vec<LinuxWebSiteDto>,
    pub web_access_logs: Vec<LinuxWebAccessLogDto>,
    pub web_error_logs: Vec<LinuxWebErrorLogDto>,
    pub web_findings: Vec<LinuxWebFindingDto>,
    pub mysql_configs: Vec<LinuxMysqlConfigDto>,
    pub mysql_logs: Vec<LinuxMysqlLogEntryDto>,
    pub mysql_findings: Vec<LinuxMysqlFindingDto>,
    /// Derived host identity / account overview. Independent of entry paging;
    /// `None` when neither OS/hostname fields nor any account rows exist.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub system_info: Option<LinuxSystemInfoDto>,
    pub generated_at: String,
    pub warnings: Vec<String>,
    /// Informational coverage statements (candidate coverage, unsupported
    /// sources, text fallback) split out of `warnings` so the UI can render
    /// them as low-noise notes instead of actionable warnings.
    #[serde(default)]
    pub coverage_notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinuxSystemConfigPageDto {
    pub rows: Vec<LinuxSystemConfigDto>,
    pub total: u64,
    pub offset: u64,
    pub limit: u32,
    pub has_more: bool,
}

/// Derived Linux host overview: os-release identity, hostname, and account
/// statistics from passwd/shadow records.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinuxSystemInfoDto {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub os_pretty_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub os_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub os_version_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hostname: Option<String>,
    pub account_count: u64,
    pub user_account_count: u64,
    pub locked_account_count: u64,
    /// Kernel versions discovered from `boot/vmlinuz-*` file names (falling
    /// back to `/lib/modules/` directory names), newest first. Empty when the
    /// image exposes neither.
    #[serde(default)]
    pub kernel_versions: Vec<String>,
    /// Merged passwd/shadow account rows, sorted by uid ascending (accounts
    /// without a uid last, by name). Unpaged: account counts are in the low
    /// hundreds at most.
    #[serde(default)]
    pub accounts: Vec<LinuxAccountDto>,
}

/// One Linux local account, merged from its `passwdAccount` and
/// `shadowAccount` rows by username. Shadow-only accounts carry just the
/// password-state fields.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinuxAccountDto {
    pub username: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uid: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gid: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub home: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shell: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub locked: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub has_password: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinuxJournalEntryDto {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identity: Option<super::AnalysisRecordIdentityDto>,
    pub artifact_id: String,
    pub file_id: String,
    pub source_path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timestamp: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cmdline: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub boot_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub executable: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub systemd_unit: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hostname: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub syslog_identifier: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transport: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub machine_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cgroup: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub invocation_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uid: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub priority: Option<u32>,
    /// Log origin discriminator: `journald` for real systemd journal rows,
    /// otherwise the text-log fallback label (syslog/auth/audit/pve/...).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub log_kind: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinuxLoginRecordDto {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identity: Option<super::AnalysisRecordIdentityDto>,
    pub artifact_id: String,
    pub file_id: String,
    pub source_path: String,
    pub user: String,
    pub terminal: String,
    pub host: String,
    pub pid: i32,
    pub record_type: i32,
    /// Source discriminator: `wtmp`, `btmp`, `lastlog`, or `faillog`.
    /// Missing on legacy rows created before the discriminator was persisted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub record_kind: Option<String>,
    /// UID is authoritative for lastlog/faillog records; wtmp rows may omit it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uid: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failures: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fail_max: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub locktime_seconds: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lockout: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub login_time: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub logout_time: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinuxBashCommandDto {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identity: Option<super::AnalysisRecordIdentityDto>,
    pub artifact_id: String,
    pub file_id: String,
    pub source_path: String,
    pub command: String,
    pub line_number: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timestamp: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinuxAptEventDto {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identity: Option<super::AnalysisRecordIdentityDto>,
    pub artifact_id: String,
    pub file_id: String,
    pub source_path: String,
    pub action: String,
    pub package: String,
    pub version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timestamp: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinuxCronJobDto {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identity: Option<super::AnalysisRecordIdentityDto>,
    pub artifact_id: String,
    pub file_id: String,
    pub source_path: String,
    pub schedule: String,
    pub command: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    pub source_file: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinuxSudoEventDto {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identity: Option<super::AnalysisRecordIdentityDto>,
    pub artifact_id: String,
    pub file_id: String,
    pub source_path: String,
    pub user: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_user: Option<String>,
    pub command: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub working_directory: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub terminal: Option<String>,
    pub success: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timestamp: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinuxSystemConfigDto {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identity: Option<super::AnalysisRecordIdentityDto>,
    pub artifact_id: String,
    pub file_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub evidence_ref: Option<crate::evidence_lineage::EvidenceRef>,
    pub source_path: String,
    pub config_kind: String,
    pub line: String,
    pub line_number: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uid: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gid: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub home: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shell: Option<String>,
    /// Structured fields populated for `systemdServiceUnit` records.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub masked: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub static_unit: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unit_file: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exec_start: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exec_stop: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub working_directory: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub restart: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wanted_by: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub required_by: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enablement_symlink: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinuxWebSiteDto {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identity: Option<super::AnalysisRecordIdentityDto>,
    pub artifact_id: String,
    pub file_id: String,
    pub source_path: String,
    pub server_kind: String,
    pub site_name: String,
    pub hostnames: Vec<String>,
    pub listen: Vec<String>,
    pub document_roots: Vec<String>,
    pub access_logs: Vec<String>,
    pub error_logs: Vec<String>,
    pub line_number: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinuxWebAccessLogDto {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identity: Option<super::AnalysisRecordIdentityDto>,
    pub artifact_id: String,
    pub file_id: String,
    pub source_path: String,
    pub client_ip: String,
    /// Virtual-host name when the source line used a `%v`/`$host`-prefixed
    /// access log format; the client address was recovered from the second
    /// field instead.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vhost: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timestamp: Option<String>,
    pub method: String,
    pub uri: String,
    pub protocol: String,
    pub status: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub response_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub referer: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_agent: Option<String>,
    pub line_number: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinuxWebErrorLogDto {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identity: Option<super::AnalysisRecordIdentityDto>,
    pub artifact_id: String,
    pub file_id: String,
    pub source_path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timestamp: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub severity: Option<String>,
    pub message: String,
    pub line_number: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinuxWebFindingDto {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identity: Option<super::AnalysisRecordIdentityDto>,
    pub artifact_id: String,
    pub file_id: String,
    pub source_path: String,
    pub finding_kind: String,
    pub severity: String,
    pub confidence: f32,
    pub evidence: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_ip: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uri: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timestamp: Option<String>,
    pub line_number: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinuxMysqlConfigDto {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identity: Option<super::AnalysisRecordIdentityDto>,
    pub artifact_id: String,
    pub file_id: String,
    pub source_path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
    pub key: String,
    pub value: String,
    pub line_number: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinuxMysqlLogEntryDto {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identity: Option<super::AnalysisRecordIdentityDto>,
    pub artifact_id: String,
    pub file_id: String,
    pub source_path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timestamp: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub severity: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<String>,
    pub message: String,
    pub line_number: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinuxMysqlFindingDto {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identity: Option<super::AnalysisRecordIdentityDto>,
    pub artifact_id: String,
    pub file_id: String,
    pub source_path: String,
    pub finding_kind: String,
    pub severity: String,
    pub confidence: f32,
    pub evidence: String,
    pub line_number: u64,
}

#[cfg(test)]
#[path = "../../tests/unit/analysis_query/analysis_linux.rs"]
mod tests;

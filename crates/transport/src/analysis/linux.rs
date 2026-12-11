use super::{model, wire, CommandError};

message!(LinuxArtifactSummaryDto => LinuxArtifactSummary {
    result: receipt,
    status: status, journal_count: direct, text_log_count: direct, login_count: direct, bash_command_count: direct,
    apt_event_count: direct, cron_job_count: direct, sudo_event_count: direct, system_config_count: direct,
    web_site_count: direct, web_access_log_count: direct, web_error_log_count: direct, web_finding_count: direct,
    mysql_config_count: direct, mysql_log_count: direct, mysql_finding_count: direct, total_count: direct,
    truncated: direct, coverage_ratio: direct, journal_entries: list, login_records: list, bash_commands: list,
    apt_events: list, cron_jobs: list, sudo_events: list, system_configs: list, web_sites: list,
    web_access_logs: list, web_error_logs: list, web_findings: list, mysql_configs: list,
    mysql_logs: list, mysql_findings: list, system_info: optional, generated_at: time, warnings: direct, coverage_notes: direct,
});
message!(LinuxSystemInfoDto => LinuxSystemInfo {
    os_pretty_name: direct, os_id: direct, os_version_id: direct, hostname: direct,
    account_count: direct, user_account_count: direct, locked_account_count: direct, kernel_versions: direct, accounts: list,
});
message!(LinuxAccountDto => LinuxAccount {
    username: direct, uid: direct, gid: direct, home: direct, shell: direct, locked: direct, has_password: direct,
});
message!(LinuxJournalEntryDto => LinuxJournalEntry {
    identity: optional,
    artifact_id: direct, file_id: direct, source_path: direct, timestamp: optional_time, message: direct, cmdline: direct,
    boot_id: direct, message_id: direct, executable: direct, systemd_unit: direct, hostname: direct, syslog_identifier: direct,
    transport: direct, machine_id: direct, cgroup: direct, invocation_id: direct, pid: direct, uid: direct, priority: direct, log_kind: direct,
});
message!(LinuxLoginRecordDto => LinuxLoginRecord {
    identity: optional,
    artifact_id: direct, file_id: direct, source_path: direct, user: direct, terminal: direct, host: direct, pid: direct,
    record_type: direct, record_kind: direct, uid: direct, failures: direct, fail_max: direct,
    locktime_seconds: direct, lockout: direct, login_time: optional_time, logout_time: optional_time,
});
message!(LinuxBashCommandDto => LinuxBashCommand {
    identity: optional,
    artifact_id: direct, file_id: direct, source_path: direct, command: direct, line_number: direct, timestamp: optional_time,
});
message!(LinuxAptEventDto => LinuxAptEvent {
    identity: optional,
    artifact_id: direct, file_id: direct, source_path: direct, action: direct, package: direct, version: direct, timestamp: optional_time,
});
message!(LinuxCronJobDto => LinuxCronJob {
    identity: optional,
    artifact_id: direct, file_id: direct, source_path: direct, schedule: direct, command: direct, user: direct, source_file: direct,
});
message!(LinuxSudoEventDto => LinuxSudoEvent {
    identity: optional,
    artifact_id: direct, file_id: direct, source_path: direct, user: direct, target_user: direct, command: direct,
    working_directory: direct, terminal: direct, success: direct, timestamp: optional_time,
});
message!(LinuxSystemConfigDto => LinuxSystemConfig {
    identity: optional,
    artifact_id: direct, file_id: direct, evidence_ref: optional_reference, source_path: direct, config_kind: direct, line: direct,
    line_number: direct, key: direct, value: direct, username: direct, uid: direct, gid: direct, home: direct,
    shell: direct, name: direct, description: direct, state: direct, enabled: direct, masked: direct,
    static_unit: direct, unit_file: direct, exec_start: direct, exec_stop: direct, user: direct, group: direct,
    working_directory: direct, restart: direct, wanted_by: direct, required_by: direct, enablement_symlink: direct,
});
message!(LinuxWebSiteDto => LinuxWebSite {
    identity: optional,
    artifact_id: direct, file_id: direct, source_path: direct, server_kind: direct, site_name: direct, hostnames: direct,
    listen: direct, document_roots: direct, access_logs: direct, error_logs: direct, line_number: direct,
});
message!(LinuxWebAccessLogDto => LinuxWebAccessLog {
    identity: optional,
    artifact_id: direct, file_id: direct, source_path: direct, client_ip: direct, vhost: direct, timestamp: optional_time,
    method: direct, uri: direct, protocol: direct, status: direct, response_bytes: direct,
    referer: direct, user_agent: direct, line_number: direct,
});
message!(LinuxWebErrorLogDto => LinuxWebErrorLog {
    identity: optional,
    artifact_id: direct, file_id: direct, source_path: direct, timestamp: optional_time, severity: direct, message: direct, line_number: direct,
});
message!(LinuxWebFindingDto => LinuxWebFinding {
    identity: optional,
    artifact_id: direct, file_id: direct, source_path: direct, finding_kind: direct, severity: direct,
    confidence: direct, evidence: direct, client_ip: direct, uri: direct, timestamp: optional_time, line_number: direct,
});
message!(LinuxMysqlConfigDto => LinuxMysqlConfig {
    identity: optional,
    artifact_id: direct, file_id: direct, source_path: direct, section: direct, key: direct, value: direct, line_number: direct,
});
message!(LinuxMysqlLogEntryDto => LinuxMysqlLogEntry {
    identity: optional,
    artifact_id: direct, file_id: direct, source_path: direct, timestamp: optional_time, severity: direct, thread_id: direct,
    message: direct, line_number: direct,
});
message!(LinuxMysqlFindingDto => LinuxMysqlFinding {
    identity: optional,
    artifact_id: direct, file_id: direct, source_path: direct, finding_kind: direct, severity: direct, confidence: direct, evidence: direct, line_number: direct,
});

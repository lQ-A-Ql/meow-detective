use super::{model, wire, CommandError};

message!(EvtxEventSummaryDto => EvtxEventSummary {
    result: receipt,
    status: status, page_total: direct, boot_shutdown_count: direct, logon_logoff_count: direct,
    privilege_escalation_count: direct, process_execution_count: direct, account_management_count: direct,
    scheduled_task_count: direct, application_crash_count: direct, software_installation_count: direct,
    other_count: direct, total_count: direct, boot_events: list, security_events: list,
    application_events: list, generated_at: time, warnings: direct,
});
message!(EvtxBootEventDto => EvtxBootEvent {
    identity: optional,
    timestamp: time, event_id: direct, record_id: direct, provider: direct, kind: direct,
    source_path: direct, note: direct, details: map,
});
message!(EvtxSecurityEventDto => EvtxSecurityEvent {
    identity: optional,
    timestamp: time, event_id: direct, record_id: direct, provider: direct, kind: direct,
    source_path: direct, target_user: direct, subject_user: direct, logon_type: direct, ip_address: direct,
    workstation: direct, failure_reason: direct, process_name: direct, parent_process_name: direct,
    task_name: direct, privilege_list: direct, member_name: direct, details: map,
});
message!(EvtxApplicationEventDto => EvtxApplicationEvent {
    identity: optional,
    timestamp: time, event_id: direct, record_id: direct, provider: direct, kind: direct,
    source_path: direct, application: direct, fault_module: direct, product_name: direct,
    manufacturer: direct, details: map,
});
message!(LinuxEvidenceEventDto => LinuxEvidenceEvent {
    event_id: direct, data_source_id: direct, source_object_id: direct, event_type: direct,
    event_time: time, observed_time: optional_time, ingest_time: optional_time, timezone: direct,
    clock_skew_seconds: direct, native_sequence: direct, actor: direct, resource: direct,
    action: direct, outcome: direct, parser_id: direct, parser_version: direct, raw_digest: direct,
    confidence: direct, completeness: direct, title: direct, description: direct,
});
collection!(LinuxEvidenceEventDto => LinuxEvidenceEvents);

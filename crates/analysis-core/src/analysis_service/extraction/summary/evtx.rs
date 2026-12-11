use crate::analysis_service::error::AnalysisServiceError;
use crate::analysis_service::extraction::artifact_query::{
    count_artifacts_by_type, query_evtx_artifact_page, query_evtx_artifact_rows, status_from_total,
    AnalysisArtifactRow,
};
use crate::analysis_service::extraction::attr_mapping::{
    details_attr, optional_string_attr, optional_u64_attr, string_attr, u32_attr,
};
use crate::analysis_service::AnalysisQuerySource;
use chrono::Utc;
use domain::analysis_query::{
    EvtxApplicationEventDto, EvtxBootEventDto, EvtxEventSummaryDto, EvtxEventViewDto,
    EvtxSecurityEventDto,
};

pub fn get_evtx_event_summary(
    conn: &dyn AnalysisQuerySource,
    view: Option<EvtxEventViewDto>,
    offset: u64,
    limit: u32,
) -> Result<EvtxEventSummaryDto, AnalysisServiceError> {
    let counts = EvtxCounts::load(conn)?;
    let mut metrics = EvtxMetrics::default();
    let boot_events = if view.is_none() || view == Some(EvtxEventViewDto::Boot) {
        map_boot_events(query_evtx_artifact_rows(
            conn,
            &["EvtxBootShutdown"],
            offset,
            limit,
        )?)
    } else {
        Vec::new()
    };
    let security_events = map_security_events(query_evtx_artifact_page(
        conn,
        "EvtxSecurityEvent",
        security_kinds(view),
        offset,
        limit,
        |artifact| metrics.observe(artifact),
    )?);
    let application_events = map_application_events(query_evtx_artifact_page(
        conn,
        "EvtxApplicationEvent",
        None,
        offset,
        if view.is_none() || view == Some(EvtxEventViewDto::Application) {
            limit
        } else {
            0
        },
        |artifact| metrics.observe(artifact),
    )?);
    metrics.finish(&counts);
    let page_total = match view {
        Some(EvtxEventViewDto::Boot) => counts.boot_shutdown,
        Some(EvtxEventViewDto::Logon) => metrics.logon_logoff + metrics.privilege_escalation,
        Some(EvtxEventViewDto::Process) => metrics.process_execution,
        Some(EvtxEventViewDto::Account) => metrics.account_management + metrics.scheduled_task,
        Some(EvtxEventViewDto::Application) => counts.application,
        None => counts.total(),
    };
    Ok(EvtxEventSummaryDto {
        result: conn.result(),
        status: status_from_total(counts.total()),
        page_total,
        boot_shutdown_count: counts.boot_shutdown,
        logon_logoff_count: metrics.logon_logoff,
        privilege_escalation_count: metrics.privilege_escalation,
        process_execution_count: metrics.process_execution,
        account_management_count: metrics.account_management,
        scheduled_task_count: metrics.scheduled_task,
        application_crash_count: metrics.application_crash,
        software_installation_count: metrics.software_installation,
        other_count: metrics.other,
        total_count: counts.total(),
        boot_events,
        security_events,
        application_events,
        generated_at: Utc::now().to_rfc3339(),
        warnings: Vec::new(),
    })
}

fn security_kinds(view: Option<EvtxEventViewDto>) -> Option<&'static [&'static str]> {
    match view {
        Some(EvtxEventViewDto::Logon) => {
            Some(&["logonSuccess", "logonFailure", "explicitCredentials"])
        }
        Some(EvtxEventViewDto::Process) => Some(&["processCreated"]),
        Some(EvtxEventViewDto::Account) => Some(&[
            "scheduledTaskCreated",
            "scheduledTaskModified",
            "accountCreated",
            "groupMemberAdded",
        ]),
        None => None,
        Some(EvtxEventViewDto::Boot | EvtxEventViewDto::Application) => Some(&[]),
    }
}

struct EvtxCounts {
    boot_shutdown: u64,
    security: u64,
    application: u64,
}

impl EvtxCounts {
    fn load(conn: &dyn AnalysisQuerySource) -> Result<Self, AnalysisServiceError> {
        Ok(Self {
            boot_shutdown: count_artifacts_by_type(conn, "EvtxBootShutdown")?,
            security: count_artifacts_by_type(conn, "EvtxSecurityEvent")?,
            application: count_artifacts_by_type(conn, "EvtxApplicationEvent")?,
        })
    }

    fn total(&self) -> u64 {
        self.boot_shutdown + self.security + self.application
    }
}

#[derive(Default)]
struct EvtxMetrics {
    logon_logoff: u64,
    privilege_escalation: u64,
    process_execution: u64,
    account_management: u64,
    scheduled_task: u64,
    application_crash: u64,
    software_installation: u64,
    other: u64,
}

impl EvtxMetrics {
    fn observe(&mut self, artifact: &domain::Artifact) {
        let kind = artifact
            .attrs
            .get("kind")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default();
        self.add_kind_count(&artifact.family, kind, 1);
    }

    fn finish(&mut self, counts: &EvtxCounts) {
        let other = counts
            .security
            .saturating_sub(self.logon_logoff)
            .saturating_sub(self.privilege_escalation)
            .saturating_sub(self.process_execution)
            .saturating_sub(self.account_management)
            .saturating_sub(self.scheduled_task)
            + counts
                .application
                .saturating_sub(self.application_crash)
                .saturating_sub(self.software_installation);
        self.other = other;
    }

    fn add_kind_count(&mut self, artifact_type: &str, kind: &str, count: u64) {
        match (artifact_type, kind) {
            ("EvtxSecurityEvent", "logonSuccess" | "logonFailure") => {
                self.logon_logoff += count;
            }
            ("EvtxSecurityEvent", "explicitCredentials") => self.privilege_escalation += count,
            ("EvtxSecurityEvent", "processCreated") => self.process_execution += count,
            ("EvtxSecurityEvent", "accountCreated" | "groupMemberAdded") => {
                self.account_management += count;
            }
            ("EvtxSecurityEvent", "scheduledTaskCreated" | "scheduledTaskModified") => {
                self.scheduled_task += count;
            }
            (
                "EvtxApplicationEvent",
                "applicationCrash" | "applicationHang" | "windowsErrorReporting",
            ) => self.application_crash += count,
            ("EvtxApplicationEvent", "softwareInstallation") => {
                self.software_installation += count;
            }
            _ => {}
        }
    }
}

fn map_boot_events(rows: Vec<AnalysisArtifactRow>) -> Vec<EvtxBootEventDto> {
    rows.into_iter()
        .map(|row| EvtxBootEventDto {
            identity: row.identity,
            timestamp: string_attr(&row.attrs, "timestamp"),
            event_id: u32_attr(&row.attrs, "eventId"),
            record_id: optional_u64_attr(&row.attrs, "recordId"),
            provider: optional_string_attr(&row.attrs, "provider"),
            kind: string_attr(&row.attrs, "eventKind"),
            source_path: string_attr(&row.attrs, "sourcePath"),
            note: string_attr(&row.attrs, "note"),
            details: details_attr(&row.attrs, "details"),
        })
        .collect()
}

fn map_security_events(rows: Vec<AnalysisArtifactRow>) -> Vec<EvtxSecurityEventDto> {
    rows.into_iter()
        .map(|row| EvtxSecurityEventDto {
            identity: row.identity,
            timestamp: string_attr(&row.attrs, "timestamp"),
            event_id: u32_attr(&row.attrs, "eventId"),
            record_id: optional_u64_attr(&row.attrs, "recordId"),
            provider: optional_string_attr(&row.attrs, "provider"),
            kind: string_attr(&row.attrs, "kind"),
            source_path: string_attr(&row.attrs, "sourcePath"),
            target_user: optional_string_attr(&row.attrs, "targetUser"),
            subject_user: optional_string_attr(&row.attrs, "subjectUser"),
            logon_type: optional_string_attr(&row.attrs, "logonType"),
            ip_address: optional_string_attr(&row.attrs, "ipAddress"),
            workstation: optional_string_attr(&row.attrs, "workstation"),
            failure_reason: optional_string_attr(&row.attrs, "failureReason"),
            process_name: optional_string_attr(&row.attrs, "processName"),
            parent_process_name: optional_string_attr(&row.attrs, "parentProcessName"),
            task_name: optional_string_attr(&row.attrs, "taskName"),
            privilege_list: optional_string_attr(&row.attrs, "privilegeList"),
            member_name: optional_string_attr(&row.attrs, "memberName"),
            details: details_attr(&row.attrs, "details"),
        })
        .collect()
}

fn map_application_events(rows: Vec<AnalysisArtifactRow>) -> Vec<EvtxApplicationEventDto> {
    rows.into_iter()
        .map(|row| EvtxApplicationEventDto {
            identity: row.identity,
            timestamp: string_attr(&row.attrs, "timestamp"),
            event_id: u32_attr(&row.attrs, "eventId"),
            record_id: optional_u64_attr(&row.attrs, "recordId"),
            provider: optional_string_attr(&row.attrs, "provider"),
            kind: string_attr(&row.attrs, "kind"),
            source_path: string_attr(&row.attrs, "sourcePath"),
            application: optional_string_attr(&row.attrs, "application"),
            fault_module: optional_string_attr(&row.attrs, "faultModule"),
            product_name: optional_string_attr(&row.attrs, "productName"),
            manufacturer: optional_string_attr(&row.attrs, "manufacturer"),
            details: details_attr(&row.attrs, "details"),
        })
        .collect()
}

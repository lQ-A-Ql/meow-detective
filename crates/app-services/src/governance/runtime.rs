use domain::analysis_query::{
    CorrelationConfidence, CorrelationCoverageStatusDto, GovernanceRuntimeSignalsDto,
    SecurityAuditEntryDto, VerificationGuaranteeLevelDto,
};
use domain::DataSourceHashStatus;
use persistence_sqlite::repositories::AuditRepo;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::ReportRepo;
use persistence_sqlite::CaseReadAccess;
use std::path::Path;

use super::GovernanceError;

pub(super) fn build_runtime_signals(
    conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &str,
) -> Result<GovernanceRuntimeSignalsDto, GovernanceError> {
    let id = domain::CaseId(case_id.to_owned());
    let correlation =
        crate::correlation::get_correlation_snapshot_read_only_for_case(conn, case_root, &id)?;
    let data_sources = DataSourceRepo::new(conn).find_by_case(&id)?;
    let jobs = crate::job_service::get_jobs_from_db(conn)
        .map_err(|e| GovernanceError::Internal(e.to_string()))?;
    let report_count = ReportRepo::new(conn).count_by_case(case_id)?;

    let mut signals = GovernanceRuntimeSignalsDto {
        data_source_count: data_sources.len() as u32,
        hashed_data_source_count: 0,
        pending_hash_data_source_count: 0,
        warning_data_source_count: 0,
        running_job_count: 0,
        partial_job_count: 0,
        failed_job_count: 0,
        report_count,
        correlation_snapshot_available: true,
        correlation_lead_count: correlation.lead_count,
        correlation_high_confidence_lead_count: 0,
        correlation_review_lead_count: 0,
        correlation_cluster_count: correlation.cluster_count,
        correlation_rule_family_count: correlation.family_coverage.len() as u32,
        correlation_covered_family_count: 0,
        correlation_high_confidence_family_count: 0,
        correlation_family_coverage: correlation.family_coverage,
    };
    for source in data_sources {
        match source.provenance.hash_status {
            DataSourceHashStatus::Hashed => signals.hashed_data_source_count += 1,
            DataSourceHashStatus::Pending | DataSourceHashStatus::Unknown => {
                signals.pending_hash_data_source_count += 1;
            }
            _ => {}
        }
        signals.warning_data_source_count += u32::from(!source.provenance.warnings.is_empty());
    }
    for job in jobs {
        use domain::job_query::JobStatus;
        signals.running_job_count += u32::from(job.status == JobStatus::Running);
        signals.failed_job_count += u32::from(job.status == JobStatus::Failed);
        signals.partial_job_count += u32::from(job.partial);
    }
    for lead in &correlation.leads {
        signals.correlation_high_confidence_lead_count += u32::from(matches!(
            lead.confidence,
            CorrelationConfidence::Direct | CorrelationConfidence::Strong
        ));
        let needs_review = !lead.caveats.is_empty()
            || matches!(
                lead.confidence,
                CorrelationConfidence::Weak | CorrelationConfidence::Heuristic
            )
            || lead.provenance.iter().any(|item| {
                matches!(
                    item.guarantee_level,
                    VerificationGuaranteeLevelDto::Experimental
                        | VerificationGuaranteeLevelDto::NotGuaranteed
                )
            });
        signals.correlation_review_lead_count += u32::from(needs_review);
    }
    for family in &signals.correlation_family_coverage {
        signals.correlation_covered_family_count +=
            u32::from(family.status == CorrelationCoverageStatusDto::Covered);
        signals.correlation_high_confidence_family_count +=
            u32::from(family.high_confidence_lead_count > 0);
    }
    Ok(signals)
}

pub(crate) struct SecurityAuditSnapshot {
    pub(crate) audit_log_required: bool,
    pub(crate) audit_event_count: u32,
    pub(crate) sensitive_audit_event_count: u32,
    pub(crate) recent_audit_entries: Vec<SecurityAuditEntryDto>,
}

pub(crate) fn security_audit_snapshot(
    conn: &(impl CaseReadAccess + ?Sized),
    case_id: &str,
) -> Result<SecurityAuditSnapshot, GovernanceError> {
    let repo = AuditRepo::new(conn);
    let entries = repo.query(Some(case_id), None, 5, 0)?;
    let audit_event_count = repo.count(Some(case_id))? as u32;

    let recent_audit_entries = entries
        .iter()
        .map(|entry| SecurityAuditEntryDto {
            action: entry.action.clone(),
            resource_type: entry.resource_type.clone(),
            resource_id: entry.resource_id.clone(),
            created_at: entry.created_at.clone(),
            summary: audit_summary(entry),
            sensitive: is_sensitive_audit_entry(&entry.action),
        })
        .collect::<Vec<_>>();
    let sensitive_audit_event_count = recent_audit_entries
        .iter()
        .filter(|entry| entry.sensitive)
        .count() as u32;

    Ok(SecurityAuditSnapshot {
        audit_log_required: true,
        audit_event_count,
        sensitive_audit_event_count,
        recent_audit_entries,
    })
}

fn is_sensitive_audit_entry(action: &str) -> bool {
    matches!(
        action,
        "file.extract"
            | "mcp.connect"
            | "mcp.disconnect"
            | "mcp.test"
            | "mcp.resource.list"
            | "mcp.resource.read"
            | "mcp.tool.list"
            | "mcp.tool.call"
            | "mcp.prompt.list"
            | "mcp.prompt.get"
            | "report.export"
    )
}

fn audit_summary(entry: &persistence_sqlite::repositories::AuditLogEntry) -> Option<String> {
    let details: serde_json::Value = serde_json::from_str(&entry.details).ok()?;
    if let Some(status) = details.get("status").and_then(|value| value.as_str()) {
        if let Some(tool_name) = details.get("toolName").and_then(|value| value.as_str()) {
            return Some(format!("status={status}; toolName={tool_name}"));
        }
        if let Some(file_name) = details
            .get("destinationFileName")
            .and_then(|value| value.as_str())
        {
            return Some(format!("status={status}; destinationFileName={file_name}"));
        }
        return Some(format!("status={status}"));
    }
    if let Some(prompt_name) = details.get("promptName").and_then(|value| value.as_str()) {
        return Some(format!("promptName={prompt_name}"));
    }
    if let Some(server_id) = details.get("serverId").and_then(|value| value.as_str()) {
        return Some(format!("serverId={server_id}"));
    }
    None
}

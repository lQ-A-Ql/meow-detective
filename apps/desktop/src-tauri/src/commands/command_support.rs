#[cfg(feature = "emulation")]
use app_services::cases::{record_audit, AuditAction};
use transport::CommandError;

#[cfg(feature = "emulation")]
use crate::state::AppState;

mod query;
mod write;
pub(crate) use query::{run_bound_case_read_command, run_case_read_command};
pub(crate) use write::{run_active_case_command, run_bound_case_write_command};

#[cfg(feature = "emulation")]
#[derive(Clone, Copy, Debug)]
pub(crate) enum EmulationAuditEvent {
    Prepare,
    Launch,
    Release,
    Bypass,
    OsdataCleanup,
    LinuxBypass,
    EfiFallback,
    FsRepair,
}

#[cfg(feature = "emulation")]
impl EmulationAuditEvent {
    fn action(self) -> AuditAction {
        match self {
            Self::Prepare => AuditAction::EmulationPrepare,
            Self::Launch => AuditAction::EmulationLaunch,
            Self::Release => AuditAction::EmulationRelease,
            Self::Bypass => AuditAction::EmulationBypass,
            Self::OsdataCleanup => AuditAction::EmulationOsdataCleanup,
            Self::LinuxBypass => AuditAction::EmulationLinuxBypass,
            Self::EfiFallback => AuditAction::EmulationEfiFallback,
            Self::FsRepair => AuditAction::EmulationFsRepair,
        }
    }
}

#[cfg(feature = "emulation")]
/// Get the case ID from the active case (if any).
pub fn current_case_id(state: &AppState) -> Option<String> {
    state
        .current_case_meta()
        .ok()
        .flatten()
        .map(|meta| meta.id.0)
}

#[cfg(feature = "emulation")]
/// Write an audit log entry for the active case.
pub fn write_audit_log(
    state: &AppState,
    action: AuditAction,
    resource_id: Option<&str>,
    details: serde_json::Value,
) {
    if let Ok(conn) = state.get_connection() {
        let case_id = current_case_id(state);
        let _ = record_audit(
            conn.session(),
            case_id.as_deref(),
            "system",
            &action,
            resource_id,
            &details,
        );
    }
}

#[cfg(feature = "emulation")]
pub(crate) fn write_emulation_audit_log(
    active: &crate::state::ActiveCaseSnapshot,
    event: EmulationAuditEvent,
    session_id: &str,
    data_source_id: &str,
    emulation_state: &str,
) {
    let audit = app_services::cases::open_existing_case_db(&active.db_path()).and_then(|db| {
        record_audit(
            &db,
            Some(&active.case_id),
            "system",
            &event.action(),
            Some(session_id),
            &serde_json::json!({
                "sessionId": session_id,
                "dataSourceId": data_source_id,
                "state": emulation_state,
                "controlMode": "interactiveOnly",
            }),
        )
    });
    if let Err(error) = audit {
        tracing::warn!(%error, "Could not record emulation lifecycle audit");
    }
}

#[cfg(feature = "emulation")]
/// Bypass-style operations carry their own detail payload (partition,
/// account, outcome) instead of the session-state shape.
pub(crate) fn write_emulation_edit_audit_log(
    state: &AppState,
    event: EmulationAuditEvent,
    session_id: &str,
    data_source_id: &str,
    details: serde_json::Value,
) {
    let mut payload = serde_json::json!({
        "sessionId": session_id,
        "dataSourceId": data_source_id,
    });
    if let (Some(base), Some(extra)) = (payload.as_object_mut(), details.as_object()) {
        base.extend(extra.clone());
    }
    write_audit_log(state, event.action(), Some(session_id), payload);
}

pub(crate) fn persist_file_extract_audit(
    connection: &(impl app_services::cases::CaseWriteAccess + ?Sized),
    case_id: Option<&str>,
    file_id: &str,
    details: serde_json::Value,
) -> Result<(), CommandError> {
    app_services::evidence::EvidenceService::record_extraction_audit(
        connection, case_id, file_id, &details,
    )
    .map_err(CommandError::from_typed_service_error)
}

#[cfg(test)]
#[path = "../../tests/unit/commands/command_support.rs"]
mod tests;

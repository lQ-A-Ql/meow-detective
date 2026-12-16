use persistence_sqlite::repositories::AuditAction;
use persistence_sqlite::repositories::AuditRepo;
use transport::CommandError;

use crate::state::AppState;

mod query;
mod write;
pub(crate) use query::{
    run_bound_case_read_command, run_case_read_command, run_optional_case_read_command,
};
pub(crate) use write::{run_active_case_command, run_bound_case_write_command};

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

/// Get a fresh connection to the active case's database.
pub(crate) fn get_case_connection(
    state: &AppState,
) -> Result<crate::state::case_database::CaseWriteConnection, CommandError> {
    state.get_connection()
}

pub(crate) fn get_case_read_connection(
    state: &AppState,
) -> Result<crate::state::case_database::CaseReadConnection, CommandError> {
    state.get_read_connection()
}

/// Get the case ID from the active case (if any).
pub fn current_case_id(state: &AppState) -> Option<String> {
    state
        .current_case_meta()
        .ok()
        .flatten()
        .map(|meta| meta.id.0)
}

/// Write an audit log entry for the active case.
pub fn write_audit_log(
    state: &AppState,
    action: AuditAction,
    resource_id: Option<&str>,
    details: serde_json::Value,
) {
    let details_str = serde_json::to_string(&details).unwrap_or_else(|_| "{}".to_string());
    if let Ok(conn) = state.get_connection() {
        let case_id = current_case_id(state);
        let _ = AuditRepo::new(conn.session()).log(
            case_id.as_deref(),
            "system",
            &action,
            resource_id,
            &details_str,
        );
    }
}

pub(crate) fn write_emulation_audit_log(
    state: &AppState,
    event: EmulationAuditEvent,
    session_id: &str,
    data_source_id: &str,
    emulation_state: &str,
) {
    write_audit_log(
        state,
        event.action(),
        Some(session_id),
        serde_json::json!({
            "sessionId": session_id,
            "dataSourceId": data_source_id,
            "state": emulation_state,
            "controlMode": "interactiveOnly",
        }),
    );
}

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
    connection: &(impl persistence_sqlite::CaseWriteAccess + ?Sized),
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

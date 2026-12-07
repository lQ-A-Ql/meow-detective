use std::path::PathBuf;

use persistence_sqlite::repositories::audit_repo::{AuditAction, AuditRepo};
use transport::CommandError;

use crate::state::AppState;

mod query;
mod write;
pub(crate) use query::{
    run_bound_case_read_command, run_case_read_command, run_optional_case_read_command,
};
pub(crate) use write::run_bound_case_write_command;

#[derive(Clone, Debug)]
pub(crate) struct ActiveCaseSnapshot {
    pub case_id: String,
    pub session_id: String,
    pub case_root: PathBuf,
    pub meta: domain::CaseMeta,
    pub(crate) _access: crate::state::case_database::CaseAccess,
}

impl ActiveCaseSnapshot {
    pub(crate) fn db_path(&self) -> PathBuf {
        self.case_root.join("app.db")
    }
}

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

pub(crate) fn snapshot_active_case(
    state: &AppState,
) -> Result<Option<ActiveCaseSnapshot>, CommandError> {
    let access = state.case_access()?;
    let guard = state
        .active_case
        .lock()
        .map_err(|e| CommandError::from_lock_error("Case", e))?;

    Ok(guard.as_ref().map(|active| ActiveCaseSnapshot {
        case_id: active.meta.id.0.clone(),
        session_id: active.session_id.clone(),
        case_root: active.case_root.clone(),
        meta: active.meta.clone(),
        _access: access.clone(),
    }))
}

pub(crate) fn require_active_case(state: &AppState) -> Result<ActiveCaseSnapshot, CommandError> {
    snapshot_active_case(state)?.ok_or_else(CommandError::no_active_case)
}

pub(crate) fn require_case(
    state: &AppState,
    case_id: &str,
) -> Result<ActiveCaseSnapshot, CommandError> {
    if case_id.trim().is_empty() {
        return Err(CommandError::invalid_input("caseId is required"));
    }
    let snapshot = require_active_case(state)?;
    if snapshot.case_id != case_id {
        return Err(CommandError::conflict("Case context changed"));
    }
    Ok(snapshot)
}

/// Get a fresh connection to the active case's database.
pub(crate) fn get_case_connection(
    state: &AppState,
) -> Result<crate::state::case_database::CaseWriteConnection, CommandError> {
    state.get_connection().map_err(|error| {
        if error.contains("No active case") {
            CommandError::no_active_case()
        } else {
            CommandError::from_service_error(error)
        }
    })
}

pub(crate) fn get_case_read_connection(
    state: &AppState,
) -> Result<crate::state::case_database::CaseReadConnection, CommandError> {
    state.get_read_connection().map_err(|error| {
        if error.contains("No active case") {
            CommandError::no_active_case()
        } else {
            CommandError::from_service_error(error)
        }
    })
}

/// Get the case ID from the active case (if any).
/// Get the case ID from the active case (if any).
pub fn current_case_id(state: &AppState) -> Option<String> {
    state
        .active_case
        .lock()
        .ok()
        .and_then(|guard| guard.as_ref().map(|active| active.meta.id.0.clone()))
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
        let _ = AuditRepo::new(&conn).log(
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

#[cfg(test)]
#[path = "../../tests/unit/commands/command_support.rs"]
mod tests;

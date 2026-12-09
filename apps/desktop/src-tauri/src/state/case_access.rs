use std::path::PathBuf;

use source_kernel::active_case::ActiveCase;
use transport::CommandError;

use super::{case_database::CaseAccess, AppState};

#[derive(Clone, Debug)]
pub(crate) struct ActiveCaseSnapshot {
    pub case_id: String,
    pub session_id: String,
    pub case_root: PathBuf,
    pub meta: domain::CaseMeta,
    pub(crate) _access: CaseAccess,
}

impl ActiveCaseSnapshot {
    pub(crate) fn db_path(&self) -> PathBuf {
        self.case_root.join("app.db")
    }
}

pub(crate) fn snapshot_active_case(
    state: &AppState,
) -> Result<Option<ActiveCaseSnapshot>, CommandError> {
    let access = state.case_access()?;
    let guard = state
        .active_case
        .lock()
        .map_err(|error| CommandError::from_lock_error("Case", error))?;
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

impl AppState {
    pub(crate) fn with_active_case<T>(
        &self,
        expected: &ActiveCaseSnapshot,
        operation: impl FnOnce(&ActiveCase) -> Result<T, CommandError>,
    ) -> Result<T, CommandError> {
        let active = self
            .active_case
            .lock()
            .map_err(|error| CommandError::from_lock_error("Case", error))?;
        let active = active.as_ref().ok_or_else(CommandError::no_active_case)?;
        if active.meta.id.0 != expected.case_id || active.session_id != expected.session_id {
            return Err(CommandError::conflict("Case context changed"));
        }
        operation(active)
    }

    pub(crate) fn current_case_meta(&self) -> Result<Option<domain::CaseMeta>, CommandError> {
        let active = self
            .active_case
            .lock()
            .map_err(|error| CommandError::from_lock_error("Case", error))?;
        Ok(active.as_ref().map(|active| active.meta.clone()))
    }
}

#[cfg(test)]
#[path = "../../tests/unit/state/case_access.rs"]
mod tests;

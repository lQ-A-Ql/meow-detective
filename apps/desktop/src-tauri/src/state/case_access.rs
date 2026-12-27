use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};

use app_services::cases::ActiveCase;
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
    state.case_session_reader().snapshot()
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

/// Read-only admission view for HTTP ingress. A captured identity does not
/// pin a case across the protocol request; tool execution rechecks its session.
#[derive(Clone)]
pub(crate) struct CaseSessionReader {
    active_case: Arc<Mutex<Option<ActiveCase>>>,
    lifecycle: Arc<tokio::sync::RwLock<()>>,
    pub(super) read_pool: super::case_database::SharedCaseReadPool,
}

impl CaseSessionReader {
    pub(crate) fn snapshot(&self) -> Result<Option<ActiveCaseSnapshot>, CommandError> {
        let access = self
            .lifecycle
            .clone()
            .try_read_owned()
            .map(Arc::new)
            .map_err(|_| CommandError::conflict("Case lifecycle transition is in progress"))?;
        let active = self
            .active_case
            .lock()
            .map_err(|error| CommandError::from_lock_error("Case", error))?;
        Ok(active.as_ref().map(|case| ActiveCaseSnapshot {
            case_id: case.meta.id.0.clone(),
            session_id: case.session_id.clone(),
            case_root: case.case_root.clone(),
            meta: case.meta.clone(),
            _access: access,
        }))
    }

    pub(crate) fn current(&self) -> Result<Option<(String, String)>, CommandError> {
        let _access = self
            .lifecycle
            .try_read()
            .map_err(|_| CommandError::conflict("Case lifecycle transition is in progress"))?;
        let active = self
            .active_case
            .lock()
            .map_err(|error| CommandError::from_lock_error("Case", error))?;
        Ok(active
            .as_ref()
            .map(|case| (case.meta.id.0.clone(), case.session_id.clone())))
    }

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
}

impl AppState {
    pub(crate) fn case_session_reader(&self) -> CaseSessionReader {
        CaseSessionReader {
            active_case: self.active_case.clone(),
            lifecycle: self.case_lifecycle.clone(),
            read_pool: self.read_pool.clone(),
        }
    }

    pub(crate) fn with_active_case<T>(
        &self,
        expected: &ActiveCaseSnapshot,
        operation: impl FnOnce(&ActiveCase) -> Result<T, CommandError>,
    ) -> Result<T, CommandError> {
        self.case_session_reader()
            .with_active_case(expected, operation)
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

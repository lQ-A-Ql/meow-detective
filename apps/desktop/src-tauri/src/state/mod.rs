mod app_state;
mod bitlocker_dictionary;
mod case_access;
mod case_database;
mod case_lifecycle;
mod evidence_resources;
mod hex_search;
mod host_resources;
mod run_resources;
mod task_manager;

pub use app_state::AppState;
pub use bitlocker_dictionary::BitLockerDictionaryAttackRegistry;
pub(crate) use case_access::{
    require_active_case, require_case, snapshot_active_case, ActiveCaseSnapshot,
};
pub(crate) use case_database::CaseAccess;
pub use case_database::{CaseReadConnection, CaseWriteConnection};
pub(crate) use case_lifecycle::{
    active_case_identity, close_case_lifecycle as close, create_case_lifecycle as create,
    delete_case_lifecycle as delete, delete_source_lifecycle as delete_source,
    open_case_lifecycle as open, read_recent_cases, require_case_identity, same_path,
    save_recent_cases, RecentCase,
};
#[cfg(test)]
pub(crate) use case_lifecycle::{
    begin_active_case_transition, clear_active_case_if_matches, current_case_summary,
    recent_cases_path, remember_recent_case,
};
pub use hex_search::{
    HexSearchAdmission, HexSearchJobRegistry, MAX_ACTIVE_HEX_SEARCHES, MAX_HEX_SEARCH_JOBS,
};
pub use task_manager::{
    TaskManager, TaskRegistrationError, TaskResult, TaskScope, UpdateTaskGuard,
};

#[cfg(test)]
#[path = "../../tests/unit/state/app_state_fixture.rs"]
mod tests;

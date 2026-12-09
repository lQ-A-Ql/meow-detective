mod app_state;
pub mod bitlocker_dictionary;
pub(crate) mod case_access;
pub(crate) mod case_database;
pub(crate) mod case_lifecycle;
mod evidence_resources;
pub mod hex_search;
mod host_resources;
mod run_resources;
pub mod task_manager;

pub use app_state::AppState;
pub use bitlocker_dictionary::BitLockerDictionaryAttackRegistry;
pub use hex_search::HexSearchJobRegistry;
pub use task_manager::{TaskManager, TaskRegistrationError, TaskScope};

#[cfg(test)]
#[path = "../../tests/unit/state/app_state_fixture.rs"]
mod tests;

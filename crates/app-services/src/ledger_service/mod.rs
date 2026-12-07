//! Read, verify, and seal the local forensic ledger.

pub mod error;
mod model;
mod operations;
mod snapshot;
pub use model::{LedgerPageRequest, LedgerSnapshot};
pub use snapshot::LedgerService;

pub use error::LedgerServiceError;
pub use operations::{get_proof, seal_next_batch};

#[cfg(test)]
#[path = "../../tests/unit/ledger_service/mod.rs"]
mod tests;

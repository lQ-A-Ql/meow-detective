#![cfg_attr(not(test), deny(clippy::unwrap_used))]

pub(crate) mod atomic;
pub(crate) mod connection;
#[cfg(feature = "test-fixtures")]
pub mod investigation_steps;
pub(crate) mod migrations;
pub(crate) mod read_operation;
pub(crate) mod read_pool;
pub mod repositories;
mod session;
pub(crate) mod sql_builder;
pub(crate) mod util;

#[cfg(feature = "test-fixtures")]
#[allow(clippy::unwrap_used)]
pub mod test_fixtures;

pub use connection::{
    ensure_sqlite_runtime_configured, reclaim_idle_memory, DbError, DbErrorCategory, DbResult,
};
pub use migrations::runner;
pub use read_operation::{ensure_active, read_busy, ReadCancellation, ReadScope, ReadStopReason};
pub use read_pool::ReadOnlyDbPool;
pub use session::{
    CaseAccessMode, CaseInterruptHandle, CaseReadAccess, CaseReadSession, CaseReadSnapshot,
    CaseReadView, CaseWriteAccess, CaseWriteMode, CaseWriteSession, CaseWriteTx, FenceState,
    FenceToken, ReadOnly, ReadWrite,
};
pub use util::parse_datetime;

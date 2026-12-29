#![cfg_attr(not(test), deny(clippy::unwrap_used))]

pub mod analysis_results;
pub mod control;
mod detail;
pub(crate) mod directory_queue;
mod error;
mod lineage_archive;
pub use lineage_archive::{
    inclusion_proof as lineage_archive_inclusion_proof,
    install_reader as install_lineage_archive_reader, ArchiveWriter, InclusionProof,
    ARCHIVE_HISTORY_FILTER_BYTES,
};
pub(crate) mod migrations;
pub mod publication;
pub mod recovery_spool;
pub mod repositories;
pub mod runtime;
mod session;
pub mod staging;
pub mod store;
#[cfg(feature = "test-fixtures")]
#[allow(clippy::unwrap_used)]
pub mod test_fixtures;

pub use error::{Result, SourceError};
pub use persistence_fjall::instrumentation;
pub use session::{
    ReadOnly, ReadWrite, SourceAccessMode, SourceInterruptHandle, SourceReadAccess, SourceReadRef,
    SourceReadSession, SourceReadSnapshot, SourceReadView, SourceWriteAccess, SourceWriteMode,
    SourceWriteSession, SourceWriteTx,
};

#[cfg(test)]
#[path = "../tests/unit/mod.rs"]
mod tests;

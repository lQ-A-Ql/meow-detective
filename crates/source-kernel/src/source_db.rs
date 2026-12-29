mod fjall_projection;
mod opening;
mod ready;

pub use crate::active_case::ActiveCase;
#[cfg(feature = "test-fixtures")]
pub use crate::connection::open_case_db;
pub use crate::connection::{
    case_db_path, open_existing_case_db, open_existing_case_read_only, CASE_DB_FILE_NAME,
};
#[cfg(feature = "test-fixtures")]
pub use fjall_projection::ready_source_artifact_count;
pub use fjall_projection::{
    ready_source_catalog_count, ready_source_counts, SourceProjectionCounts,
};
pub use opening::{ready_data_sources, verified_ready_sources};
pub use ready::open_catalog_recovery_source_by_id;
pub use ready::{
    open_ready_source_by_id, open_ready_source_read_only_by_id, open_reconstruction_source_by_id,
    open_reconstruction_source_for_write_by_id, ready_source_reads, resolve_ready_source_platform,
    ReadySourceConnection, ReadySourceError, ReconstructionSourceConnection,
    SourceConnectionManager,
};
#[cfg(feature = "test-fixtures")]
pub use ready::{open_ready_source_connections, open_ready_source_connections_read_only};

#[cfg(test)]
#[path = "../tests/unit/source_db.rs"]
mod tests;

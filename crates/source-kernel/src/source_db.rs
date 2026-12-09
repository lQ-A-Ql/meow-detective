mod fjall_projection;
mod opening;
mod ready;

pub use fjall_projection::{
    ready_source_artifact_count, ready_source_catalog_count, ready_source_counts,
    ready_source_timeline_count, SourceProjectionCounts,
};
pub use opening::ready_data_sources;
pub use ready::open_catalog_recovery_source_by_id;
pub use ready::{
    open_ready_source_by_id, open_ready_source_connections,
    open_ready_source_connections_read_only, open_ready_source_read_only_by_id,
    open_reconstruction_source_by_id, open_reconstruction_source_for_write_by_id,
    resolve_ready_source_platform, ReadySourceConnection, ReadySourceError,
    ReconstructionSourceConnection, SourceConnectionManager,
};

#[cfg(test)]
#[path = "../tests/unit/source_db.rs"]
mod tests;

//! Publishes native execution facts through the existing lineage repository.

mod analysis;
mod definition;
mod encoded_fact;
mod error;
mod investigation;
mod manifest;
mod namespace;
mod native;
mod native_mapping;
mod native_members;
mod native_observations;
mod origin;
mod page_prefetch;
mod page_storage;
mod page_writer;
mod pages;
mod pending;
mod preparation;
mod projection;
mod projection_pipeline;
mod publication;
mod range;
mod range_trace;
mod record_batch;
mod recovery;
mod recovery_manifest;
mod recovery_state;
mod restore;
mod source_metadata;
mod timeline;
mod timeline_batch;
mod topology;
mod topology_projection;

pub use error::LineagePublicationError;
pub use manifest::LineageCheckpoint;
pub use pages::{
    LineageBinding, LineageManifest, LineageOrigin, LineagePageCursor, LineageVerification,
};
pub(crate) use pending::RecoveryCursor;
pub use pending::{recover_pending_for_run, RunLineageRecoveryReport};
pub(crate) use preparation::worker_resources;
pub use preparation::{prepare, PreparedLineage};
pub(crate) use projection::drain_in_session;
pub use projection::{drain, LineageDrainReport};
pub use publication::stage_in_transaction;
pub use recovery::{recover, RecoveredLineage};
pub use recovery_manifest::checkpoint_for_intent;
pub const NATIVE_LINEAGE_PROJECTION: &str = manifest::PROJECTION;

pub type LineagePublicationResult<T> = Result<T, LineagePublicationError>;

pub(crate) fn projection_now_ms() -> LineagePublicationResult<u64> {
    u64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(std::io::Error::other)?
            .as_millis(),
    )
    .map_err(|_| LineagePublicationError::Binding)
}

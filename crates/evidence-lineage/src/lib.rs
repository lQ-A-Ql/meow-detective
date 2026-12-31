//! Evidence facts, verified read traces, atomic staging and projection recovery.

pub mod definition;
mod encoded_fact;
mod error;
mod investigation;
mod manifest;
pub mod native_read_trace;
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
mod timeline;
mod timeline_batch;
mod topology_facts;
mod topology_projection;

pub use encoded_fact::EncodedLineageFact;
pub use error::LineagePublicationError;
pub use manifest::LineageCheckpoint;
pub use pages::{
    LineageBinding, LineageManifest, LineageOrigin, LineagePageCursor, LineageVerification,
};
pub use pending::{recover_pending_for_run, RecoveryCursor, RunLineageRecoveryReport};
pub use preparation::{LineagePreparation, PreparedLineage};
pub use projection::{drain, drain_in_session, LineageDrainReport};
pub use publication::stage_in_transaction;
pub use range_trace::verification as range_verification;
pub use record_batch::prepare as prepare_records;
pub use recovery::{recover, RecoveredLineage};
pub use recovery_manifest::checkpoint_for_intent;
pub use timeline::prepare as prepare_timeline;
pub use topology_facts::{SourceTopologyFacts, TopologyAssertionRecord};

pub const NATIVE_LINEAGE_PROJECTION: &str = manifest::PROJECTION;
pub const NATIVE_PROCESSING_ADAPTER: &str = "native-processing";
pub const NATIVE_TOPOLOGY_ADAPTER: &str = "native-topology";

pub type LineagePublicationResult<T> = Result<T, LineagePublicationError>;

pub fn projection_now_ms() -> LineagePublicationResult<u64> {
    u64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(std::io::Error::other)?
            .as_millis(),
    )
    .map_err(|_| LineagePublicationError::Binding)
}

//! Convert runtime outputs into evidence facts at the activity boundary.

mod analysis;
mod namespace;
mod native;
mod native_mapping;
mod native_members;
mod native_observations;
mod origin;
mod preparation;
mod source_metadata;
mod topology;
use ::evidence_lineage::definition;
pub use ::evidence_lineage::{
    checkpoint_for_intent, drain, recover, recover_pending_for_run, LineageBinding,
    LineageCheckpoint, LineageDrainReport, LineageManifest, LineageOrigin, LineagePageCursor,
    LineagePublicationError, LineagePublicationResult, LineageVerification, PreparedLineage,
    RecoveredLineage, RunLineageRecoveryReport, NATIVE_LINEAGE_PROJECTION,
};
pub(crate) use ::evidence_lineage::{projection_now_ms, RecoveryCursor};
pub use preparation::prepare;
pub(crate) use preparation::worker_resources;

pub fn stage_in_transaction(
    transaction: &persistence_sqlite::CaseWriteTx<'_>,
    owner: &domain::structure::RunOwner,
    activity: &crate::structure_runtime::ActivityDefinition,
    output: &crate::structure_runtime::ActivityOutput,
    prepared: &PreparedLineage,
) -> LineagePublicationResult<LineageCheckpoint> {
    ::evidence_lineage::stage_in_transaction(
        transaction,
        owner,
        &activity
            .key()
            .map_err(|_| LineagePublicationError::Binding)?,
        &activity
            .definition_digest()
            .map_err(|_| LineagePublicationError::Binding)?,
        output.proof.id(),
        prepared,
    )
}

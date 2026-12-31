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
use evidence_lineage::{
    definition, LineageBinding, LineageCheckpoint, LineageOrigin, LineagePublicationError,
    LineagePublicationResult, LineageVerification, PreparedLineage,
};
pub(crate) use preparation::{prepare, worker_resources};

pub(crate) fn stage_in_transaction(
    transaction: &persistence_sqlite::CaseWriteTx<'_>,
    owner: &domain::structure::RunOwner,
    activity: &crate::structure_runtime::ActivityDefinition,
    output: &crate::structure_runtime::ActivityOutput,
    prepared: &PreparedLineage,
) -> LineagePublicationResult<LineageCheckpoint> {
    evidence_lineage::stage_in_transaction(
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

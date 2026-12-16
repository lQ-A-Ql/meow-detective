use std::{path::Path, sync::atomic::AtomicBool};

use domain::structure::{RunOwner, StructureResourcePolicy};
use persistence_sqlite::repositories::EvidenceLineageRepo;
use persistence_sqlite::repositories::ProjectionIntent;
use persistence_sqlite::repositories::ProjectionState;

use super::{
    manifest, recovery::RecoveredLineage, LineagePublicationError, LineagePublicationResult,
};

pub(super) fn restore_intent(
    connection: &mut persistence_sqlite::CaseWriteSession,
    root: &Path,
    owner: &RunOwner,
    intent: &ProjectionIntent,
    policy: &StructureResourcePolicy,
    cancel: &AtomicBool,
) -> LineagePublicationResult<Result<RecoveredLineage, super::LineageBinding>> {
    let resolved = super::recovery_manifest::load(connection, &intent.case_id, &intent.intent_id)?;
    if &resolved.intent != intent {
        return Err(LineagePublicationError::Binding);
    }
    if intent.projection == manifest::INVESTIGATION {
        let native = resolved.identity.checkpoint(manifest::PROJECTION)?;
        if EvidenceLineageRepo::new(connection)
            .projection_intent(&intent.case_id, &native.intent_id)?
            .is_none_or(|intent| intent.state != ProjectionState::Completed)
        {
            return Err(LineagePublicationError::Binding);
        }
    }
    if !super::recovery_state::prepare(
        connection,
        owner,
        &resolved.intent,
        &resolved.manifest,
        super::projection::now_ms()?,
    )? {
        return Ok(Err(resolved.manifest.binding));
    }
    super::recovery::recover_resolved(connection, root, resolved, policy, cancel).map(Ok)
}

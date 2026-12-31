use persistence_sqlite::repositories::EvidenceLineageRepo;
use persistence_sqlite::repositories::ProjectionIntent;

use super::{
    manifest::{self, LineageCheckpoint},
    LineageManifest, LineagePublicationError, LineagePublicationResult,
};

pub fn checkpoint_for_intent(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_id: &str,
    intent_id: &str,
) -> LineagePublicationResult<LineageCheckpoint> {
    Ok(load(connection, case_id, intent_id)?.checkpoint)
}

pub(super) struct ResolvedManifest {
    pub checkpoint: LineageCheckpoint,
    pub manifest: LineageManifest,
    pub identity: manifest::ManifestIdentity,
    pub intent: ProjectionIntent,
}

pub(super) fn load(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_id: &str,
    intent_id: &str,
) -> LineagePublicationResult<ResolvedManifest> {
    let repository = EvidenceLineageRepo::new(connection);
    let intent = repository
        .projection_intent(case_id, intent_id)?
        .ok_or(LineagePublicationError::Binding)?;
    if !matches!(
        intent.projection.as_str(),
        manifest::PROJECTION | manifest::INVESTIGATION
    ) {
        return Err(LineagePublicationError::Binding);
    }
    let record = repository
        .version(case_id, &intent.assertion_version_id)?
        .ok_or(LineagePublicationError::Binding)?;
    let manifest: LineageManifest =
        serde_json::from_value(record.version.definition().payload["manifest"].clone())?;
    let identity = manifest::ManifestIdentity::new(&manifest)?;
    let checkpoint = identity.checkpoint(&intent.projection)?;
    if checkpoint.case_id != case_id
        || checkpoint.intent_id != intent_id
        || checkpoint.assertion_version_id != intent.assertion_version_id
        || record.version != identity.version
        || record.relation != domain::evidence_lineage::LineageRelationKind::Observation
        || intent.progress.completed_items > manifest.page_count
        || intent.manifest_sha256 != identity.publication_sha256
        || (intent.progress.completed_items == 0 && intent.progress.cursor.is_some())
    {
        return Err(LineagePublicationError::Binding);
    }
    let execution = identity.execution(&manifest)?;
    if repository.execution_link(case_id, execution.id())?.as_ref() != Some(&execution) {
        return Err(LineagePublicationError::Binding);
    }
    Ok(ResolvedManifest {
        checkpoint,
        manifest,
        identity,
        intent,
    })
}

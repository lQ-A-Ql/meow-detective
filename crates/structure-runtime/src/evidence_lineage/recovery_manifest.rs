use persistence_sqlite::repositories::evidence_lineage_repo::{
    EvidenceLineageRepo, ProjectionIntent,
};

use super::{
    manifest::{self, LineageCheckpoint},
    LineageManifest, LineagePublicationError, LineagePublicationResult,
};

pub fn checkpoint_for_intent(
    connection: &rusqlite::Connection,
    case_id: &str,
    intent_id: &str,
) -> LineagePublicationResult<LineageCheckpoint> {
    Ok(load(connection, case_id, intent_id)?.0)
}

pub(super) fn load(
    connection: &rusqlite::Connection,
    case_id: &str,
    intent_id: &str,
) -> LineagePublicationResult<(LineageCheckpoint, LineageManifest, ProjectionIntent)> {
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
    let checkpoint = manifest::checkpoint_for_projection(&manifest, &intent.projection)?;
    if checkpoint.case_id != case_id
        || checkpoint.intent_id != intent_id
        || checkpoint.assertion_version_id != intent.assertion_version_id
        || record.version != manifest::assertion(&manifest)?
        || intent.progress.completed_items > manifest.page_count
        || intent.manifest_sha256
            != domain::structure::canonical_identity_digest(
                "evidence-lineage-publication-manifest-v1",
                &(&record.version, record.relation),
            )?
        || (intent.progress.completed_items == 0 && intent.progress.cursor.is_some())
    {
        return Err(LineagePublicationError::Binding);
    }
    let execution = manifest::execution(&manifest)?;
    if repository.execution_link(case_id, execution.id())?.as_ref() != Some(&execution) {
        return Err(LineagePublicationError::Binding);
    }
    Ok((checkpoint, manifest, intent))
}

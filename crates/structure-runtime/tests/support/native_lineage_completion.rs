use crate::evidence_lineage::{checkpoint_for_intent, LineageCheckpoint, LineageManifest};
use domain::structure::RunOwner;
use persistence_sqlite::repositories::{
    evidence_lineage_repo::EvidenceLineageRepo, structure_run_repo::StructureRunRepo,
};

pub fn assert_completed_projection(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    owner: &RunOwner,
    work_key: &str,
    receipt_id: &str,
    expected_facts: u64,
) -> LineageManifest {
    let saved = StructureRunRepo::new(connection)
        .latest_checkpoint(&owner.key, &owner.attempt_id, work_key)
        .unwrap()
        .unwrap();
    let checkpoint: LineageCheckpoint = serde_json::from_value(saved.payload).unwrap();
    assert_eq!(
        saved.checkpoint_id,
        format!("lineage:{}", checkpoint.intent_id)
    );
    assert_eq!(
        checkpoint_for_intent(connection, &owner.key.case_id, &checkpoint.intent_id).unwrap(),
        checkpoint
    );
    let repository = EvidenceLineageRepo::new(connection);
    let intent = repository
        .projection_intent(&owner.key.case_id, &checkpoint.intent_id)
        .unwrap()
        .unwrap();
    assert_eq!(
        intent.state,
        persistence_sqlite::repositories::evidence_lineage_repo::ProjectionState::Completed
    );
    let version = repository
        .version(&owner.key.case_id, &checkpoint.assertion_version_id)
        .unwrap()
        .unwrap()
        .version;
    let manifest: LineageManifest =
        serde_json::from_value(version.definition().payload["manifest"].clone()).unwrap();
    assert_eq!(manifest.binding.owner, *owner);
    assert_eq!(manifest.binding.work_key, work_key);
    assert_eq!(manifest.binding.receipt.id(), receipt_id);
    assert_eq!(manifest.fact_count, expected_facts);
    assert!(manifest.page_count > 1);
    assert_eq!(intent.progress.completed_items, manifest.page_count);
    assert!(intent.progress.cursor.is_none());
    manifest
}

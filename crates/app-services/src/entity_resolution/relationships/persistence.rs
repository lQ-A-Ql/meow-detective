use persistence_sqlite::repositories as entity_repo;
use persistence_sqlite::{CaseWriteAccess, CaseWriteSession};

use super::model::EntityRelationship;
use crate::entity_resolution::EntityResolutionError;

pub(super) fn persist_relationships(
    conn: &mut CaseWriteSession,
    case_id: &str,
    relationships: &[EntityRelationship],
) -> Result<u64, EntityResolutionError> {
    if relationships.is_empty() {
        return Ok(0);
    }
    conn.with_immediate_tx(|transaction| {
        let mut count = 0;
        for relationship in relationships
            .iter()
            .filter(|relationship| relationship.case_id == case_id)
        {
            persist_relationship(&transaction, relationship)?;
            count += 1;
        }
        Ok(count)
    })
}

fn persist_relationship(
    conn: &(impl CaseWriteAccess + ?Sized),
    relationship: &EntityRelationship,
) -> Result<(), EntityResolutionError> {
    let edge_json = serde_json::to_string(&relationship.evidence_edge_ids)?;
    entity_repo::upsert_entity_relationship(
        conn,
        &relationship.id,
        &relationship.case_id,
        &relationship.source_entity_id,
        &relationship.target_entity_id,
        relationship.relationship_type.as_db_str(),
        relationship.confidence,
        &edge_json,
        &relationship.created_at,
    )
    .map_err(|error| {
        EntityResolutionError::Other(format!(
            "failed to insert relationship {}: {error}",
            relationship.id
        ))
    })
}

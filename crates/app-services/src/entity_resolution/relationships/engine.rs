use persistence_sqlite::CaseReadAccess;

use super::super::EntityResolutionError;
use super::model::EntityRelationship;
use super::{inference, persistence};

/// Infers and persists semantic relationships between entities.
pub struct EntityRelationshipEngine;

impl EntityRelationshipEngine {
    pub fn infer_relationships(
        conn: &(impl CaseReadAccess + ?Sized),
        case_id: &str,
    ) -> Result<Vec<EntityRelationship>, EntityResolutionError> {
        inference::infer_relationships(conn, case_id)
    }

    pub fn persist_relationships(
        conn: &mut persistence_sqlite::CaseWriteSession,
        case_id: &str,
        relationships: &[EntityRelationship],
    ) -> Result<u64, EntityResolutionError> {
        persistence::persist_relationships(conn, case_id, relationships)
    }
}

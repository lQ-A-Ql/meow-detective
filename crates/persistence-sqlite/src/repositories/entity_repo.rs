//! Repository for entity extraction and resolution tables.
//!
//! Covers:
//! - `entity_index` — normalized+hashed entity values for deduplication.
//! - `entity_merge_log` — audit trail of entity merge operations.
//! - `resolved_entities` — denormalised resolved entity lookup.
//! - `entity_relationships` — inferred semantic relationships between entities.
//! - Entity-related graph operations (delete entity nodes, edge repointing).

mod query;
pub use query::{relationship_candidates, RelationshipCandidate, RelationshipPattern};

use crate::connection::DbResult;
use rusqlite::params;

// ── Entity merge operations ───────────────────────────────────────────

/// Repoint outgoing edges from one node to another within a case.
pub fn repoint_outgoing_edges(
    access: &(impl crate::CaseWriteAccess + ?Sized),
    kept_id: &str,
    merged_id: &str,
    case_id: &str,
) -> DbResult<()> {
    let conn = crate::session::write_conn(access);
    conn.execute(
        "UPDATE graph_edges SET source_id = ?1
         WHERE source_id = ?2 AND case_id = ?3",
        params![kept_id, merged_id, case_id],
    )?;
    Ok(())
}

/// Repoint incoming edges from one node to another within a case.
pub fn repoint_incoming_edges(
    access: &(impl crate::CaseWriteAccess + ?Sized),
    kept_id: &str,
    merged_id: &str,
    case_id: &str,
) -> DbResult<()> {
    let conn = crate::session::write_conn(access);
    conn.execute(
        "UPDATE graph_edges SET target_id = ?1
         WHERE target_id = ?2 AND case_id = ?3",
        params![kept_id, merged_id, case_id],
    )?;
    Ok(())
}

/// Delete a single graph node by id and case_id.
pub fn delete_graph_node(
    access: &(impl crate::CaseWriteAccess + ?Sized),
    node_id: &str,
    case_id: &str,
) -> DbResult<()> {
    let conn = crate::session::write_conn(access);
    conn.execute(
        "DELETE FROM graph_nodes WHERE id = ?1 AND case_id = ?2",
        params![node_id, case_id],
    )?;
    Ok(())
}

/// Insert a merge log entry.
pub fn insert_merge_log(
    access: &(impl crate::CaseWriteAccess + ?Sized),
    merge_id: &str,
    case_id: &str,
    kept_entity_id: &str,
    merged_entity_id: &str,
    confidence: f64,
    merged_at: &str,
) -> DbResult<()> {
    let conn = crate::session::write_conn(access);
    conn.execute(
        "INSERT INTO entity_merge_log
         (merge_id, case_id, kept_entity_id, merged_entity_id,
          confidence, merged_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            merge_id,
            case_id,
            kept_entity_id,
            merged_entity_id,
            confidence,
            merged_at
        ],
    )?;
    Ok(())
}

// ── Resolved entities ───────────────────────────────────────────────

/// Upsert a resolved entity into the denormalized lookup table.
#[allow(clippy::too_many_arguments)]
pub fn upsert_resolved_entity(
    access: &(impl crate::CaseWriteAccess + ?Sized),
    id: &str,
    case_id: &str,
    entity_type: &str,
    canonical_value: &str,
    source_count: u64,
    confidence: f64,
    attributes_json: &str,
) -> DbResult<()> {
    let conn = crate::session::write_conn(access);
    conn.execute(
        "INSERT OR REPLACE INTO resolved_entities
         (id, case_id, entity_type, canonical_value, source_count,
          confidence, attributes_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            id,
            case_id,
            entity_type,
            canonical_value,
            source_count as i64,
            confidence,
            attributes_json
        ],
    )?;
    Ok(())
}

// ── Entity relationships ─────────────────────────────────────────────

/// Insert or replace an entity relationship row.
#[allow(clippy::too_many_arguments)]
pub fn upsert_entity_relationship(
    access: &(impl crate::CaseWriteAccess + ?Sized),
    id: &str,
    case_id: &str,
    source_entity_id: &str,
    target_entity_id: &str,
    relationship_type: &str,
    confidence: f64,
    evidence_edge_ids_json: &str,
    created_at: &str,
) -> DbResult<()> {
    let conn = crate::session::write_conn(access);
    conn.execute(
        "INSERT OR REPLACE INTO entity_relationships
         (id, case_id, source_entity_id, target_entity_id,
          relationship_type, confidence, evidence_edge_ids, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            id,
            case_id,
            source_entity_id,
            target_entity_id,
            relationship_type,
            confidence,
            evidence_edge_ids_json,
            created_at,
        ],
    )?;
    Ok(())
}

/// Query entity nodes for a case (id, label, tags).
pub fn query_entity_nodes(
    access: &(impl crate::CaseReadAccess + ?Sized),
    case_id: &str,
) -> DbResult<Vec<(String, String, String)>> {
    let conn = crate::session::read_conn(access);
    let mut stmt = conn.prepare(
        "SELECT id, label, tags FROM graph_nodes
         WHERE case_id = ?1 AND node_type = 'entity'",
    )?;
    let rows = stmt
        .query_map(params![case_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

// ── Tests ─────────────────────────────────────────────────────────────

#[cfg(test)]
#[path = "../../tests/unit/repositories/entity_repo.rs"]
mod tests;

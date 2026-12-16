use super::EntityResolutionError;
use persistence_sqlite::{
    repositories as entity_repo,
    repositories::{relationship_candidates, RelationshipPattern},
    CaseReadAccess, CaseWriteAccess, CaseWriteSession,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    hash::{Hash, Hasher},
};

/// The semantic relationship between two graph subjects.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum RelationshipType {
    CommunicatesWith,
    Owns,
    LoggedInto,
    Executed,
    Downloaded,
    Accessed,
}

impl RelationshipType {
    fn as_db_str(&self) -> &'static str {
        match self {
            Self::CommunicatesWith => "communicates_with",
            Self::Owns => "owns",
            Self::LoggedInto => "logged_into",
            Self::Executed => "executed",
            Self::Downloaded => "downloaded",
            Self::Accessed => "accessed",
        }
    }
}

/// A relationship inferred from one or more graph edges.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EntityRelationship {
    pub id: String,
    pub case_id: String,
    pub source_entity_id: String,
    pub target_entity_id: String,
    pub relationship_type: RelationshipType,
    pub confidence: f64,
    pub evidence_edge_ids: Vec<String>,
    pub created_at: String,
}

/// Infers and persists semantic relationships between entities.
pub struct EntityRelationshipEngine;

impl EntityRelationshipEngine {
    pub fn infer_relationships(
        conn: &(impl CaseReadAccess + ?Sized),
        case_id: &str,
    ) -> Result<Vec<EntityRelationship>, EntityResolutionError> {
        infer_relationships(conn, case_id)
    }

    pub fn persist_relationships(
        conn: &mut persistence_sqlite::CaseWriteSession,
        case_id: &str,
        relationships: &[EntityRelationship],
    ) -> Result<u64, EntityResolutionError> {
        persist_relationships(conn, case_id, relationships)
    }
}

fn infer_relationships(
    conn: &(impl CaseReadAccess + ?Sized),
    case_id: &str,
) -> Result<Vec<EntityRelationship>, EntityResolutionError> {
    let mut relationships = Vec::new();
    append_pattern(
        &mut relationships,
        case_id,
        communicates_with(conn, case_id)?,
        RelationshipType::CommunicatesWith,
    );
    append_pattern(
        &mut relationships,
        case_id,
        ownership(conn, case_id)?,
        RelationshipType::Owns,
    );
    append_pattern(
        &mut relationships,
        case_id,
        logged_into(conn, case_id)?,
        RelationshipType::LoggedInto,
    );
    append_pattern(
        &mut relationships,
        case_id,
        executed(conn, case_id)?,
        RelationshipType::Executed,
    );
    Ok(deduplicate(relationships))
}

fn append_pattern(
    relationships: &mut Vec<EntityRelationship>,
    case_id: &str,
    rows: Vec<RelationshipRow>,
    relationship_type: RelationshipType,
) {
    relationships.extend(project_rows(case_id, rows, relationship_type));
}

type RelationshipRow = persistence_sqlite::repositories::RelationshipCandidate;

fn communicates_with(
    conn: &(impl CaseReadAccess + ?Sized),
    case_id: &str,
) -> Result<Vec<RelationshipRow>, EntityResolutionError> {
    Ok(relationship_candidates(
        conn,
        case_id,
        RelationshipPattern::CommunicatesWith,
    )?)
}

fn ownership(
    conn: &(impl CaseReadAccess + ?Sized),
    case_id: &str,
) -> Result<Vec<RelationshipRow>, EntityResolutionError> {
    Ok(relationship_candidates(
        conn,
        case_id,
        RelationshipPattern::Owns,
    )?)
}

fn logged_into(
    conn: &(impl CaseReadAccess + ?Sized),
    case_id: &str,
) -> Result<Vec<RelationshipRow>, EntityResolutionError> {
    Ok(relationship_candidates(
        conn,
        case_id,
        RelationshipPattern::LoggedInto,
    )?)
}

fn executed(
    conn: &(impl CaseReadAccess + ?Sized),
    case_id: &str,
) -> Result<Vec<RelationshipRow>, EntityResolutionError> {
    Ok(relationship_candidates(
        conn,
        case_id,
        RelationshipPattern::Executed,
    )?)
}

fn persist_relationships(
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

fn project_rows(
    case_id: &str,
    rows: Vec<RelationshipRow>,
    relationship_type: RelationshipType,
) -> Vec<EntityRelationship> {
    let now = chrono::Utc::now().to_rfc3339();
    rows.into_iter()
        .map(|(source_id, target_id, edges_a, edges_b)| {
            let evidence_edge_ids = collect_edge_ids(&edges_a, &edges_b);
            EntityRelationship {
                id: relationship_id(case_id, &source_id, &target_id, &relationship_type),
                case_id: case_id.to_string(),
                source_entity_id: source_id,
                target_entity_id: target_id,
                relationship_type: relationship_type.clone(),
                confidence: confidence(evidence_edge_ids.len()),
                evidence_edge_ids,
                created_at: now.clone(),
            }
        })
        .collect()
}

fn deduplicate(relationships: Vec<EntityRelationship>) -> Vec<EntityRelationship> {
    type Key = (String, String, String, RelationshipType);
    let mut groups: BTreeMap<Key, (BTreeSet<String>, String)> = BTreeMap::new();
    for relationship in relationships {
        let key = (
            relationship.case_id,
            relationship.source_entity_id,
            relationship.target_entity_id,
            relationship.relationship_type,
        );
        let entry = groups
            .entry(key)
            .or_insert_with(|| (BTreeSet::new(), relationship.created_at));
        entry.0.extend(relationship.evidence_edge_ids);
    }

    groups
        .into_iter()
        .map(
            |((case_id, source_id, target_id, rel_type), (edges, created_at))| {
                let evidence_edge_ids: Vec<String> = edges.into_iter().collect();
                EntityRelationship {
                    id: relationship_id(&case_id, &source_id, &target_id, &rel_type),
                    case_id,
                    source_entity_id: source_id,
                    target_entity_id: target_id,
                    relationship_type: rel_type,
                    confidence: confidence(evidence_edge_ids.len()),
                    evidence_edge_ids,
                    created_at,
                }
            },
        )
        .collect()
}

fn collect_edge_ids(first: &str, second: &str) -> Vec<String> {
    first
        .split(',')
        .chain(second.split(','))
        .filter(|id| !id.is_empty())
        .map(str::to_string)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

fn confidence(edge_count: usize) -> f64 {
    match edge_count {
        0 => 0.0,
        1 => 0.70,
        2 => 0.85,
        _ => 0.95,
    }
}

fn relationship_id(
    case_id: &str,
    source_id: &str,
    target_id: &str,
    relationship_type: &RelationshipType,
) -> String {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    case_id.hash(&mut hasher);
    source_id.hash(&mut hasher);
    target_id.hash(&mut hasher);
    relationship_type.as_db_str().hash(&mut hasher);
    format!("rel:{}:{:016x}", case_id, hasher.finish())
}

use super::EntityResolutionError;
use persistence_sqlite::{
    repositories as entity_repo, CaseReadAccess, CaseWriteAccess, CaseWriteSession,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    hash::{Hash, Hasher},
};
use unicode_normalization::UnicodeNormalization;

/// A resolved entity after canonicalization and grouping.
#[derive(Debug, Clone)]
pub struct ResolvedEntity {
    pub id: String,
    pub entity_type: String,
    pub canonical_value: String,
    pub source_entities: Vec<String>,
    pub confidence: f64,
    pub attributes: Vec<String>,
}

/// Canonicalizes and deduplicates entity graph nodes.
pub struct EntityMergeEngine;

impl EntityMergeEngine {
    pub fn canonicalize_entity(value: &str, entity_type: &str) -> String {
        canonicalize_entity(value, entity_type)
    }

    pub fn entity_type_from_tags(tags: &[String]) -> String {
        tags.iter()
            .find(|tag| tag.as_str() != "entity")
            .cloned()
            .unwrap_or_else(|| "unknown".to_string())
    }

    pub fn merge_entities(
        conn: &(impl CaseReadAccess + ?Sized),
        case_id: &str,
    ) -> Result<Vec<ResolvedEntity>, EntityResolutionError> {
        merge_entities(conn, case_id)
    }

    pub fn deduplicate_entity_nodes(
        conn: &mut persistence_sqlite::CaseWriteSession,
        case_id: &str,
    ) -> Result<u64, EntityResolutionError> {
        deduplicate_entity_nodes(conn, case_id)
    }
}

fn canonicalize_entity(value: &str, entity_type: &str) -> String {
    let mut canonical: String = value.trim().to_lowercase().nfkd().collect();
    let prefixes: &[&str] = match entity_type {
        "person" | "email" => &["mailto:"],
        "account" => &["sid:"],
        _ => &[],
    };
    for prefix in prefixes {
        if let Some(stripped) = canonical.strip_prefix(prefix) {
            canonical = stripped.to_string();
            break;
        }
    }
    canonical
}

fn entity_type_from_tags(tags_json: &str) -> Result<String, serde_json::Error> {
    let tags: Vec<String> = serde_json::from_str(tags_json)?;
    Ok(tags
        .into_iter()
        .find(|tag| tag != "entity")
        .unwrap_or_else(|| "unknown".to_string()))
}

fn confidence(source_count: usize) -> f64 {
    match source_count {
        0 | 1 => 0.70,
        2 => 0.85,
        _ => 0.95,
    }
}

fn resolved_entity_id(case_id: &str, canonical_value: &str, entity_type: &str) -> String {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    case_id.hash(&mut hasher);
    canonical_value.hash(&mut hasher);
    entity_type.hash(&mut hasher);
    format!("resolved:{}:{:016x}", case_id, hasher.finish())
}

fn merge_entities(
    conn: &(impl CaseReadAccess + ?Sized),
    case_id: &str,
) -> Result<Vec<ResolvedEntity>, EntityResolutionError> {
    let rows = entity_repo::query_entity_nodes(conn, case_id).map_err(EntityResolutionError::Db)?;
    let mut groups: BTreeMap<(String, String), Vec<(String, String)>> = BTreeMap::new();
    for (id, label, tags_json) in rows {
        let entity_type = entity_type_from_tags(&tags_json)?;
        let canonical = canonicalize_entity(&label, &entity_type);
        groups
            .entry((canonical, entity_type))
            .or_default()
            .push((id, label));
    }

    Ok(groups
        .into_iter()
        .map(|((canonical_value, entity_type), mut entities)| {
            entities.sort_by(|left, right| left.0.cmp(&right.0));
            build_resolved_entity(case_id, canonical_value, entity_type, entities)
        })
        .collect())
}

fn build_resolved_entity(
    case_id: &str,
    canonical_value: String,
    entity_type: String,
    entities: Vec<(String, String)>,
) -> ResolvedEntity {
    let source_entities: Vec<String> = entities.iter().map(|(id, _)| id.clone()).collect();
    let attributes: Vec<String> = entities
        .into_iter()
        .map(|(_, label)| label)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    ResolvedEntity {
        id: resolved_entity_id(case_id, &canonical_value, &entity_type),
        confidence: confidence(source_entities.len()),
        entity_type,
        canonical_value,
        source_entities,
        attributes,
    }
}

fn deduplicate_entity_nodes(
    conn: &mut CaseWriteSession,
    case_id: &str,
) -> Result<u64, EntityResolutionError> {
    conn.with_immediate_tx(|transaction| deduplicate_in_transaction(transaction, case_id))
}

fn deduplicate_in_transaction(
    conn: &(impl CaseWriteAccess + ?Sized),
    case_id: &str,
) -> Result<u64, EntityResolutionError> {
    let resolved = merge_entities(conn, case_id)?;
    let now = chrono::Utc::now().to_rfc3339();
    let mut merged_count = 0;

    for entity in &resolved {
        merged_count += merge_duplicate_group(conn, case_id, entity, &now)?;
    }
    for entity in &resolved {
        persist_resolved_entity(conn, case_id, entity)?;
    }
    Ok(merged_count)
}

fn merge_duplicate_group(
    conn: &(impl CaseWriteAccess + ?Sized),
    case_id: &str,
    entity: &ResolvedEntity,
    now: &str,
) -> Result<u64, EntityResolutionError> {
    let Some(kept_id) = entity.source_entities.first() else {
        return Ok(0);
    };
    let mut merged_count = 0;
    for merged_id in entity.source_entities.iter().skip(1) {
        entity_repo::repoint_outgoing_edges(conn, kept_id, merged_id, case_id)
            .map_err(EntityResolutionError::Db)?;
        entity_repo::repoint_incoming_edges(conn, kept_id, merged_id, case_id)
            .map_err(EntityResolutionError::Db)?;
        log_merge(conn, case_id, kept_id, merged_id, entity.confidence, now)?;
        entity_repo::delete_graph_node(conn, merged_id, case_id)
            .map_err(EntityResolutionError::Db)?;
        merged_count += 1;
    }
    Ok(merged_count)
}

fn log_merge(
    conn: &(impl CaseWriteAccess + ?Sized),
    case_id: &str,
    kept_id: &str,
    merged_id: &str,
    confidence: f64,
    now: &str,
) -> Result<(), EntityResolutionError> {
    let merge_id = format!("merge:{}:{}", case_id, uuid::Uuid::new_v4().as_simple());
    entity_repo::insert_merge_log(
        conn, &merge_id, case_id, kept_id, merged_id, confidence, now,
    )
    .map_err(EntityResolutionError::Db)
}

fn persist_resolved_entity(
    conn: &(impl CaseWriteAccess + ?Sized),
    case_id: &str,
    entity: &ResolvedEntity,
) -> Result<(), EntityResolutionError> {
    let attrs_json = serde_json::to_string(&entity.attributes)?;
    entity_repo::upsert_resolved_entity(
        conn,
        &entity.id,
        case_id,
        &entity.entity_type,
        &entity.canonical_value,
        entity.source_entities.len() as u64,
        entity.confidence,
        &attrs_json,
    )
    .map_err(EntityResolutionError::Db)
}

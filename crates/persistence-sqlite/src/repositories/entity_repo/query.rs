use crate::session::{read_conn, CaseReadAccess};
use crate::DbResult;
use rusqlite::{params, Connection};

pub type RelationshipCandidate = (String, String, String, String);

#[derive(Debug, Clone, Copy)]
pub enum RelationshipPattern {
    CommunicatesWith,
    Owns,
    LoggedInto,
    Executed,
}

#[derive(Debug, Clone)]
pub struct ResolvedEntitySummary {
    pub entity_id: String,
    pub case_id: String,
    pub entity_type: String,
    pub canonical_value: String,
}

pub fn resolved_entities(
    access: &(impl CaseReadAccess + ?Sized),
) -> DbResult<Vec<ResolvedEntitySummary>> {
    let mut statement = read_conn(access).prepare(
        "SELECT id, case_id, entity_type, canonical_value
         FROM resolved_entities ORDER BY case_id, id",
    )?;
    let rows = statement.query_map([], |row| {
        Ok(ResolvedEntitySummary {
            entity_id: row.get(0)?,
            case_id: row.get(1)?,
            entity_type: row.get(2)?,
            canonical_value: row.get(3)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn relationship_candidates(
    access: &(impl CaseReadAccess + ?Sized),
    case_id: &str,
    pattern: RelationshipPattern,
) -> DbResult<Vec<RelationshipCandidate>> {
    let connection = read_conn(access);
    match pattern {
        RelationshipPattern::CommunicatesWith => communicates_with(connection, case_id),
        RelationshipPattern::Owns => {
            device_file_pattern(connection, case_id, "Registry", "registry")
        }
        RelationshipPattern::LoggedInto => device_file_pattern(connection, case_id, "wtmp", "wtmp"),
        RelationshipPattern::Executed => executed(connection, case_id),
    }
}

fn communicates_with(
    connection: &Connection,
    case_id: &str,
) -> DbResult<Vec<RelationshipCandidate>> {
    query_rows(
        connection,
        case_id,
        "SELECT e1.id, e2.id,
                GROUP_CONCAT(DISTINCT ge1.id), GROUP_CONCAT(DISTINCT ge2.id)
         FROM graph_nodes e1
         JOIN graph_edges ge1 ON ge1.source_id = e1.id
            AND ge1.edge_type = 'correlates_with'
         JOIN graph_nodes art ON art.id = ge1.target_id AND art.node_type = 'artifact'
         JOIN graph_edges ge2 ON ge2.target_id = art.id
            AND ge2.edge_type = 'correlates_with' AND ge2.source_id != e1.id
         JOIN graph_nodes e2 ON e2.id = ge2.source_id AND e2.node_type = 'entity'
         WHERE e1.case_id = ?1 AND e1.node_type = 'entity'
           AND e1.tags LIKE '%\"person\"%' AND e2.tags LIKE '%\"person\"%'
           AND e1.id < e2.id
           AND (art.tags LIKE '%\"EmailMessage\"%' OR LOWER(art.label) LIKE '%email%')
         GROUP BY e1.id, e2.id ORDER BY e1.id, e2.id",
    )
}

fn executed(connection: &Connection, case_id: &str) -> DbResult<Vec<RelationshipCandidate>> {
    query_rows(
        connection,
        case_id,
        "SELECT e1.id, f.id,
                GROUP_CONCAT(DISTINCT ge1.id), GROUP_CONCAT(DISTINCT ge2.id)
         FROM graph_nodes e1
         JOIN graph_edges ge1 ON ge1.source_id = e1.id
            AND ge1.edge_type = 'derives_from'
         JOIN graph_nodes art ON art.id = ge1.target_id AND art.node_type = 'artifact'
         JOIN graph_edges ge2 ON ge2.source_id = art.id AND ge2.edge_type = 'references'
         JOIN graph_nodes f ON f.id = ge2.target_id AND f.node_type = 'file'
         WHERE e1.case_id = ?1 AND e1.node_type = 'entity'
           AND e1.tags LIKE '%\"person\"%'
           AND (art.tags LIKE '%\"Prefetch\"%' OR LOWER(art.label) LIKE '%prefetch%')
         GROUP BY e1.id, f.id ORDER BY e1.id, f.id",
    )
}

fn device_file_pattern(
    connection: &Connection,
    case_id: &str,
    artifact_tag: &str,
    label_fragment: &str,
) -> DbResult<Vec<RelationshipCandidate>> {
    let mut statement = connection.prepare(
        "SELECT e1.id, e2.id,
                GROUP_CONCAT(DISTINCT ge1.id),
                GROUP_CONCAT(DISTINCT ge2.id || ',' || ge3.id)
         FROM graph_nodes e1
         JOIN graph_edges ge1 ON ge1.source_id = e1.id AND ge1.edge_type = 'derives_from'
         JOIN graph_nodes art ON art.id = ge1.target_id AND art.node_type = 'artifact'
         JOIN graph_edges ge2 ON ge2.source_id = art.id AND ge2.edge_type = 'references'
         JOIN graph_nodes f ON f.id = ge2.target_id AND f.node_type = 'file'
         JOIN graph_edges ge3 ON
            (ge3.source_id = f.id AND ge3.target_id = e2.id)
            OR (ge3.target_id = f.id AND ge3.source_id = e2.id)
         JOIN graph_nodes e2 ON e2.id =
            CASE WHEN ge3.source_id = f.id THEN ge3.target_id ELSE ge3.source_id END
         WHERE e1.case_id = ?1 AND e1.node_type = 'entity'
           AND e1.tags LIKE '%\"person\"%' AND e2.node_type = 'entity'
           AND e2.tags LIKE '%\"device\"%'
           AND (art.tags LIKE ?2 OR LOWER(art.label) LIKE ?3)
           AND e1.id != e2.id
         GROUP BY e1.id, e2.id ORDER BY e1.id, e2.id",
    )?;
    let rows = statement.query_map(
        params![
            case_id,
            format!("%\"{artifact_tag}\"%"),
            format!("%{label_fragment}%")
        ],
        candidate,
    )?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

fn query_rows(
    connection: &Connection,
    case_id: &str,
    sql: &str,
) -> DbResult<Vec<RelationshipCandidate>> {
    let mut statement = connection.prepare(sql)?;
    let rows = statement.query_map(params![case_id], candidate)?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

fn candidate(row: &rusqlite::Row<'_>) -> rusqlite::Result<RelationshipCandidate> {
    Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
}

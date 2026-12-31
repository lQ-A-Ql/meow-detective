use std::collections::HashMap;

use domain::{EdgeType, GraphEdge, GraphNode, NodeType};
use rusqlite::{params, Connection};

use crate::connection::DbResult;

use super::{
    mapping::{edge_type_str, node_type_str, row_to_edge, row_to_node, EDGE_COLUMNS, NODE_COLUMNS},
    nodes::list_nodes_after_sql,
    FileTreeProjectionPage, GraphNodePageCursor, GraphSnapshot,
};

const GRAPH_NODE_PAGE_BATCH_SIZE: u32 = 256;
const INSERT_NODES_SQL: &str =
    "INSERT OR REPLACE INTO graph_nodes (id, case_id, node_type, label, summary, tags, created_at)
     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)";
const INSERT_EDGES_SQL: &str =
    "INSERT OR REPLACE INTO graph_edges (id, case_id, source_id, target_id, edge_type, confidence, provenance, created_at)
     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)";

/// Shared graph SQL operations used by both `persistence-sqlite` and `persistence-source`
/// without exposing a raw SQLite connection through repository APIs.
pub trait GraphStorageOps {
    fn graph_find_edge_by_id(&self, edge_id: &str) -> DbResult<Option<GraphEdge>>;
    fn graph_get_node(&self, node_id: &str) -> DbResult<Option<GraphNode>>;
    fn graph_list_nodes_for_case(
        &self,
        case_id: &str,
        limit: u32,
        offset: u32,
    ) -> DbResult<Vec<GraphNode>>;
    fn graph_list_nodes_for_case_after(
        &self,
        case_id: &str,
        limit: u32,
        after: Option<&GraphNodePageCursor>,
    ) -> DbResult<Vec<GraphNode>>;
    fn graph_list_nodes_by_type_for_case_bounded(
        &self,
        case_id: &str,
        node_type: &NodeType,
        limit: u32,
    ) -> DbResult<Vec<GraphNode>>;
    fn graph_get_snapshot(&self, case_id: &str) -> DbResult<GraphSnapshot>;
    fn graph_insert_nodes_batch(&self, nodes: &[GraphNode]) -> DbResult<u64>;
    fn graph_insert_nodes_batch_unchecked(&self, nodes: &[GraphNode]) -> DbResult<()>;
    fn graph_insert_edges_batch(&self, edges: &[GraphEdge]) -> DbResult<u64>;
    fn graph_insert_edges_batch_unchecked(&self, edges: &[GraphEdge]) -> DbResult<()>;
    fn graph_delete_case(&self, case_id: &str) -> DbResult<()>;
    fn graph_project_file_tree(
        &self,
        data_source_id: &str,
        created_at: &str,
        fetch_page: &mut dyn FnMut(Option<&[u8]>) -> DbResult<FileTreeProjectionPage>,
    ) -> DbResult<(u64, u64)>;
}

impl GraphStorageOps for Connection {
    fn graph_find_edge_by_id(&self, edge_id: &str) -> DbResult<Option<GraphEdge>> {
        let sql = format!("SELECT {EDGE_COLUMNS} FROM graph_edges WHERE id = ?1");
        let mut statement = self.prepare(&sql)?;
        match statement.query_row(params![edge_id], row_to_edge) {
            Ok(edge) => Ok(Some(edge)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    fn graph_get_node(&self, node_id: &str) -> DbResult<Option<GraphNode>> {
        let sql = format!("SELECT {NODE_COLUMNS} FROM graph_nodes WHERE id = ?1");
        let mut statement = self.prepare(&sql)?;
        match statement.query_row(params![node_id], row_to_node) {
            Ok(node) => Ok(Some(node)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    fn graph_list_nodes_for_case(
        &self,
        case_id: &str,
        limit: u32,
        offset: u32,
    ) -> DbResult<Vec<GraphNode>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let mut cursor = None;
        let mut remaining = offset;
        while remaining > 0 {
            let batch_size = remaining.min(GRAPH_NODE_PAGE_BATCH_SIZE);
            let batch =
                self.graph_list_nodes_for_case_after(case_id, batch_size, cursor.as_ref())?;
            if batch.len() < batch_size as usize {
                return Ok(Vec::new());
            }
            cursor = batch.last().map(GraphNodePageCursor::from);
            remaining -= batch_size;
        }
        self.graph_list_nodes_for_case_after(case_id, limit, cursor.as_ref())
    }

    fn graph_list_nodes_for_case_after(
        &self,
        case_id: &str,
        limit: u32,
        after: Option<&GraphNodePageCursor>,
    ) -> DbResult<Vec<GraphNode>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let (sql, values) = match after {
            Some(cursor) => (
                list_nodes_after_sql(),
                vec![
                    rusqlite::types::Value::Text(case_id.to_string()),
                    rusqlite::types::Value::Text(cursor.created_at.clone()),
                    rusqlite::types::Value::Text(cursor.id.clone()),
                    rusqlite::types::Value::Integer(i64::from(limit)),
                ],
            ),
            None => (
                format!(
                    "SELECT {NODE_COLUMNS} FROM graph_nodes
                     WHERE case_id = ?1
                     ORDER BY created_at DESC, id ASC
                     LIMIT ?2"
                ),
                vec![
                    rusqlite::types::Value::Text(case_id.to_string()),
                    rusqlite::types::Value::Integer(i64::from(limit)),
                ],
            ),
        };
        let mut statement = self.prepare(&sql)?;
        let rows = statement.query_map(rusqlite::params_from_iter(values), row_to_node)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    fn graph_list_nodes_by_type_for_case_bounded(
        &self,
        case_id: &str,
        node_type: &NodeType,
        limit: u32,
    ) -> DbResult<Vec<GraphNode>> {
        let sql = format!(
            "SELECT {NODE_COLUMNS} FROM graph_nodes
             WHERE case_id = ?1 AND node_type = ?2
             ORDER BY id ASC
             LIMIT ?3"
        );
        let mut statement = self.prepare(&sql)?;
        let rows = statement.query_map(
            params![case_id, node_type_str(node_type), limit],
            row_to_node,
        )?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    fn graph_get_snapshot(&self, case_id: &str) -> DbResult<GraphSnapshot> {
        let total_nodes: i64 = self.query_row(
            "SELECT COUNT(*) FROM graph_nodes WHERE case_id = ?1",
            params![case_id],
            |row| row.get(0),
        )?;
        let total_edges: i64 = self.query_row(
            "SELECT COUNT(*) FROM graph_edges WHERE case_id = ?1",
            params![case_id],
            |row| row.get(0),
        )?;
        Ok(GraphSnapshot {
            node_count_by_type: count_by_column(
                self,
                "graph_nodes",
                "node_type",
                "case_id",
                case_id,
            )?,
            edge_count_by_type: count_by_column(
                self,
                "graph_edges",
                "edge_type",
                "case_id",
                case_id,
            )?,
            total_nodes: u64::try_from(total_nodes)
                .map_err(|_| crate::DbError::System("graph node count overflows".into()))?,
            total_edges: u64::try_from(total_edges)
                .map_err(|_| crate::DbError::System("graph edge count overflows".into()))?,
        })
    }

    fn graph_insert_nodes_batch(&self, nodes: &[GraphNode]) -> DbResult<u64> {
        if nodes.is_empty() {
            return Ok(0);
        }
        let transaction = crate::atomic::AtomicWrite::new(self)?;
        transaction.graph_insert_nodes_batch_unchecked(nodes)?;
        transaction.commit()?;
        Ok(nodes.len() as u64)
    }

    fn graph_insert_nodes_batch_unchecked(&self, nodes: &[GraphNode]) -> DbResult<()> {
        if nodes.is_empty() {
            return Ok(());
        }
        let mut statement = self.prepare_cached(INSERT_NODES_SQL)?;
        for node in nodes {
            let tags_json = serde_json::to_string(&node.tags)
                .map_err(|error| crate::DbError::System(error.to_string()))?;
            statement.execute(params![
                node.id,
                node.case_id,
                node_type_str(&node.node_type),
                node.label,
                node.summary,
                tags_json,
                node.created_at,
            ])?;
        }
        Ok(())
    }

    fn graph_insert_edges_batch(&self, edges: &[GraphEdge]) -> DbResult<u64> {
        if edges.is_empty() {
            return Ok(0);
        }
        let transaction = crate::atomic::AtomicWrite::new(self)?;
        transaction.graph_insert_edges_batch_unchecked(edges)?;
        transaction.commit()?;
        Ok(edges.len() as u64)
    }

    fn graph_insert_edges_batch_unchecked(&self, edges: &[GraphEdge]) -> DbResult<()> {
        if edges.is_empty() {
            return Ok(());
        }
        let mut statement = self.prepare_cached(INSERT_EDGES_SQL)?;
        for edge in edges {
            statement.execute(params![
                edge.id,
                edge.case_id,
                edge.source_id,
                edge.target_id,
                edge_type_str(&edge.edge_type),
                edge.confidence,
                edge.provenance,
                edge.created_at,
            ])?;
        }
        Ok(())
    }

    fn graph_delete_case(&self, case_id: &str) -> DbResult<()> {
        self.execute(
            "DELETE FROM graph_edges WHERE case_id = ?1",
            params![case_id],
        )?;
        self.execute(
            "DELETE FROM graph_nodes WHERE case_id = ?1",
            params![case_id],
        )?;
        Ok(())
    }

    fn graph_project_file_tree(
        &self,
        data_source_id: &str,
        created_at: &str,
        fetch_page: &mut dyn FnMut(Option<&[u8]>) -> DbResult<FileTreeProjectionPage>,
    ) -> DbResult<(u64, u64)> {
        let case: String = self.query_row(
            "SELECT case_id FROM data_sources WHERE id = ?1",
            [data_source_id],
            |row| row.get(0),
        )?;
        let tx = crate::atomic::AtomicWrite::new(self)?;
        let mut cursor: Option<Vec<u8>> = None;
        let mut node_count = 0;
        let mut edge_count = 0;
        loop {
            crate::read_operation::ensure_active()?;
            let page = fetch_page(cursor.as_deref())?;
            let mut nodes = Vec::with_capacity(page.records.len());
            let mut edges = Vec::with_capacity(page.records.len());
            for record in page.records {
                if !record.name.is_empty() || record.parent_id.is_some() {
                    nodes.push(GraphNode {
                        id: record.id.clone(),
                        case_id: case.clone(),
                        node_type: NodeType::File,
                        label: record.name,
                        summary: record.path,
                        tags: Vec::new(),
                        created_at: created_at.into(),
                    });
                }
                if let Some(parent) = record.parent_id {
                    edges.push(GraphEdge {
                        id: format!("contains:{parent}:{}", record.id),
                        case_id: case.clone(),
                        source_id: parent,
                        target_id: record.id,
                        edge_type: EdgeType::Contains,
                        confidence: None,
                        provenance: None,
                        created_at: created_at.into(),
                    });
                }
            }
            tx.graph_insert_nodes_batch_unchecked(&nodes)?;
            tx.graph_insert_edges_batch_unchecked(&edges)?;
            node_count += nodes.len() as u64;
            edge_count += edges.len() as u64;
            cursor = page.next_cursor;
            if cursor.is_none() {
                break;
            }
        }
        tx.commit()?;
        Ok((node_count, edge_count))
    }
}

fn count_by_column(
    connection: &Connection,
    table: &str,
    group_column: &str,
    filter_column: &str,
    filter_value: &str,
) -> DbResult<HashMap<String, u64>> {
    let sql = format!(
        "SELECT {group_column}, COUNT(*) FROM {table} WHERE {filter_column} = ?1 GROUP BY {group_column}"
    );
    let mut statement = connection.prepare(&sql)?;
    let rows = statement.query_map(params![filter_value], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
    })?;
    let mut counts = HashMap::new();
    for row in rows {
        let (key, count) = row?;
        counts.insert(key, count as u64);
    }
    Ok(counts)
}

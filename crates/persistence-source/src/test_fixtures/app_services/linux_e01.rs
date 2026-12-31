//! Source-local catalog and graph snapshots for integration tests.

use crate::{
    session::{read_conn, write_conn},
    store::{CatalogRecordStore, FileEntryRecord, PersistMode, ScanDirection},
    SourceReadAccess, SourceWriteAccess,
};
use persistence_sqlite::{DbError, DbResult};
use rusqlite::params;

/// An owned copy of the native catalog and source-local graph, independent of its sessions.
/// Native records retain partition indexes and unknown encryption without a DTO round trip.
pub struct LinuxCatalogSnapshot {
    files: Vec<FileEntryRecord>,
    nodes: Vec<GraphNodeRow>,
    edges: Vec<GraphEdgeRow>,
}

struct GraphNodeRow {
    id: String,
    node_type: String,
    label: String,
    summary: String,
    tags: String,
    created_at: String,
}

struct GraphEdgeRow {
    id: String,
    source_id: String,
    target_id: String,
    edge_type: String,
    confidence: Option<f64>,
    provenance: Option<String>,
    created_at: String,
}

impl LinuxCatalogSnapshot {
    pub fn capture(access: &(impl SourceReadAccess + ?Sized)) -> DbResult<Self> {
        let owner = source_owner(access)?;
        let handle = crate::runtime::require_source_store(access)?;
        let catalog = CatalogRecordStore::from_read_handle(&handle);
        let snapshot = handle.read_snapshot();
        let mut files = Vec::new();
        let mut cursor = None;
        loop {
            persistence_sqlite::ensure_active()?;
            let page = catalog
                .list_all(
                    &snapshot,
                    &owner,
                    cursor.as_deref(),
                    ScanDirection::Forward,
                    512,
                )
                .map_err(storage_error)?;
            if page
                .records
                .iter()
                .any(|record| record.data_source_id != owner)
            {
                return Err(DbError::System(
                    "cached catalog source owner mismatch".into(),
                ));
            }
            files.extend(page.records);
            cursor = page.next_cursor;
            if cursor.is_none() {
                break;
            }
        }
        Ok(Self {
            files,
            nodes: capture_graph_nodes(access)?,
            edges: capture_graph_edges(access)?,
        })
    }

    /// Replay into an initialized, empty, unsealed target generation. The caller seals it.
    /// Local ids and graph payloads are retained; only source and case ownership change.
    pub fn restore(
        &self,
        access: &(impl SourceWriteAccess + ?Sized),
        source_id: &str,
        case_id: &str,
    ) -> DbResult<()> {
        if access.in_transaction() {
            return Err(DbError::System(
                "catalog replay requires an idle source write session".into(),
            ));
        }
        if source_owner(access)? != source_id {
            return Err(DbError::System(
                "catalog replay target source owner mismatch".into(),
            ));
        }
        let store = crate::runtime::open_store_for_write(access)?
            .ok_or_else(|| DbError::System("catalog replay target generation is missing".into()))?;
        let catalog = CatalogRecordStore::from_source_store((*store).clone());
        if catalog
            .count(&catalog.read_snapshot(), None)
            .map_err(storage_error)?
            != 0
        {
            return Err(DbError::System(
                "catalog replay target must be empty".into(),
            ));
        }
        let connection = write_conn(access);
        let graph_empty: bool = connection.query_row(
            "SELECT NOT EXISTS(SELECT 1 FROM graph_nodes) AND NOT EXISTS(SELECT 1 FROM graph_edges)",
            [],
            |row| row.get(0),
        )?;
        if !graph_empty {
            return Err(DbError::System(
                "catalog replay target graph must be empty".into(),
            ));
        }
        let transaction = crate::detail::AtomicWrite::new(connection)?;
        self.restore_graph(access, case_id)?;
        let files = self
            .files
            .iter()
            .cloned()
            .map(|mut record| {
                record.data_source_id = source_id.to_owned();
                record
            })
            .collect::<Vec<_>>();
        let restored = catalog
            .upsert_batch(&files, PersistMode::SyncAll)
            .map_err(storage_error)
            .and_then(|()| transaction.commit());
        if let Err(error) = restored {
            for record in &files {
                catalog
                    .delete(source_id, &record.id, PersistMode::Buffer)
                    .map_err(|cleanup| {
                        DbError::System(format!(
                            "catalog replay failed: {error}; cleanup failed: {cleanup}"
                        ))
                    })?;
            }
            store
                .database()
                .persist(PersistMode::SyncAll)
                .map_err(storage_error)?;
            return Err(error);
        }
        Ok(())
    }

    fn restore_graph(
        &self,
        access: &(impl SourceWriteAccess + ?Sized),
        case_id: &str,
    ) -> DbResult<()> {
        let connection = write_conn(access);
        let mut nodes = connection.prepare_cached(
            "INSERT INTO graph_nodes(id, case_id, node_type, label, summary, tags, created_at)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        )?;
        for node in &self.nodes {
            nodes.execute(params![
                node.id,
                case_id,
                node.node_type,
                node.label,
                node.summary,
                node.tags,
                node.created_at
            ])?;
        }
        let mut edges = connection.prepare_cached(
            "INSERT INTO graph_edges(id, case_id, source_id, target_id, edge_type,
                                     confidence, provenance, created_at)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        )?;
        for edge in &self.edges {
            edges.execute(params![
                edge.id,
                case_id,
                edge.source_id,
                edge.target_id,
                edge.edge_type,
                edge.confidence,
                edge.provenance,
                edge.created_at
            ])?;
        }
        Ok(())
    }
}

fn capture_graph_nodes(access: &(impl SourceReadAccess + ?Sized)) -> DbResult<Vec<GraphNodeRow>> {
    let mut statement = read_conn(access).prepare(
        "SELECT id, node_type, label, summary, tags, created_at FROM graph_nodes ORDER BY id",
    )?;
    let rows = statement.query_map([], |row| {
        Ok(GraphNodeRow {
            id: row.get(0)?,
            node_type: row.get(1)?,
            label: row.get(2)?,
            summary: row.get(3)?,
            tags: row.get(4)?,
            created_at: row.get(5)?,
        })
    })?;
    rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
}

fn capture_graph_edges(access: &(impl SourceReadAccess + ?Sized)) -> DbResult<Vec<GraphEdgeRow>> {
    let mut statement = read_conn(access).prepare(
        "SELECT id, source_id, target_id, edge_type, confidence, provenance, created_at
         FROM graph_edges ORDER BY id",
    )?;
    let rows = statement.query_map([], |row| {
        Ok(GraphEdgeRow {
            id: row.get(0)?,
            source_id: row.get(1)?,
            target_id: row.get(2)?,
            edge_type: row.get(3)?,
            confidence: row.get(4)?,
            provenance: row.get(5)?,
            created_at: row.get(6)?,
        })
    })?;
    rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
}

fn source_owner(access: &(impl SourceReadAccess + ?Sized)) -> DbResult<String> {
    crate::control::identity::source_id(access)?
        .ok_or_else(|| DbError::System("source identity is missing".into()))
}

fn storage_error(error: impl std::fmt::Display) -> DbError {
    DbError::System(error.to_string())
}

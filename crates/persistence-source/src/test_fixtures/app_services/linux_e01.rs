//! Semantic persistence fixtures for the Linux E01 app-services regression.

use crate::{
    repositories::{artifact_repo::ArtifactRepo, file_repo::FileRepo},
    session::{read_conn, write_conn},
    store::{CatalogRecordStore, FileEntryRecord, PersistMode, ScanDirection},
    SourceReadAccess, SourceWriteAccess,
};
use domain::{EntryType, FileEntry};
use persistence_sqlite::{DbError, DbResult};
use rusqlite::params;

const PLACEHOLDER_PREFIX: &str = "__partition_placeholder__/";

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
            persistence_sqlite::read_operation::ensure_active()?;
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

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct LinuxCatalogCounts {
    pub all: u64,
    pub visible: u64,
    pub placeholder: u64,
    pub visible_roots: u64,
    /// File and directory totals include placeholder rows, matching source type queries.
    pub file_count: u64,
    pub dir_count: u64,
    pub total_file_bytes: u64,
}

pub fn catalog_counts(access: &(impl SourceReadAccess + ?Sized)) -> DbResult<LinuxCatalogCounts> {
    let mut counts = LinuxCatalogCounts::default();
    FileRepo::new(access).visit_all(None, |entry| {
        counts.all += 1;
        if is_placeholder(&entry.path) {
            counts.placeholder += 1;
        } else {
            counts.visible += 1;
            counts.visible_roots += u64::from(entry.parent_id.is_none());
        }
        match entry.entry_type {
            EntryType::File => {
                counts.file_count += 1;
                counts.total_file_bytes = counts
                    .total_file_bytes
                    .checked_add(entry.size.unwrap_or(0))
                    .ok_or_else(|| DbError::System("catalog file byte count overflow".into()))?;
            }
            EntryType::Directory => counts.dir_count += 1,
        }
        Ok(())
    })?;
    Ok(counts)
}

/// Count a literal, slash-normalized, ASCII-case-insensitive path substring.
pub fn count_paths_containing(
    access: &(impl SourceReadAccess + ?Sized),
    needle: &str,
) -> DbResult<u64> {
    let needle = normalize_path(needle);
    count_entries(access, |entry| {
        normalize_path(&entry.path).contains(&needle)
    })
}

pub fn count_visible_roots_named(
    access: &(impl SourceReadAccess + ?Sized),
    name: &str,
) -> DbResult<u64> {
    count_entries(access, |entry| {
        entry.parent_id.is_none() && entry.name == name && !is_placeholder(&entry.path)
    })
}

pub fn count_file_children_named(
    access: &(impl SourceReadAccess + ?Sized),
    parent_id: &str,
    name: &str,
    entry_type: &str,
) -> DbResult<u64> {
    let entry_type = if entry_type.eq_ignore_ascii_case("file") {
        EntryType::File
    } else if entry_type.eq_ignore_ascii_case("directory") {
        EntryType::Directory
    } else {
        return Err(DbError::System("unsupported catalog entry type".into()));
    };
    count_entries(access, |entry| {
        entry
            .parent_id
            .as_ref()
            .is_some_and(|parent| parent.0 == parent_id)
            && entry.name == name
            && entry.entry_type == entry_type
    })
}

pub fn find_shortest_file_with_suffix(
    access: &(impl SourceReadAccess + ?Sized),
    suffix: &str,
) -> DbResult<Option<FileEntry>> {
    let suffix = normalize_suffix(suffix);
    let mut best: Option<FileEntry> = None;
    FileRepo::new(access).visit_all(None, |entry| {
        if entry.is_file()
            && has_suffix(&entry.path, &suffix)
            && best
                .as_ref()
                .is_none_or(|current| file_path_order(&entry, current).is_lt())
        {
            best = Some(entry);
        }
        Ok(())
    })?;
    Ok(best)
}

/// Prefer qualifying `/var/` paths, then size descending and path length ascending.
pub fn find_largest_file(
    access: &(impl SourceReadAccess + ?Sized),
    min_size: u64,
) -> DbResult<Option<FileEntry>> {
    let mut best: Option<FileEntry> = None;
    FileRepo::new(access).visit_all(None, |entry| {
        if entry.is_file()
            && entry.size.unwrap_or(0) >= min_size
            && best
                .as_ref()
                .is_none_or(|current| largest_file_order(&entry, current).is_lt())
        {
            best = Some(entry);
        }
        Ok(())
    })?;
    Ok(best)
}

pub fn artifact_count_by_type(
    access: &(impl SourceReadAccess + ?Sized),
    artifact_type: &str,
) -> DbResult<u64> {
    ArtifactRepo::new(access).count_for_family(Some(artifact_type))
}

pub fn count_linux_artifact_source_paths_with_suffix(
    access: &(impl SourceReadAccess + ?Sized),
    suffix: &str,
) -> DbResult<u64> {
    let suffix = normalize_suffix(suffix);
    let mut count = 0;
    ArtifactRepo::new(access).visit_by_family(None, |artifact| {
        if artifact.family.to_ascii_lowercase().starts_with("linux")
            && artifact
                .attrs
                .get("sourcePath")
                .and_then(serde_json::Value::as_str)
                .is_some_and(|path| has_suffix(path, &suffix))
        {
            count += 1;
        }
        Ok(())
    })?;
    Ok(count)
}

fn count_entries(
    access: &(impl SourceReadAccess + ?Sized),
    mut matches: impl FnMut(&FileEntry) -> bool,
) -> DbResult<u64> {
    let mut count = 0;
    FileRepo::new(access).visit_all(None, |entry| {
        count += u64::from(matches(&entry));
        Ok(())
    })?;
    Ok(count)
}

fn source_owner(access: &(impl SourceReadAccess + ?Sized)) -> DbResult<String> {
    crate::control::identity::source_id(access)?
        .ok_or_else(|| DbError::System("source identity is missing".into()))
}

fn storage_error(error: impl std::fmt::Display) -> DbError {
    DbError::System(error.to_string())
}

fn normalize_path(path: &str) -> String {
    path.replace('\\', "/").to_ascii_lowercase()
}

fn normalize_suffix(path: &str) -> String {
    normalize_path(path).trim_start_matches('/').to_owned()
}

fn has_suffix(path: &str, suffix: &str) -> bool {
    let path = normalize_path(path);
    path == suffix
        || path
            .strip_suffix(suffix)
            .is_some_and(|prefix| prefix.ends_with('/'))
}

fn is_placeholder(path: &str) -> bool {
    normalize_path(path).starts_with(PLACEHOLDER_PREFIX)
}

fn file_path_order(left: &FileEntry, right: &FileEntry) -> std::cmp::Ordering {
    left.path
        .chars()
        .count()
        .cmp(&right.path.chars().count())
        .then_with(|| left.path.cmp(&right.path))
        .then_with(|| left.id.0.cmp(&right.id.0))
}

fn largest_file_order(left: &FileEntry, right: &FileEntry) -> std::cmp::Ordering {
    normalize_path(&right.path)
        .contains("/var/")
        .cmp(&normalize_path(&left.path).contains("/var/"))
        .then_with(|| right.size.unwrap_or(0).cmp(&left.size.unwrap_or(0)))
        .then_with(|| file_path_order(left, right))
}

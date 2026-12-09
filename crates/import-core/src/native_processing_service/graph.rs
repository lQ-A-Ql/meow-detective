use domain::DataSourceId;
use persistence_source::fjall::{CatalogRecordStore, ScanDirection};
use persistence_sqlite::{
    repositories::graph_repo::{FileTreeProjectionPage, FileTreeProjectionRecord, GraphRepo},
    DbError,
};
use std::sync::atomic::Ordering;

use super::{admission::check_cancel, result::WorkOutput, NativeProcessingError};

pub(crate) fn project(
    source: &rusqlite::Connection,
    source_id: &DataSourceId,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<WorkOutput, NativeProcessingError> {
    check_cancel(cancel)?;
    let store = persistence_source::runtime::require_source_store(source)?;
    let catalog = CatalogRecordStore::from_source_store((*store).clone());
    let snapshot = catalog.read_snapshot();
    GraphRepo::new(source).project_file_tree(
        &source_id.0,
        &chrono::Utc::now().to_rfc3339(),
        |cursor| {
            if cancel.load(Ordering::Acquire) {
                return Err(DbError::ReadCancelled);
            }
            let page = catalog
                .list_all(&snapshot, &source_id.0, cursor, ScanDirection::Forward, 512)
                .map_err(|error| DbError::System(error.to_string()))?;
            let records = page
                .records
                .into_iter()
                .map(|record| FileTreeProjectionRecord {
                    id: record.id,
                    parent_id: record.parent_id,
                    name: record.name,
                    path: record.path,
                })
                .collect();
            if cancel.load(Ordering::Acquire) {
                return Err(DbError::ReadCancelled);
            }
            Ok(FileTreeProjectionPage {
                records,
                next_cursor: page.next_cursor,
            })
        },
    )?;
    check_cancel(cancel)?;
    persistence_source::control::checkpoint_source_db(source)?;
    let (nodes, edges): (u64, u64) = source.query_row(
        "SELECT (SELECT COUNT(*) FROM graph_nodes WHERE node_type='file'),
            (SELECT COUNT(*) FROM graph_edges WHERE edge_type='contains')",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let mut output = WorkOutput::new(serde_json::json!({
        "projected": true, "nodeCount": nodes, "edgeCount": edges,
        "producer": "source-file-graph-v1",
    }));
    output.counts.graph_nodes = nodes;
    output.counts.graph_edges = edges;
    Ok(output)
}

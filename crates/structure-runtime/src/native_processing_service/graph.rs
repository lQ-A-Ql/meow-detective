use domain::DataSourceId;
use persistence_source::repositories::FileTreeProjectionPage;
use persistence_source::repositories::FileTreeProjectionRecord;
use persistence_source::repositories::GraphRepo;
use persistence_source::store::CatalogRecordStore;
use persistence_source::store::ScanDirection;
use persistence_source::SourceWriteSession;
use persistence_sqlite::DbError;
use std::sync::atomic::Ordering;

use super::{admission::check_cancel, result::WorkOutput, NativeProcessingError};

pub(crate) fn project(
    source: &mut SourceWriteSession,
    source_id: &DataSourceId,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<WorkOutput, NativeProcessingError> {
    check_cancel(cancel)?;
    let store = source.require_store()?;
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
    source.checkpoint_wal()?;
    let (nodes, edges) = GraphRepo::new(source).file_tree_counts()?;
    let mut output = WorkOutput::new(serde_json::json!({
        "projected": true, "nodeCount": nodes, "edgeCount": edges,
        "producer": "source-file-graph-v1",
    }));
    output.counts.graph_nodes = nodes;
    output.counts.graph_edges = edges;
    Ok(output)
}

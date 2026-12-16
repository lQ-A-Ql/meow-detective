//! Build source graph records from the file catalog.
use chrono::Utc;
use domain::DataSourceId;
use persistence_source::repositories::FileTreeProjectionPage;
use persistence_source::repositories::FileTreeProjectionRecord;
use persistence_source::repositories::GraphRepo;
use persistence_source::store::ScanDirection;
use persistence_source::SourceWriteAccess;
use persistence_sqlite::{DbError, DbResult};

/// Graph-side page size for the file-tree projection.
const FILE_TREE_GRAPH_PAGE_SIZE: usize = 512;

pub fn populate_file_graph_for_data_source(
    conn: &(impl SourceWriteAccess + ?Sized),
    data_source_id: &DataSourceId,
) -> DbResult<()> {
    // Read the catalog through its pinned source handle before projecting the
    // source-local file graph in the repository's controlled transaction.
    let catalog = persistence_source::runtime::open_source_for_read(conn)
        .map_err(|error| DbError::System(error.to_string()))?;
    let snapshot = catalog.snapshot();
    let created_at = Utc::now().to_rfc3339();
    GraphRepo::new(conn)
        .project_file_tree(&data_source_id.0, &created_at, |cursor| {
            let page = catalog
                .catalog_list_all(
                    &snapshot,
                    &data_source_id.0,
                    cursor,
                    ScanDirection::Forward,
                    FILE_TREE_GRAPH_PAGE_SIZE,
                )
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
            Ok(FileTreeProjectionPage {
                records,
                next_cursor: page.next_cursor,
            })
        })
        .map(|_| ())
}

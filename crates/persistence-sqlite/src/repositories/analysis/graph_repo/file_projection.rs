use super::{GraphRepo, GraphStorageOps};
use crate::connection::DbResult;

/// One source-detail file record projected into the case graph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileTreeProjectionRecord {
    pub id: String,
    pub parent_id: Option<String>,
    pub name: String,
    pub path: String,
}

/// One page of source-detail file records plus the cursor for the next page.
///
/// Cursors are opaque key bytes produced by the source-detail store; the graph
/// crate only threads them back through `fetch_page`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileTreeProjectionPage {
    pub records: Vec<FileTreeProjectionRecord>,
    pub next_cursor: Option<Vec<u8>>,
}

impl<M: crate::CaseAccessMode> GraphRepo<'_, M> {
    /// Project a source-local file tree into graph nodes and containment edges.
    pub fn project_file_tree<F>(
        &self,
        data_source_id: &str,
        created_at: &str,
        mut fetch_page: F,
    ) -> DbResult<(u64, u64)>
    where
        F: FnMut(Option<&[u8]>) -> DbResult<FileTreeProjectionPage>,
        M: crate::CaseWriteMode,
    {
        self.conn
            .graph_project_file_tree(data_source_id, created_at, &mut fetch_page)
    }
}

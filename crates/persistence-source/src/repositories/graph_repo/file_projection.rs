use super::{FileTreeProjectionPage, GraphRepo};
use persistence_sqlite::{repositories::GraphStorageOps, DbResult};

impl<M: crate::session::SourceAccessMode> GraphRepo<'_, M> {
    /// Project a source-local file tree into graph nodes and containment edges.
    pub fn project_file_tree<F>(
        &self,
        data_source_id: &str,
        created_at: &str,
        mut fetch_page: F,
    ) -> DbResult<(u64, u64)>
    where
        M: crate::session::SourceWriteMode,
        F: FnMut(Option<&[u8]>) -> DbResult<FileTreeProjectionPage>,
    {
        self.conn
            .graph_project_file_tree(data_source_id, created_at, &mut fetch_page)
    }
}

use super::session::read_conn;
use super::{NtfsStagingRepo, StagingReadAccess};
use persistence_sqlite::DbResult;
use rusqlite::params;

impl NtfsStagingRepo {
    /// Shape of string-ID MFT catalogs used by the enumeration validator.
    pub fn projected_tree_shape(
        session: &(impl StagingReadAccess + ?Sized),
        data_source_id: &str,
        partition_index: usize,
    ) -> DbResult<(i64, i64, i64, i64)> {
        let conn = read_conn(session);
        let root_id = format!("mft:{partition_index}:5");
        let id_pattern = format!("mft:{partition_index}:%");
        let total: i64 = conn.query_row(
            "SELECT COUNT(*) FROM file_entries WHERE data_source_id = ?1 AND id LIKE ?2",
            params![data_source_id, id_pattern],
            |row| row.get(0),
        )?;
        let root_count = conn.query_row(
            "SELECT COUNT(*) FROM file_entries
             WHERE data_source_id = ?1 AND id = ?2
               AND parent_id IS NULL AND entry_type = 'directory' COLLATE NOCASE",
            params![data_source_id, root_id],
            |row| row.get::<_, i64>(0),
        )?;
        let orphan_count = conn.query_row(
            "SELECT COUNT(*) FROM file_entries child
             WHERE child.data_source_id = ?1 AND child.id LIKE ?2
               AND child.parent_id IS NOT NULL
               AND NOT EXISTS (
                   SELECT 1 FROM file_entries parent
                    WHERE parent.data_source_id = child.data_source_id
                      AND parent.id = child.parent_id
               )",
            params![data_source_id, id_pattern],
            |row| row.get::<_, i64>(0),
        )?;
        let reachable = conn.query_row(
            "WITH RECURSIVE reachable(id) AS (
                 SELECT id FROM file_entries
                  WHERE data_source_id = ?1 AND id = ?2
                 UNION
                 SELECT child.id FROM file_entries child
                 JOIN reachable parent ON child.parent_id = parent.id
                  WHERE child.data_source_id = ?1 AND child.id LIKE ?3
             )
             SELECT COUNT(*) FROM reachable",
            params![data_source_id, root_id, id_pattern],
            |row| row.get::<_, i64>(0),
        )?;

        Ok((total, root_count, orphan_count, reachable))
    }
}

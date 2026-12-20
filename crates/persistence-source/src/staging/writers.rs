use domain::FileEntry;
use persistence_sqlite::DbResult;
use rusqlite::{params, CachedStatement, Connection};

/// Prepared writer bound to one staging transaction; the insert is cached once per walk.
pub struct FileEntryWriter<'a> {
    statement: CachedStatement<'a>,
}
impl<'a> FileEntryWriter<'a> {
    pub(crate) fn new(conn: &'a Connection) -> DbResult<Self> {
        Ok(Self { statement: conn.prepare_cached(
            "INSERT INTO file_entries
             (id,parent_id,data_source_id,path,name,entry_type,size,ext,deleted,hidden,system,
              read_only,archive,encrypted,created_at,modified_at,accessed_at,changed_at,hash_sha256,partition_index,unix_mode)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21)"
        )? })
    }

    pub fn insert(&mut self, partition: usize, entry: &FileEntry) -> DbResult<()> {
        self.statement.execute(params![
            entry.id.0,
            entry.parent_id.as_ref().map(|id| &id.0),
            entry.data_source_id.0,
            entry.path,
            entry.name,
            if entry.is_directory() {
                "directory"
            } else {
                "file"
            },
            entry.size,
            entry.ext,
            entry.deleted,
            entry.hidden,
            entry.system,
            entry.read_only,
            entry.archive,
            entry.encrypted,
            entry.created_at.map(|value| value.to_rfc3339()),
            entry.modified_at.map(|value| value.to_rfc3339()),
            entry.accessed_at.map(|value| value.to_rfc3339()),
            entry.changed_at.map(|value| value.to_rfc3339()),
            entry.hash_sha256,
            partition as i64,
            entry.unix_mode,
        ])?;
        Ok(())
    }
}

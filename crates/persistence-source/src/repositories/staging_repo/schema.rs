use persistence_sqlite::DbResult;
use rusqlite::Connection;

pub(super) fn validate_enum_staging(conn: &Connection) -> DbResult<()> {
    conn.prepare(
        "SELECT id,parent_id,data_source_id,path,name,entry_type,size,ext,deleted,hidden,system,
         encrypted,read_only,archive,unix_mode,partition_index,created_at,modified_at,accessed_at,
         changed_at,hash_sha256 FROM file_entries LIMIT 0",
    )?;
    conn.prepare("SELECT key,value FROM staging_meta LIMIT 0")?;
    Ok(())
}

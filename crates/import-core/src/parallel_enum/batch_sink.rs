use domain::{DataSourceId, FileEntry, FileEntryId};
use evidence_access::file_service::catalog_walk::{with_catalog_walk, WalkReader, WalkSettings};
use evidence_core::FileSystemReader;
use rusqlite::{CachedStatement, Connection};
use std::sync::atomic::AtomicBool;

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct EnumerationStats {
    pub(super) file_count: u64,
    pub(super) dir_count: u64,
    pub(super) total_size: u64,
    pub(super) directory_index_failures: u64,
}

pub(super) fn enumerate_fs_to_staging(
    conn: &Connection,
    fs: &dyn FileSystemReader,
    data_source_id: &str,
    partition_index: usize,
    cancel: &AtomicBool,
    progress: Option<&dyn Fn(u64, u64)>,
) -> Result<EnumerationStats, String> {
    let root = fs.root().map_err(|error| error.to_string())?;
    enumerate_catalog_to_staging(
        conn,
        WalkReader::Borrowed(fs),
        root.path,
        data_source_id,
        partition_index,
        cancel,
        progress,
    )
}

pub(super) fn enumerate_catalog_to_staging(
    conn: &Connection,
    reader: WalkReader<'_>,
    root_path: String,
    data_source_id: &str,
    partition_index: usize,
    cancel: &AtomicBool,
    progress: Option<&dyn Fn(u64, u64)>,
) -> Result<EnumerationStats, String> {
    let database = conn
        .path()
        .ok_or("Partition staging requires a workspace database")?;
    let workspace = std::path::Path::new(database)
        .parent()
        .ok_or("Staging workspace is missing")?;
    let source = DataSourceId(data_source_id.into());
    let root_id = FileEntryId("staging-root".into());
    let transaction = conn
        .unchecked_transaction()
        .map_err(|error| error.to_string())?;
    let (_, stats) = with_catalog_walk(
        WalkSettings {
            source: &source,
            root: root_id.clone(),
            root_path,
            workspace,
            cancel,
            progress,
        },
        reader,
        |walker| {
            let mut statement = prepare_insert(&transaction)?;
            while let Some(batch) = walker.next_batch()? {
                for mut entry in batch {
                    if entry.parent_id.as_ref() == Some(&root_id) {
                        entry.parent_id = None;
                    }
                    insert_entry(&mut statement, partition_index, &entry)?;
                }
            }
            Ok(())
        },
    )
    .map_err(|error| {
        if cancel.load(std::sync::atomic::Ordering::Acquire) {
            "Cancelled".into()
        } else {
            error.to_string()
        }
    })?;
    if stats.incomplete_catalog_diagnostic_count() != 0 {
        return Err(format!(
            "Filesystem catalog is incomplete: {}",
            stats.warnings.join("; ")
        ));
    }
    transaction.commit().map_err(|error| error.to_string())?;
    Ok(EnumerationStats {
        file_count: stats.file_count,
        dir_count: stats.dir_count,
        total_size: stats.total_size,
        directory_index_failures: 0,
    })
}

fn prepare_insert(conn: &Connection) -> rusqlite::Result<CachedStatement<'_>> {
    conn.prepare_cached(
        "INSERT INTO file_entries
         (id,parent_id,data_source_id,path,name,entry_type,size,ext,deleted,hidden,system,
          read_only,archive,encrypted,created_at,modified_at,accessed_at,changed_at,hash_sha256,partition_index,unix_mode)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21)"
    )
}

fn insert_entry(
    statement: &mut CachedStatement<'_>,
    partition: usize,
    entry: &FileEntry,
) -> rusqlite::Result<()> {
    statement.execute(rusqlite::params![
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

pub(super) use super::ntfs_sink::{
    insert_ntfs_index_entry, prepare_mft_insert, prepare_ntfs_index_insert, stage_mft_record,
};

pub(super) fn mft_entry_id(partition_index: usize, record_number: u64) -> String {
    format!("mft:{partition_index}:{record_number}")
}

#[cfg(test)]
#[path = "../../tests/unit/parallel_enum/batch_sink.rs"]
mod tests;

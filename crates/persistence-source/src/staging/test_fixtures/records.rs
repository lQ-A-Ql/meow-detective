use super::super::{session::read_conn, StagingReadAccess};
use persistence_sqlite::DbResult;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NtfsRecord {
    pub record_number: u64,
    pub parent_record: Option<u64>,
    pub sequence_number: u16,
    pub name: String,
    pub is_directory: bool,
    pub size: Option<u64>,
    pub extension: Option<String>,
    pub deleted: bool,
    pub hidden: bool,
    pub system: bool,
    pub read_only: bool,
    pub archive: bool,
    pub encrypted: bool,
    pub created: Option<String>,
    pub modified: Option<String>,
    pub accessed: Option<String>,
    pub changed: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NtfsPath {
    pub record_number: u64,
    pub path: String,
    pub name: String,
    pub parent_record: Option<u64>,
    pub status: u8,
}

pub fn ntfs_count(staging: &impl StagingReadAccess) -> DbResult<u64> {
    Ok(read_conn(staging).query_row("SELECT COUNT(*) FROM ntfs_entries", [], |row| row.get(0))?)
}

pub fn ntfs_records(staging: &impl StagingReadAccess) -> DbResult<Vec<NtfsRecord>> {
    let mut statement = read_conn(staging).prepare(
        "SELECT record_num,parent_record_num,sequence_num,name,entry_type,size,ext,deleted,
         hidden,system,read_only,archive,encrypted,created_at,modified_at,accessed_at,changed_at
         FROM ntfs_entries ORDER BY record_num",
    )?;
    let records = statement
        .query_map([], |row| {
            Ok(NtfsRecord {
                record_number: row.get(0)?,
                parent_record: row.get(1)?,
                sequence_number: row.get(2)?,
                name: row.get(3)?,
                is_directory: row.get(4)?,
                size: row.get(5)?,
                extension: row.get(6)?,
                deleted: row.get(7)?,
                hidden: row.get(8)?,
                system: row.get(9)?,
                read_only: row.get(10)?,
                archive: row.get(11)?,
                encrypted: row.get(12)?,
                created: row.get(13)?,
                modified: row.get(14)?,
                accessed: row.get(15)?,
                changed: row.get(16)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(records)
}

pub fn ntfs_paths(staging: &impl StagingReadAccess) -> DbResult<Vec<NtfsPath>> {
    let mut statement = read_conn(staging).prepare(
        "SELECT record_num,resolved_path,catalog_name,catalog_parent_record_num,resolution_status
         FROM ntfs_paths ORDER BY record_num",
    )?;
    let paths = statement
        .query_map([], |row| {
            Ok(NtfsPath {
                record_number: row.get(0)?,
                path: row.get(1)?,
                name: row.get(2)?,
                parent_record: row.get(3)?,
                status: row.get(4)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(paths)
}

use super::super::{session::read_conn, StagingReadAccess, StagingWriteAccess};
use domain::EntryType;
use persistence_sqlite::DbResult;
use rusqlite::{params, OptionalExtension};

#[derive(Debug, Clone, PartialEq)]
pub struct StagingFile {
    pub id: String,
    pub parent_id: Option<String>,
    pub data_source_id: String,
    pub path: String,
    pub name: String,
    pub entry_type: EntryType,
    pub size: Option<u64>,
    pub ext: Option<String>,
    pub deleted: bool,
    pub hidden: bool,
    pub system: bool,
    pub read_only: bool,
    pub archive: bool,
    pub unix_mode: Option<u32>,
    pub encrypted: Option<bool>,
    pub created_at: Option<String>,
    pub modified_at: Option<String>,
    pub accessed_at: Option<String>,
    pub changed_at: Option<String>,
    pub hash_sha256: Option<String>,
    pub partition_index: Option<i64>,
}

impl StagingFile {
    pub fn new(
        id: impl Into<String>,
        source: impl Into<String>,
        path: impl Into<String>,
        name: impl Into<String>,
        entry_type: EntryType,
    ) -> Self {
        Self {
            id: id.into(),
            parent_id: None,
            data_source_id: source.into(),
            path: path.into(),
            name: name.into(),
            entry_type,
            size: None,
            ext: None,
            deleted: false,
            hidden: false,
            system: false,
            read_only: false,
            archive: false,
            unix_mode: None,
            encrypted: None,
            created_at: None,
            modified_at: None,
            accessed_at: None,
            changed_at: None,
            hash_sha256: None,
            partition_index: None,
        }
    }
}

const COLUMNS: &str = "id,parent_id,data_source_id,path,name,entry_type,size,ext,deleted,hidden,system,read_only,archive,unix_mode,encrypted,created_at,modified_at,accessed_at,changed_at,hash_sha256,partition_index";

pub fn files(staging: &impl StagingReadAccess) -> DbResult<Vec<StagingFile>> {
    let mut statement =
        read_conn(staging).prepare(&format!("SELECT {COLUMNS} FROM file_entries ORDER BY id"))?;
    let files = statement
        .query_map([], read_file)?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(files)
}

pub fn file(staging: &impl StagingReadAccess, id: &str) -> DbResult<Option<StagingFile>> {
    Ok(read_conn(staging)
        .query_row(
            &format!("SELECT {COLUMNS} FROM file_entries WHERE id=?1"),
            [id],
            read_file,
        )
        .optional()?)
}

pub fn file_count(staging: &impl StagingReadAccess) -> DbResult<u64> {
    Ok(read_conn(staging).query_row("SELECT COUNT(*) FROM file_entries", [], |row| row.get(0))?)
}

pub fn insert_file(staging: &impl StagingWriteAccess, file: &StagingFile) -> DbResult<()> {
    let kind = match file.entry_type {
        EntryType::File => "file",
        EntryType::Directory => "directory",
    };
    read_conn(staging).execute(
        &format!("INSERT INTO file_entries ({COLUMNS}) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21)"),
        params![file.id,file.parent_id,file.data_source_id,file.path,file.name,kind,file.size,
            file.ext,file.deleted,file.hidden,file.system,file.read_only,file.archive,file.unix_mode,
            file.encrypted,file.created_at,file.modified_at,file.accessed_at,file.changed_at,
            file.hash_sha256,file.partition_index],
    )?;
    Ok(())
}

fn read_file(row: &rusqlite::Row<'_>) -> rusqlite::Result<StagingFile> {
    let kind: String = row.get(5)?;
    let entry_type = if kind.eq_ignore_ascii_case("directory") {
        EntryType::Directory
    } else if kind.eq_ignore_ascii_case("file") {
        EntryType::File
    } else {
        return Err(rusqlite::Error::InvalidQuery);
    };
    Ok(StagingFile {
        id: row.get(0)?,
        parent_id: row.get(1)?,
        data_source_id: row.get(2)?,
        path: row.get(3)?,
        name: row.get(4)?,
        entry_type,
        size: row.get(6)?,
        ext: row.get(7)?,
        deleted: row.get(8)?,
        hidden: row.get(9)?,
        system: row.get(10)?,
        read_only: row.get(11)?,
        archive: row.get(12)?,
        unix_mode: row.get(13)?,
        encrypted: row.get(14)?,
        created_at: row.get(15)?,
        modified_at: row.get(16)?,
        accessed_at: row.get(17)?,
        changed_at: row.get(18)?,
        hash_sha256: row.get(19)?,
        partition_index: row.get(20)?,
    })
}

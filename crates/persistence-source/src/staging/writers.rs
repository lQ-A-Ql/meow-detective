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

/// Parsed MFT facts after filesystem-specific naming and visibility have been applied.
pub struct MftFact<'a> {
    pub record_number: u64,
    pub parent_record: Option<u64>,
    pub sequence_number: u16,
    pub name: &'a str,
    pub is_directory: bool,
    pub size: Option<u64>,
    pub extension: Option<&'a str>,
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

/// Cached 17-column fact writer; each call retains INSERT OR IGNORE semantics.
pub struct MftFactWriter<'a> {
    statement: CachedStatement<'a>,
}
impl<'a> MftFactWriter<'a> {
    pub(crate) fn new(conn: &'a Connection) -> DbResult<Self> {
        Ok(Self { statement: conn.prepare_cached(
            "INSERT OR IGNORE INTO ntfs_entries
             (record_num, parent_record_num, sequence_num, name, entry_type, size, ext,
              deleted, hidden, system, read_only, archive, encrypted, created_at, modified_at, accessed_at, changed_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)"
        )? })
    }

    pub fn insert(&mut self, fact: &MftFact<'_>) -> DbResult<u64> {
        Ok(self.statement.execute(params![
            fact.record_number,
            fact.parent_record,
            fact.sequence_number,
            fact.name,
            i32::from(fact.is_directory),
            fact.size,
            fact.extension,
            i32::from(fact.deleted),
            i32::from(fact.hidden),
            i32::from(fact.system),
            i32::from(fact.read_only),
            i32::from(fact.archive),
            i32::from(fact.encrypted),
            fact.created,
            fact.modified,
            fact.accessed,
            fact.changed,
        ])? as u64)
    }
}

pub struct NtfsIndexFact<'a> {
    pub record_number: u64,
    pub parent_record: u64,
    pub name: &'a str,
    pub is_directory: bool,
    pub size: Option<u64>,
    pub extension: Option<&'a str>,
    pub hidden: bool,
    pub system: bool,
    pub read_only: bool,
    pub archive: bool,
    pub encrypted: bool,
}

/// Cached directory-index writer which does not overwrite parsed MFT facts.
pub struct NtfsIndexWriter<'a> {
    statement: CachedStatement<'a>,
}
impl<'a> NtfsIndexWriter<'a> {
    pub(crate) fn new(conn: &'a Connection) -> DbResult<Self> {
        Ok(Self {
            statement: conn.prepare_cached(
                "INSERT OR IGNORE INTO ntfs_entries
             (record_num, parent_record_num, sequence_num, name, entry_type, size, ext,
              deleted, hidden, system, read_only, archive, encrypted)
             VALUES (?1, ?2, 0, ?3, ?4, ?5, ?6, 0, ?7, ?8, ?9, ?10, ?11)",
            )?,
        })
    }

    pub fn insert(&mut self, fact: &NtfsIndexFact<'_>) -> DbResult<usize> {
        Ok(self.statement.execute(params![
            fact.record_number,
            fact.parent_record,
            fact.name,
            i32::from(fact.is_directory),
            fact.size,
            fact.extension,
            i32::from(fact.hidden),
            i32::from(fact.system),
            i32::from(fact.read_only),
            i32::from(fact.archive),
            i32::from(fact.encrypted),
        ])?)
    }
}

//! Source-local evidence identity snapshots; case registration remains in persistence-sqlite.
use crate::session::{ReadOnly, SourceAccessMode, SourceReadAccess};
use domain::{
    CaseId, DataSource, DataSourceHashStatus, DataSourceId, DataSourceKind,
    DataSourceProvenanceStatus,
};
use persistence_sqlite::{DbError, DbResult};
use rusqlite::{params, Connection, OptionalExtension};
mod mapping;
use mapping::{data_source_from_row, str_to_kind};

pub struct DataSourceRepo<'a, M: SourceAccessMode = ReadOnly> {
    conn: &'a Connection,
    mode: std::marker::PhantomData<M>,
}

impl<'a, M: SourceAccessMode> DataSourceRepo<'a, M> {
    pub fn new(access: &'a (impl SourceReadAccess<Mode = M> + ?Sized)) -> Self {
        Self {
            conn: crate::session::read_conn(access),
            mode: std::marker::PhantomData,
        }
    }
    pub fn upsert_source_local_metadata(&self, case_id: &CaseId, ds: &DataSource) -> DbResult<()>
    where
        M: crate::session::SourceWriteMode,
    {
        self.conn.execute(
            "INSERT OR REPLACE INTO data_sources (
                id, case_id, name, kind, source_path, imported_at, source_hash_sha256,
                hash_status, canonical_source_path, evidence_size, reader_kind,
                provenance_status, provenance_warnings
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                ds.id.0,
                case_id.0,
                ds.name,
                kind_to_str(&ds.kind),
                ds.source_path.display().to_string(),
                ds.imported_at.to_rfc3339(),
                ds.provenance.source_hash_sha256.as_deref(),
                hash_status_to_str(&ds.provenance.hash_status),
                ds.provenance
                    .canonical_source_path
                    .as_ref()
                    .map(|path| path.display().to_string()),
                ds.provenance
                    .evidence_size
                    .map(i64::try_from)
                    .transpose()
                    .map_err(|error| DbError::System(error.to_string()))?,
                ds.provenance.reader_kind.as_deref(),
                provenance_status_to_str(&ds.provenance.provenance_status),
                serde_json::to_string(&ds.provenance.warnings)
                    .map_err(|error| DbError::System(error.to_string()))?,
            ],
        )?;
        Ok(())
    }

    pub fn find_by_case(&self, case_id: &CaseId) -> DbResult<Vec<DataSource>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, kind, source_path, imported_at, source_hash_sha256, hash_status,
                canonical_source_path, evidence_size, reader_kind, provenance_status,
                provenance_warnings
             FROM data_sources WHERE case_id = ?1 ORDER BY imported_at DESC, name ASC",
        )?;
        let rows = stmt.query_map(params![case_id.0], data_source_from_row)?;
        let mut result = Vec::new();
        for row in rows {
            result.push(row?);
        }
        Ok(result)
    }

    pub fn find_by_id(&self, case_id: &CaseId, id: &DataSourceId) -> DbResult<Option<DataSource>> {
        self.conn
            .query_row(
                "SELECT id, name, kind, source_path, imported_at, source_hash_sha256, hash_status,
                    canonical_source_path, evidence_size, reader_kind, provenance_status,
                    provenance_warnings
                 FROM data_sources WHERE case_id = ?1 AND id = ?2",
                params![case_id.0, id.0],
                data_source_from_row,
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn source_path(&self, data_source_id: &DataSourceId) -> DbResult<String> {
        Ok(self.conn.query_row(
            "SELECT source_path FROM data_sources WHERE id = ?1",
            params![data_source_id.0],
            |row| row.get(0),
        )?)
    }

    pub fn case_id(&self, data_source_id: &DataSourceId) -> DbResult<CaseId> {
        Ok(CaseId(self.conn.query_row(
            "SELECT case_id FROM data_sources WHERE id = ?1",
            params![data_source_id.0],
            |row| row.get(0),
        )?))
    }

    pub fn source_fingerprint(&self, data_source_id: &DataSourceId) -> DbResult<Option<String>> {
        Ok(self.conn.query_row(
            "SELECT source_hash_sha256 FROM data_sources WHERE id = ?1",
            params![data_source_id.0],
            |row| row.get(0),
        )?)
    }

    pub fn source_evidence_size(&self, data_source_id: &DataSourceId) -> DbResult<Option<u64>> {
        let size = self.conn.query_row(
            "SELECT evidence_size FROM data_sources WHERE id = ?1",
            params![data_source_id.0],
            |row| row.get::<_, Option<u64>>(0),
        )?;
        Ok(size)
    }

    pub fn source_kind(&self, data_source_id: &DataSourceId) -> DbResult<DataSourceKind> {
        Ok(self.conn.query_row(
            "SELECT kind FROM data_sources WHERE id = ?1",
            params![data_source_id.0],
            |row| str_to_kind(&row.get::<_, String>(0)?, 0),
        )?)
    }

    pub fn rename(&self, id: &DataSourceId, name: &str) -> DbResult<()>
    where
        M: crate::session::SourceWriteMode,
    {
        self.conn.execute(
            "UPDATE data_sources SET name=?1 WHERE id=?2",
            params![name, id.0],
        )?;
        Ok(())
    }

    pub fn replace_source_path(
        &self,
        case: &CaseId,
        id: &DataSourceId,
        path: &std::path::Path,
    ) -> DbResult<bool>
    where
        M: crate::session::SourceWriteMode,
    {
        Ok(self.conn.execute(
            "UPDATE data_sources SET source_path=?1 WHERE case_id=?2 AND id=?3",
            params![path.display().to_string(), case.0, id.0],
        )? == 1)
    }

    pub fn case_id_optional(&self, id: &DataSourceId) -> DbResult<Option<CaseId>> {
        self.conn
            .query_row(
                "SELECT case_id FROM data_sources WHERE id=?1",
                [&id.0],
                |row| Ok(CaseId(row.get(0)?)),
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn list_source_ids(&self) -> DbResult<Vec<DataSourceId>> {
        let mut statement = self
            .conn
            .prepare("SELECT id FROM data_sources ORDER BY id")?;
        let rows = statement.query_map([], |row| Ok(DataSourceId(row.get(0)?)))?;
        rows.collect::<Result<_, _>>().map_err(Into::into)
    }

    pub fn unique_registered_data_source_id(&self) -> DbResult<Option<DataSourceId>> {
        self.conn.query_row("SELECT id FROM data_sources GROUP BY id HAVING (SELECT COUNT(DISTINCT id) FROM data_sources)=1 LIMIT 1", [], |row| Ok(DataSourceId(row.get(0)?))).optional().map_err(Into::into)
    }

    pub fn catalog_manifest(&self) -> DbResult<Option<String>> {
        self.conn
            .query_row(
                "SELECT value FROM source_meta WHERE key='derived.catalog.manifest'",
                [],
                |row| row.get(0),
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn set_catalog_manifest(&self, manifest: &str) -> DbResult<()>
    where
        M: crate::session::SourceWriteMode,
    {
        self.conn.execute("INSERT INTO source_meta(key,value) VALUES('derived.catalog.manifest',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value", [manifest])?;
        Ok(())
    }

    pub fn matches_source_identity(&self, source: &DataSource) -> DbResult<bool> {
        Ok(self.conn.query_row("SELECT EXISTS(SELECT 1 FROM data_sources WHERE id=?1 AND name=?2 AND kind='ceph_rbd' AND source_path=?3)", params![source.id.0, source.name, source.source_path.display().to_string()], |row| row.get(0))?)
    }
}

fn kind_to_str(kind: &DataSourceKind) -> &'static str {
    match kind {
        DataSourceKind::Raw => "raw",
        DataSourceKind::E01 => "e01",
        DataSourceKind::LocalDisk => "local_disk",
        DataSourceKind::LogicalDirectory => "logical_directory",
        DataSourceKind::LogicalArchive => "logical_archive",
        DataSourceKind::AndroidSparse => "android_sparse",
        DataSourceKind::CephRbd => "ceph_rbd",
        DataSourceKind::CephFs => "ceph_fs",
        DataSourceKind::MdRaid => "md_raid",
        DataSourceKind::LvmLogicalVolume => "lvm_logical_volume",
        DataSourceKind::BtrfsPool => "btrfs_pool",
        DataSourceKind::NestedRange => "nested_range",
    }
}

fn hash_status_to_str(status: &DataSourceHashStatus) -> &'static str {
    match status {
        DataSourceHashStatus::Unknown => "unknown",
        DataSourceHashStatus::Pending => "pending",
        DataSourceHashStatus::Hashed => "hashed",
        DataSourceHashStatus::Failed => "failed",
        DataSourceHashStatus::Unavailable => "unavailable",
    }
}

fn provenance_status_to_str(status: &DataSourceProvenanceStatus) -> &'static str {
    match status {
        DataSourceProvenanceStatus::Unknown => "unknown",
        DataSourceProvenanceStatus::Recorded => "recorded",
        DataSourceProvenanceStatus::Partial => "partial",
        DataSourceProvenanceStatus::Failed => "failed",
    }
}

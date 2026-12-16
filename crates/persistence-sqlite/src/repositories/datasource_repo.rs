use crate::connection::DbResult;
use crate::repositories::audit_repo::{AuditAction, AuditRepo};
use crate::repositories::fingerprint_repo::ForensicFingerprintRepo;
use domain::{
    CaseId, DataSource, DataSourceHashStatus, DataSourceId, DataSourceKind,
    DataSourceProvenanceStatus,
};
use rusqlite::{params, Connection, OptionalExtension};
mod mapping;
use mapping::{data_source_from_row, str_to_kind};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataSourceStorage {
    pub storage_model: String,
    pub source_db_rel_path: Option<String>,
    pub index_rel_path: Option<String>,
    pub staging_rel_path: Option<String>,
    pub platform: String,
    pub profile: Option<String>,
    pub import_state: String,
    pub schema_version: Option<String>,
    pub last_error: Option<String>,
}

pub struct DataSourceRepo<'a, M: crate::CaseAccessMode = crate::ReadOnly> {
    conn: &'a Connection,
    mode: std::marker::PhantomData<M>,
}

impl<'a, M: crate::CaseAccessMode> DataSourceRepo<'a, M> {
    pub fn replace_source_path(
        &self,
        case_id: &CaseId,
        source_id: &DataSourceId,
        path: &std::path::Path,
    ) -> DbResult<bool>
    where
        M: crate::CaseWriteMode,
    {
        let path = path
            .to_str()
            .ok_or_else(|| crate::DbError::System("source path is not valid UTF-8".into()))?;
        Ok(self.conn.execute(
            "UPDATE data_sources SET source_path=?3 WHERE case_id=?1 AND id=?2",
            params![case_id.0, source_id.0, path],
        )? == 1)
    }

    pub fn new(session: &'a (impl crate::CaseReadAccess<Mode = M> + ?Sized)) -> Self {
        Self::from_conn(crate::session::read_conn(session))
    }

    pub(crate) fn from_conn(conn: &'a Connection) -> Self {
        Self {
            conn,
            mode: std::marker::PhantomData,
        }
    }

    pub fn insert_with_storage(
        &self,
        case_id: &CaseId,
        ds: &DataSource,
        storage: &DataSourceStorage,
    ) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        validate_storage_id(&ds.id.0)?;
        self.conn.execute(
            "INSERT INTO data_sources (
                id, case_id, name, kind, source_path, source_hash_sha256, hash_status,
                canonical_source_path, evidence_size, reader_kind, provenance_status,
                provenance_warnings, storage_model, source_db_rel_path, index_rel_path,
                staging_rel_path, platform, profile, import_state, schema_version, last_error
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21)",
            params![
                ds.id.0,
                case_id.0,
                ds.name,
                kind_to_str(&ds.kind),
                ds.source_path.display().to_string(),
                ds.provenance.source_hash_sha256.as_deref(),
                hash_status_to_str(&ds.provenance.hash_status),
                ds.provenance
                    .canonical_source_path
                    .as_ref()
                    .map(|path| path.display().to_string()),
                ds.provenance.evidence_size.map(i64::try_from).transpose()
                    .map_err(|error| crate::DbError::System(error.to_string()))?,
                ds.provenance.reader_kind.as_deref(),
                provenance_status_to_str(&ds.provenance.provenance_status),
                serde_json::to_string(&ds.provenance.warnings)
                    .map_err(|error| crate::DbError::System(error.to_string()))?,
                storage.storage_model,
                storage.source_db_rel_path,
                storage.index_rel_path,
                storage.staging_rel_path,
                storage.platform,
                storage.profile,
                storage.import_state,
                storage.schema_version,
                storage.last_error,
            ],
        )?;
        ForensicFingerprintRepo::<M>::from_conn(self.conn).upsert_if_available(
            &domain::ForensicFingerprint::for_data_source(&case_id.0, ds),
        )?;
        Ok(())
    }

    pub fn upsert_source_local_metadata(&self, case_id: &CaseId, ds: &DataSource) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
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
                    .map_err(|error| crate::DbError::System(error.to_string()))?,
                ds.provenance.reader_kind.as_deref(),
                provenance_status_to_str(&ds.provenance.provenance_status),
                serde_json::to_string(&ds.provenance.warnings)
                    .map_err(|error| crate::DbError::System(error.to_string()))?,
            ],
        )?;
        ForensicFingerprintRepo::<M>::from_conn(self.conn).upsert_if_available(
            &domain::ForensicFingerprint::for_data_source(&case_id.0, ds),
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

    pub fn find_ids_by_topology_scope(
        &self,
        case_id: &CaseId,
        scope_id: &str,
    ) -> DbResult<Vec<DataSourceId>> {
        let mut statement = self.conn.prepare(
            "SELECT membership.data_source_id
             FROM linux_topology_memberships AS membership
             JOIN linux_topology_scopes AS scope ON scope.id = membership.scope_id
             WHERE scope.id = ?1 AND scope.case_id = ?2
             ORDER BY membership.member_index ASC, membership.data_source_id ASC",
        )?;
        let rows = statement.query_map(params![scope_id, case_id.0], |row| {
            Ok(DataSourceId(row.get(0)?))
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn rename(&self, data_source_id: &DataSourceId, name: &str) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.conn.execute(
            "UPDATE data_sources SET name = ?1 WHERE id = ?2",
            params![name, data_source_id.0],
        )?;
        Ok(())
    }

    pub fn find_storage(
        &self,
        data_source_id: &DataSourceId,
    ) -> DbResult<Option<DataSourceStorage>> {
        let result = self.conn.query_row(
            "SELECT storage_model, source_db_rel_path, index_rel_path, staging_rel_path,
                    platform, profile, import_state, schema_version, last_error
             FROM data_sources WHERE id = ?1",
            params![data_source_id.0],
            |row| {
                Ok(DataSourceStorage {
                    storage_model: row.get(0)?,
                    source_db_rel_path: row.get(1)?,
                    index_rel_path: row.get(2)?,
                    staging_rel_path: row.get(3)?,
                    platform: row.get(4)?,
                    profile: row.get(5)?,
                    import_state: row.get(6)?,
                    schema_version: row.get(7)?,
                    last_error: row.get(8)?,
                })
            },
        );
        match result {
            Ok(storage) => Ok(Some(storage)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e.into()),
        }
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

    pub fn update_import_state(
        &self,
        data_source_id: &DataSourceId,
        import_state: &str,
        last_error: Option<&str>,
    ) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.conn.execute(
            "UPDATE data_sources
             SET import_state = ?1, last_error = ?2
             WHERE id = ?3",
            params![import_state, last_error, data_source_id.0],
        )?;
        Ok(())
    }

    pub fn update_source_hash(
        &self,
        data_source_id: &DataSourceId,
        source_hash: Option<&str>,
        status: DataSourceHashStatus,
    ) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        let updated = self.conn.execute(
            "UPDATE data_sources
             SET source_hash_sha256 = ?1, hash_status = ?2
             WHERE id = ?3",
            params![source_hash, hash_status_to_str(&status), data_source_id.0],
        )?;
        if updated != 1 {
            return Err(crate::connection::DbError::System(format!(
                "data source not found: {}",
                data_source_id.0
            )));
        }
        ForensicFingerprintRepo::<M>::from_conn(self.conn).update_content_sha256(
            domain::ForensicObjectType::DataSource,
            Some(&data_source_id.0),
            &data_source_id.0,
            source_hash,
        )?;
        Ok(())
    }

    pub fn update_schema_version(
        &self,
        data_source_id: &DataSourceId,
        schema_version: &str,
    ) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.conn.execute(
            "UPDATE data_sources SET schema_version = ?1 WHERE id = ?2",
            params![schema_version, data_source_id.0],
        )?;
        Ok(())
    }

    pub fn delete_cascade_with_audit(
        &self,
        data_source_id: &DataSourceId,
        details: &str,
    ) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        let tx = crate::atomic::AtomicWrite::new(self.conn)?;
        let case_id = delete_registered_data_source(&tx, data_source_id)?;
        AuditRepo::<M>::from_conn(self.conn).log_in_transaction_raw(
            &tx,
            Some(&case_id),
            "system",
            &AuditAction::DataSourceDelete,
            Some(&data_source_id.0),
            details,
        )?;
        tx.commit()?;
        Ok(())
    }
}

fn validate_storage_id(value: &str) -> DbResult<()> {
    if !value.is_empty()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        Ok(())
    } else {
        Err(crate::connection::DbError::System(format!(
            "data source '{}' cannot own a case-managed directory",
            value
        )))
    }
}

fn delete_registered_data_source(
    conn: &Connection,
    data_source_id: &DataSourceId,
) -> DbResult<String> {
    conn.query_row(
        "DELETE FROM data_sources WHERE id = ?1 RETURNING case_id",
        params![data_source_id.0],
        |row| row.get::<_, String>(0),
    )
    .optional()?
    .ok_or_else(|| {
        crate::connection::DbError::System(format!("data source not found: {}", data_source_id.0))
    })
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

#[cfg(test)]
#[path = "../../tests/unit/repositories/datasource_repo.rs"]
mod tests;

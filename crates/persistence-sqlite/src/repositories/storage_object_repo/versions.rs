use super::*;
use crate::repositories::{
    datasource_repo::DataSourceRepo, source_revision_repo::SourceRevisionRepo,
};
use domain::structure::{
    AcquisitionId, NativeObjectId, ObjectVersionId, RevisionConsistency, SourceRevisionRef,
    StorageObjectVersion, StorageObjectVersionKind,
};

impl<M: crate::CaseAccessMode> StorageObjectRepo<'_, M> {
    pub fn bind_version(
        &self,
        case_id: &str,
        source_id: &str,
        version: &StorageObjectVersion,
    ) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        version
            .validate()
            .map_err(|error| DbError::System(error.to_string()))?;
        let transaction = self
            .conn
            .is_autocommit()
            .then(|| self.conn.unchecked_transaction())
            .transpose()?;
        let object = self
            .find(&version.storage_object_id)?
            .ok_or_else(|| DbError::System("storage object missing".into()))?;
        if object.case_id != case_id {
            return Err(DbError::System("storage object case mismatch".into()));
        }
        require_source_case(self.conn, case_id, source_id)?;
        let revisions = SourceRevisionRepo::<M>::from_conn(self.conn);
        for parent in &version.parent_source_revisions {
            if parent.case_id != case_id {
                return Err(DbError::System(
                    "storage object parent revision belongs to another case".into(),
                ));
            }
            revisions.require_current(parent)?;
        }
        if version.version_kind == StorageObjectVersionKind::DerivedOutput {
            revisions.require_current_inputs(case_id, source_id)?;
            let mut parents = version.parent_source_revisions.clone();
            parents.sort_by(|a, b| a.source_id.cmp(&b.source_id));
            if revisions.inputs(case_id, source_id)? != parents {
                return Err(DbError::System("storage version inputs differ".into()));
            }
        }
        self.insert_version(case_id, version)?;
        self.conn.execute(
            "INSERT INTO storage_version_publications (version_id,source_id) VALUES (?1,?2)
             ON CONFLICT(version_id,source_id) DO NOTHING",
            params![version.id.0, source_id],
        )?;
        if let Some(transaction) = transaction {
            transaction.commit()?;
        }
        Ok(())
    }

    fn insert_version(&self, case_id: &str, version: &StorageObjectVersion) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        if let Some(prior) = self.version_by_id(case_id, &version.id.0)? {
            if prior != *version {
                return Err(DbError::System("storage object version changed".into()));
            }
            return Ok(());
        }
        let native_object_json = serde_json::to_string(&version.native_object_id)
            .map_err(|error| DbError::System(error.to_string()))?;
        let acquisition_json = serde_json::to_string(&version.acquisition_ids)
            .map_err(|error| DbError::System(error.to_string()))?;
        let parent_json = serde_json::to_string(&version.parent_source_revisions)
            .map_err(|error| DbError::System(error.to_string()))?;
        let native_json = serde_json::to_string(&version.native_versions)
            .map_err(|error| DbError::System(error.to_string()))?;
        self.conn.execute(
            "INSERT INTO storage_object_versions (
                id, storage_object_id, native_object_id_json,
                adapter_version, policy_version, mapping_digest,
                acquisition_ids_json, parent_source_revisions_json,
                native_versions_json, consistency, version_kind, case_id
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                version.id.0,
                version.storage_object_id,
                native_object_json,
                version.adapter_version,
                version.policy_version,
                version.mapping_digest,
                acquisition_json,
                parent_json,
                native_json,
                version.consistency.as_str(),
                version.version_kind.as_str(),
                case_id,
            ],
        )?;
        self.reconcile_identity(case_id, version, &native_json)
    }

    pub fn version_for_source(
        &self,
        case_id: &str,
        source_id: &str,
    ) -> DbResult<Option<StorageObjectVersion>> {
        require_source_case(self.conn, case_id, source_id)?;
        self.query_versions(
            "JOIN storage_version_publications p ON p.version_id=version.id
             WHERE p.source_id=?1 AND object.case_id=?2 AND version.version_kind='derived_output'
             ORDER BY p.sequence DESC LIMIT 1",
            params![source_id, case_id],
        )
        .map(|mut versions| versions.pop())
    }

    pub fn versions_for_source(
        &self,
        case_id: &str,
        source_id: &str,
    ) -> DbResult<Vec<StorageObjectVersion>> {
        require_source_case(self.conn, case_id, source_id)?;
        self.query_versions(
            "JOIN storage_version_publications p ON p.version_id=version.id
             WHERE p.source_id=?1 AND object.case_id=?2 ORDER BY p.sequence",
            params![source_id, case_id],
        )
    }

    pub fn versions_for_object(
        &self,
        case_id: &str,
        storage_object_id: &str,
    ) -> DbResult<Vec<StorageObjectVersion>> {
        self.query_versions(
            "WHERE version.storage_object_id=?1 AND object.case_id=?2
             ORDER BY version.created_at, version.id",
            params![storage_object_id, case_id],
        )
    }

    pub fn version_by_id(
        &self,
        case_id: &str,
        version_id: &str,
    ) -> DbResult<Option<StorageObjectVersion>> {
        self.query_versions(
            "WHERE version.id=?1 AND object.case_id=?2",
            params![version_id, case_id],
        )
        .map(|mut versions| versions.pop())
    }

    fn query_versions(
        &self,
        filter: &str,
        params: impl rusqlite::Params,
    ) -> DbResult<Vec<StorageObjectVersion>> {
        let sql = format!(
            "SELECT version.id, version.storage_object_id, version.native_object_id_json,
                    version.adapter_version, version.policy_version,
                    version.mapping_digest, version.acquisition_ids_json,
                    version.parent_source_revisions_json, version.native_versions_json,
                    version.consistency, version.version_kind
             FROM storage_object_versions AS version
             JOIN storage_objects AS object ON object.id=version.storage_object_id
             {filter}"
        );
        let mut statement = self.conn.prepare(&sql)?;
        let rows = statement.query_map(params, parse_version)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    fn reconcile_identity(
        &self,
        case_id: &str,
        version: &StorageObjectVersion,
        native_json: &str,
    ) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        let conflicting: bool = self.conn.query_row(
            "SELECT EXISTS(
                 SELECT 1 FROM storage_object_versions
                 WHERE storage_object_id=?1
                   AND native_versions_json=?2
                   AND mapping_digest<>?3
                   AND version_kind=?4
             )",
            params![
                version.storage_object_id,
                native_json,
                version.mapping_digest,
                version.version_kind.as_str(),
            ],
            |row| row.get(0),
        )?;
        if conflicting || version.consistency == RevisionConsistency::Conflicted {
            self.conn.execute(
                "UPDATE storage_objects
                 SET identity_state='conflicted', updated_at=datetime('now')
                 WHERE id=?1 AND case_id=?2 AND identity_state<>'conflicted'",
                params![version.storage_object_id, case_id],
            )?;
        } else {
            self.conn.execute(
                "UPDATE storage_objects
                 SET identity_state='proven', updated_at=datetime('now')
                 WHERE id=?1 AND case_id=?2 AND identity_state IN ('unproven', 'candidate')",
                params![version.storage_object_id, case_id],
            )?;
        }
        Ok(())
    }
}

fn parse_version(row: &rusqlite::Row<'_>) -> rusqlite::Result<StorageObjectVersion> {
    let native_object_json: String = row.get(2)?;
    let acquisition_json: String = row.get(6)?;
    let parent_json: String = row.get(7)?;
    let native_json: String = row.get(8)?;
    let consistency: String = row.get(9)?;
    let version_kind: String = row.get(10)?;
    Ok(StorageObjectVersion {
        id: ObjectVersionId(row.get(0)?),
        storage_object_id: row.get(1)?,
        native_object_id: parse_json::<NativeObjectId>(&native_object_json, "native object")?,
        adapter_version: row.get(3)?,
        policy_version: row.get(4)?,
        mapping_digest: row.get(5)?,
        acquisition_ids: parse_json::<Vec<AcquisitionId>>(&acquisition_json, "acquisition IDs")?,
        parent_source_revisions: parse_json::<Vec<SourceRevisionRef>>(
            &parent_json,
            "parent revisions",
        )?,
        native_versions: parse_json(&native_json, "native versions")?,
        consistency: RevisionConsistency::parse(&consistency)
            .ok_or_else(|| conversion_error(9, "invalid storage version consistency"))?,
        version_kind: StorageObjectVersionKind::parse(&version_kind)
            .ok_or_else(|| conversion_error(10, "invalid storage version kind"))?,
    })
}

fn parse_json<T: serde::de::DeserializeOwned>(value: &str, field: &str) -> rusqlite::Result<T> {
    serde_json::from_str(value)
        .map_err(|error| conversion_error(0, &format!("invalid storage version {field}: {error}")))
}

fn conversion_error(column: usize, message: &str) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(
        column,
        rusqlite::types::Type::Text,
        Box::new(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            message.to_owned(),
        )),
    )
}

fn require_source_case(
    conn: &rusqlite::Connection,
    case_id: &str,
    source_id: &str,
) -> DbResult<()> {
    let source_case = DataSourceRepo::<crate::ReadOnly>::from_conn(conn)
        .case_id(&domain::DataSourceId(source_id.into()))?;
    if source_case.0 != case_id {
        return Err(DbError::System(
            "storage version source belongs to another case".into(),
        ));
    }
    Ok(())
}

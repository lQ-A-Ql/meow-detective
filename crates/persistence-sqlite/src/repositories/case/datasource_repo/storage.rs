use super::{data_source_from_row, DataSourceRepo, DataSourceStorage};
use crate::{CaseAccessMode, DbResult};
use domain::{CaseId, DataSource, DataSourceId};
use rusqlite::{params, OptionalExtension, Row};

const SOURCE_AND_STORAGE: &str = "SELECT id, name, kind, source_path, imported_at,
    source_hash_sha256, hash_status, canonical_source_path, evidence_size, reader_kind,
    provenance_status, provenance_warnings, storage_model, source_db_rel_path, index_rel_path,
    staging_rel_path, platform, profile, import_state, schema_version, last_error
    FROM data_sources WHERE case_id = ?1";

fn storage(row: &Row<'_>) -> rusqlite::Result<DataSourceStorage> {
    Ok(DataSourceStorage {
        storage_model: row.get("storage_model")?,
        source_db_rel_path: row.get("source_db_rel_path")?,
        index_rel_path: row.get("index_rel_path")?,
        staging_rel_path: row.get("staging_rel_path")?,
        platform: row.get("platform")?,
        profile: row.get("profile")?,
        import_state: row.get("import_state")?,
        schema_version: row.get("schema_version")?,
        last_error: row.get("last_error")?,
    })
}

fn registration(row: &Row<'_>) -> rusqlite::Result<(DataSource, DataSourceStorage)> {
    Ok((data_source_from_row(row)?, storage(row)?))
}

impl<M: CaseAccessMode> DataSourceRepo<'_, M> {
    pub fn find_storage(&self, id: &DataSourceId) -> DbResult<Option<DataSourceStorage>> {
        Ok(self
            .conn
            .query_row(
                "SELECT storage_model, source_db_rel_path, index_rel_path, staging_rel_path,
                    platform, profile, import_state, schema_version, last_error
             FROM data_sources WHERE id = ?1",
                params![id.0],
                storage,
            )
            .optional()?)
    }

    pub fn find_by_case_with_storage(
        &self,
        case_id: &CaseId,
    ) -> DbResult<Vec<(DataSource, DataSourceStorage)>> {
        let mut statement = self.conn.prepare_cached(&format!(
            "{SOURCE_AND_STORAGE} ORDER BY imported_at DESC, name ASC"
        ))?;
        let rows = statement.query_map(params![case_id.0], registration)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn find_by_id_with_storage(
        &self,
        case_id: &CaseId,
        id: &DataSourceId,
    ) -> DbResult<Option<(DataSource, DataSourceStorage)>> {
        let mut statement = self
            .conn
            .prepare_cached(&format!("{SOURCE_AND_STORAGE} AND id = ?2"))?;
        Ok(statement
            .query_row(params![case_id.0, id.0], registration)
            .optional()?)
    }
}

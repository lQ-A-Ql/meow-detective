use rusqlite::params;
use std::collections::HashMap;

use persistence_sqlite::{DbError, DbResult};

use crate::session::SourceAccessMode;

use super::{
    query,
    validation::{validate_recovery, validate_scan},
    DeletedRecoveryHashAlgorithm, DeletedRecoveryRecord, DeletedRecoveryRepo, RecoveryRangeRecord,
    RecoveryScanRecord,
};

const MAX_HASH_RESULTS: u32 = 100;

impl<M: SourceAccessMode> DeletedRecoveryRepo<'_, M> {
    pub fn search_by_hash(
        &self,
        data_source_id: &str,
        algorithm: DeletedRecoveryHashAlgorithm,
        digest: &str,
        limit: u32,
    ) -> DbResult<Vec<(RecoveryScanRecord, DeletedRecoveryRecord)>> {
        if limit == 0 || limit > MAX_HASH_RESULTS {
            return Err(DbError::System(
                "recovery hash result limit must be between 1 and 100".to_string(),
            ));
        }
        let (column, expected_len) = match algorithm {
            DeletedRecoveryHashAlgorithm::Md5 => ("content_md5", 32),
            DeletedRecoveryHashAlgorithm::Sha1 => ("content_sha1", 40),
            DeletedRecoveryHashAlgorithm::Sha256 => ("content_sha256", 64),
        };
        if digest.len() != expected_len
            || !digest
                .bytes()
                .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
        {
            return Err(DbError::System(
                "recovery hash must be a normalized hexadecimal digest".to_string(),
            ));
        }
        let sql = format!(
            "SELECT scan.id, scan.data_source_id, scan.partition_index, scan.filesystem_type,
                    scan.filesystem_uuid, scan.parser_version, scan.log_kind,
                    scan.snapshot_identity_sha256, scan.state, scan.transaction_count,
                    scan.candidate_count, scan.warnings_json, scan.started_at, scan.completed_at,
                    recovery.id, recovery.inode, recovery.original_path, recovery.entry_type,
                    recovery.mode, recovery.mft_sequence, recovery.deleted_at_unix,
                    recovery.declared_size, recovery.recoverable_bytes, recovery.completeness,
                    recovery.recovery_method, recovery.confidence, recovery.allocation_state,
                    recovery.transaction_id, recovery.log_sequence, recovery.log_cycle,
                    recovery.content_md5, recovery.content_sha1, recovery.content_sha256,
                    recovery.warnings_json
             FROM deleted_file_recoveries AS recovery
             INNER JOIN filesystem_recovery_scans AS scan ON scan.id = recovery.scan_id
             WHERE scan.data_source_id = ?1 AND recovery.{column} = ?2
             ORDER BY scan.partition_index, CAST(recovery.inode AS INTEGER), recovery.id
             LIMIT ?3"
        );
        let transaction = crate::detail::AtomicWrite::new(self.conn)?;
        let matches = {
            let mut statement = transaction.prepare(&sql)?;
            let rows = statement.query_map(params![data_source_id, digest, limit], |row| {
                Ok((
                    query::scan_from_row(row)?,
                    query::RecoveryRowValues::from_row_at(row, 14)?,
                ))
            })?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        let mut ranges = ranges_for_matches(&transaction, &matches)?;
        let result = matches
            .into_iter()
            .map(|(scan, values)| {
                let recovery_ranges = ranges.remove(&values.id).unwrap_or_default();
                let recovery = values.into_record(recovery_ranges)?;
                validate_scan(&scan)?;
                validate_recovery(&recovery)?;
                Ok((scan, recovery))
            })
            .collect::<DbResult<_>>()?;
        transaction.commit()?;
        Ok(result)
    }
}

fn ranges_for_matches(
    connection: &rusqlite::Connection,
    matches: &[(RecoveryScanRecord, query::RecoveryRowValues)],
) -> DbResult<HashMap<String, Vec<RecoveryRangeRecord>>> {
    let mut ranges = HashMap::<String, Vec<RecoveryRangeRecord>>::new();
    if matches.is_empty() {
        return Ok(ranges);
    }
    let sql = format!(
        "SELECT recovery_id, ordinal, range_role, source_kind, logical_offset,
                source_offset, physical_offset, length, allocation_state, sha256
         FROM deleted_file_recovery_ranges
         WHERE recovery_id IN ({}) ORDER BY recovery_id, ordinal",
        crate::control::sql::placeholders(1, matches.len()),
    );
    let mut statement = connection.prepare(&sql)?;
    let mut rows = statement.query(rusqlite::params_from_iter(
        matches.iter().map(|(_, values)| &values.id),
    ))?;
    while let Some(row) = rows.next()? {
        ranges
            .entry(row.get(0)?)
            .or_default()
            .push(query::range_from_row(row, 1)?);
    }
    Ok(ranges)
}

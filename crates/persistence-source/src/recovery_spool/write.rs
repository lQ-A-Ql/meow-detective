use rusqlite::params;

use super::error::{ensure_supported_value_type, is_constraint_error, spool_error};
use super::{RecoverySpoolError, RocksdbRecoverySpool, SpoolPointInput, SpoolRangeInput};

impl RocksdbRecoverySpool {
    pub fn insert_point(&mut self, input: SpoolPointInput<'_>) -> Result<(), RecoverySpoolError> {
        self.ensure_writable()?;
        ensure_supported_value_type(input.value_type)?;
        let added_bytes = input
            .user_key
            .len()
            .checked_add(input.value.len())
            .ok_or_else(|| spool_error("point mutation byte count overflow"))?;
        self.reserve(added_bytes, true)?;
        let result = self
            .connection
            .prepare_cached(
                "INSERT INTO point_mutations (
                column_family_id, user_key, sequence, value_type, value,
                source_kind, file_number, level, physical_offset,
                primary_ordinal, secondary_ordinal
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            )
            .and_then(|mut statement| {
                statement.execute(params![
                    input.column_family_id,
                    input.user_key,
                    input.sequence,
                    input.value_type,
                    input.value,
                    input.provenance.source_kind.encoded(),
                    input.provenance.file_number,
                    input.provenance.level,
                    input.provenance.physical_offset,
                    input.provenance.primary_ordinal,
                    input.provenance.secondary_ordinal,
                ])
            });
        match result {
            Ok(_) => {
                self.point_count += 1;
                if input.value_type == 2 {
                    self.merge_count += 1;
                }
                self.raw_bytes += added_bytes as u64;
                Ok(())
            }
            Err(error) if is_constraint_error(&error) => Err(spool_error(
                "duplicate RocksDB point internal key across the active recovery set",
            )),
            Err(error) => Err(error.into()),
        }
    }

    pub fn insert_range(&mut self, input: SpoolRangeInput<'_>) -> Result<(), RecoverySpoolError> {
        self.ensure_writable()?;
        if input.start_key > input.end_key {
            return Err(spool_error(
                "range tombstone start key is after its end key",
            ));
        }
        let added_bytes = input
            .start_key
            .len()
            .checked_add(input.end_key.len())
            .ok_or_else(|| spool_error("range tombstone byte count overflow"))?;
        self.reserve(added_bytes, false)?;
        let result = self
            .connection
            .prepare_cached(
                "INSERT INTO range_tombstones (
                column_family_id, start_key, end_key, sequence,
                source_kind, file_number, level, physical_offset,
                primary_ordinal, secondary_ordinal
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            )
            .and_then(|mut statement| {
                statement.execute(params![
                    input.column_family_id,
                    input.start_key,
                    input.end_key,
                    input.sequence,
                    input.provenance.source_kind.encoded(),
                    input.provenance.file_number,
                    input.provenance.level,
                    input.provenance.physical_offset,
                    input.provenance.primary_ordinal,
                    input.provenance.secondary_ordinal,
                ])
            });
        match result {
            Ok(_) => {
                self.range_count += 1;
                self.range_bytes += added_bytes as u64;
                self.raw_bytes += added_bytes as u64;
                Ok(())
            }
            Err(error) if is_constraint_error(&error) => Err(spool_error(
                "duplicate RocksDB range-deletion internal key across the active recovery set",
            )),
            Err(error) => Err(error.into()),
        }
    }
}

use std::path::Path;

use rusqlite::{Connection, OpenFlags};

use super::row::{map_point, map_point_ref, map_range, validate_point, validate_range};
use super::{RecoverySpoolError, RocksdbRecoverySpool, SpoolPoint, SpoolPointRef, SpoolRange};

/// A sealed spool's read capability, suitable for scoped parallel visitors.
///
/// Each column visitor opens its own private read-only connection. The borrowed
/// lifetime prevents removal of the spool while those visitors are running.
#[derive(Clone, Copy)]
pub struct RocksdbRecoverySpoolReader<'spool> {
    path: &'spool Path,
}

impl<'spool> RocksdbRecoverySpoolReader<'spool> {
    pub(super) fn new(path: &'spool Path) -> Self {
        Self { path }
    }

    pub fn visit_point_rows_for_column<E>(
        &self,
        column_family_id: u32,
        mut visit: impl FnMut(SpoolPointRef<'_>) -> Result<(), E>,
    ) -> Result<(), E>
    where
        E: From<RecoverySpoolError>,
    {
        let connection = Connection::open_with_flags(
            self.path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(RecoverySpoolError::from)?;
        connection
            .execute_batch("PRAGMA query_only=ON; PRAGMA temp_store=MEMORY;")
            .map_err(RecoverySpoolError::from)?;
        let mut statement = connection
            .prepare(
                "SELECT column_family_id, user_key, sequence, value_type, value,
                        source_kind, file_number, level, physical_offset,
                        primary_ordinal, secondary_ordinal
                 FROM point_mutations
                 WHERE column_family_id = ?1
                 ORDER BY column_family_id, user_key, sequence DESC, value_type DESC",
            )
            .map_err(RecoverySpoolError::from)?;
        let mut rows = statement
            .query([column_family_id])
            .map_err(RecoverySpoolError::from)?;
        while let Some(row) = rows.next().map_err(RecoverySpoolError::from)? {
            visit(map_point_ref(row)?)?;
        }
        Ok(())
    }
}

impl RocksdbRecoverySpool {
    pub fn load_ranges(&self) -> Result<Vec<SpoolRange>, RecoverySpoolError> {
        self.ensure_sealed()?;
        let mut statement = self.connection.prepare(
            "SELECT column_family_id, start_key, end_key, sequence,
                    source_kind, file_number, level, physical_offset,
                    primary_ordinal, secondary_ordinal
             FROM range_tombstones
             ORDER BY column_family_id, start_key, sequence DESC",
        )?;
        let rows = statement.query_map([], map_range)?;
        rows.collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .map(validate_range)
            .collect()
    }

    pub fn visit_point_groups<E>(
        &self,
        mut visit: impl FnMut(&[SpoolPoint]) -> Result<(), E>,
    ) -> Result<(), E>
    where
        E: From<RecoverySpoolError>,
    {
        self.ensure_sealed()?;
        let mut statement = self
            .connection
            .prepare(
                "SELECT column_family_id, user_key, sequence, value_type, value,
                        source_kind, file_number, level, physical_offset,
                        primary_ordinal, secondary_ordinal
                 FROM point_mutations
                 ORDER BY column_family_id, user_key, sequence DESC, value_type DESC",
            )
            .map_err(RecoverySpoolError::from)?;
        let mut rows = statement.query([]).map_err(RecoverySpoolError::from)?;
        let mut group = Vec::new();
        while let Some(row) = rows.next().map_err(RecoverySpoolError::from)? {
            let point = validate_point(map_point(row).map_err(RecoverySpoolError::from)?)?;
            let belongs_to_group = group.first().is_none_or(|first: &SpoolPoint| {
                first.column_family_id == point.column_family_id && first.user_key == point.user_key
            });
            if !belongs_to_group {
                visit(&group)?;
                group.clear();
            }
            group.push(point);
        }
        if !group.is_empty() {
            visit(&group)?;
        }
        Ok(())
    }

    pub fn point_column_family_ids(&self) -> Result<Vec<u32>, RecoverySpoolError> {
        self.ensure_sealed()?;
        let mut statement = self
            .connection
            .prepare("SELECT DISTINCT column_family_id FROM point_mutations ORDER BY 1")?;
        let column_family_ids = statement
            .query_map([], |row| row.get(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(column_family_ids)
    }
}

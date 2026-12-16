use std::path::{Path, PathBuf};

use rusqlite::Connection;

use super::error::spool_error;
use super::reader::RocksdbRecoverySpoolReader;
use super::schema::{configure_connection, create_schema};
use super::{
    RecoverySpoolError, MAX_POINT_MUTATIONS, MAX_RANGE_TOMBSTONES, MAX_RAW_BYTES,
    MAX_RESIDENT_RANGE_BYTES,
};

/// A source-scoped, bounded temporary mutation spool with private storage.
///
/// Sealing ends writes and enables reads. Dropping the owner closes the database
/// before removing its temporary directory, including on unsuccessful recovery.
pub struct RocksdbRecoverySpool {
    pub(super) connection: Connection,
    _directory: tempfile::TempDir,
    path: PathBuf,
    pub(super) point_count: u64,
    pub(super) range_count: u64,
    pub(super) merge_count: u64,
    pub(super) range_bytes: u64,
    pub(super) raw_bytes: u64,
    sealed: bool,
}

impl RocksdbRecoverySpool {
    pub fn create(
        case_root: &Path,
        data_source_id: &domain::DataSourceId,
    ) -> Result<Self, RecoverySpoolError> {
        let root = crate::control::source_staging_dir(case_root, data_source_id)?;
        std::fs::create_dir_all(&root)?;
        let directory = tempfile::Builder::new()
            .prefix("ceph-rocksdb-recovery-")
            .tempdir_in(&root)?;
        let path = directory.path().join("spool.sqlite");
        let connection = Connection::open(&path)?;
        configure_connection(&connection)?;
        create_schema(&connection)?;
        connection.execute_batch("BEGIN IMMEDIATE")?;
        Ok(Self {
            connection,
            _directory: directory,
            path,
            point_count: 0,
            range_count: 0,
            merge_count: 0,
            range_bytes: 0,
            raw_bytes: 0,
            sealed: false,
        })
    }

    pub fn seal(&mut self) -> Result<(), RecoverySpoolError> {
        if self.sealed {
            return Err(spool_error("recovery spool was sealed more than once"));
        }
        self.connection
            .execute_batch("COMMIT; PRAGMA locking_mode=NORMAL;")?;
        self.sealed = true;
        Ok(())
    }

    /// Returns a shareable read capability that cannot outlive this sealed spool.
    pub fn reader(&self) -> Result<RocksdbRecoverySpoolReader<'_>, RecoverySpoolError> {
        self.ensure_sealed()?;
        Ok(RocksdbRecoverySpoolReader::new(&self.path))
    }

    pub fn point_count(&self) -> u64 {
        self.point_count
    }

    pub fn range_count(&self) -> u64 {
        self.range_count
    }

    pub fn merge_count(&self) -> u64 {
        self.merge_count
    }

    pub fn raw_bytes(&self) -> u64 {
        self.raw_bytes
    }

    pub(super) fn reserve(
        &self,
        added_bytes: usize,
        point: bool,
    ) -> Result<(), RecoverySpoolError> {
        let next_count = if point {
            self.point_count.checked_add(1)
        } else {
            self.range_count.checked_add(1)
        }
        .ok_or_else(|| spool_error("recovery spool mutation count overflow"))?;
        let limit = if point {
            MAX_POINT_MUTATIONS
        } else {
            MAX_RANGE_TOMBSTONES
        };
        if next_count > limit {
            return Err(RecoverySpoolError::Unsupported(format!(
                "RocksDB recovery spool exceeds the {limit} {} limit",
                if point {
                    "point-mutation"
                } else {
                    "range-tombstone"
                }
            )));
        }
        if !point {
            let next_range_bytes = self
                .range_bytes
                .checked_add(added_bytes as u64)
                .ok_or_else(|| spool_error("recovery spool range byte count overflow"))?;
            if next_range_bytes > MAX_RESIDENT_RANGE_BYTES {
                return Err(RecoverySpoolError::Unsupported(format!(
                    "RocksDB recovery spool exceeds the {MAX_RESIDENT_RANGE_BYTES} resident range-byte limit"
                )));
            }
        }
        let next_bytes = self
            .raw_bytes
            .checked_add(added_bytes as u64)
            .ok_or_else(|| spool_error("recovery spool raw byte count overflow"))?;
        if next_bytes > MAX_RAW_BYTES {
            return Err(RecoverySpoolError::Unsupported(format!(
                "RocksDB recovery spool exceeds the {MAX_RAW_BYTES} raw-byte limit"
            )));
        }
        Ok(())
    }

    pub(super) fn ensure_sealed(&self) -> Result<(), RecoverySpoolError> {
        if self.sealed {
            Ok(())
        } else {
            Err(spool_error("recovery spool must be sealed before reading"))
        }
    }

    pub(super) fn ensure_writable(&self) -> Result<(), RecoverySpoolError> {
        if self.sealed {
            Err(spool_error(
                "recovery spool is sealed and cannot accept mutations",
            ))
        } else {
            Ok(())
        }
    }
}

impl Drop for RocksdbRecoverySpool {
    fn drop(&mut self) {
        if !self.sealed {
            let _ = self.connection.execute_batch("ROLLBACK");
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/recovery_spool/spool.rs"]
mod tests;

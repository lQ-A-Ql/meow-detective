use std::path::Path;

use domain::DataSourceId;
use rusqlite::Connection;

use super::{ReadOnlySourceStorageHandle, ReadWriteSourceStorageHandle, StorageRuntimeError};

pub fn open_source_for_build(
    connection: &Connection,
    source: &DataSourceId,
) -> Result<ReadWriteSourceStorageHandle, StorageRuntimeError> {
    let root = crate::control::bound_source_generation_root(connection, source)
        .map_err(StorageRuntimeError::Control)?;
    super::open_source_read_write_at_path(root)
}

pub fn open_source_read_only_from_source_db_path(
    path: &Path,
    source: &DataSourceId,
) -> Result<ReadOnlySourceStorageHandle, StorageRuntimeError> {
    let case_root = path
        .ancestors()
        .nth(3)
        .ok_or_else(|| StorageRuntimeError::InvalidRoot(path.to_path_buf()))?;
    super::open_source_read_only(case_root, &source.0)
}

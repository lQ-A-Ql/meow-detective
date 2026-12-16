use std::path::Path;

use crate::session::{write_conn, SourceWriteAccess};
use domain::DataSourceId;

use super::{ReadOnlySourceStorageHandle, ReadWriteSourceStorageHandle, StorageRuntimeError};

pub fn open_source_for_build(
    access: &(impl SourceWriteAccess + ?Sized),
    source: &DataSourceId,
) -> Result<ReadWriteSourceStorageHandle, StorageRuntimeError> {
    let root =
        crate::control::generation::bound_source_generation_root_raw(write_conn(access), source)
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

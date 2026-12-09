use std::path::Path;

use domain::DataSourceId;

use super::{ReadOnlySourceStorageHandle, ReadOnlyStorageRuntime, StorageRuntimeError};

pub fn require_source_generation_store(
    case_root: impl AsRef<Path>,
    source_id: &str,
    generation_name: &str,
) -> Result<std::sync::Arc<persistence_fjall::SourceStore>, StorageRuntimeError> {
    let handle = open_source_generation_read_only(case_root, source_id, generation_name)?;
    super::registry::open_shared_source_store(
        handle.source_root(),
        persistence_fjall::DatabaseConfig::default(),
    )
}

pub fn open_source_generation_read_only(
    case_root: impl AsRef<Path>,
    source_id: &str,
    generation_name: &str,
) -> Result<ReadOnlySourceStorageHandle, StorageRuntimeError> {
    let root = case_root.as_ref();
    let source = DataSourceId(source_id.into());
    crate::control::identity::validate_source_storage_id(&source)
        .map_err(StorageRuntimeError::Control)?;
    crate::control::generation::validate_generation_name(generation_name)
        .map_err(StorageRuntimeError::Control)?;
    let case = persistence_sqlite::open_existing_case_read_only(&root.join("app.db"))
        .map_err(StorageRuntimeError::Control)?;
    let database = crate::control::registered_source_db_path(&case, root, &source)
        .map_err(StorageRuntimeError::Control)?;
    let _control = crate::control::open_registered_source_db_read_only(&case, root, &source)
        .map_err(StorageRuntimeError::Control)?;
    let directory = database
        .parent()
        .ok_or_else(|| StorageRuntimeError::InvalidRoot(database.clone()))?;
    let path = crate::control::safe_existing_case_path(root, &directory.join(generation_name))
        .map_err(StorageRuntimeError::Control)?;
    let expected = directory
        .canonicalize()
        .map_err(crate::fjall::FjallStorageError::Io)?;
    if path.parent() != Some(expected.as_path()) {
        return Err(StorageRuntimeError::InvalidRoot(path));
    }
    let handle = ReadOnlyStorageRuntime::open(&path)?.source();
    handle.generation_manifest(source_id)?;
    Ok(handle)
}

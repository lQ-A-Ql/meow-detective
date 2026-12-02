use std::{path::Path, sync::atomic::AtomicBool};

use import_core::native_catalog_service::{validate_published_catalog_result, CatalogBuildResult};

use super::{super::RuntimeError, errors::catalog_error};

pub fn validate_result(
    result: &CatalogBuildResult,
    connection: &rusqlite::Connection,
    root: &Path,
    cancel: &AtomicBool,
) -> Result<(), RuntimeError> {
    validate_published_catalog_result(result, connection, root, cancel).map_err(catalog_error)
}

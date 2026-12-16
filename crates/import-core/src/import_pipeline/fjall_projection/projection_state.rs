use crate::native_catalog_service::NativeCatalogError as CatalogBuildError;
use persistence_source::store as meta;

pub(super) fn publish_projection_marker(
    source: &persistence_source::runtime::ReadWriteSourceStorageHandle,
    source_id: &str,
) -> Result<String, CatalogBuildError> {
    Ok(meta::publish_source_projection_complete(source, source_id)?)
}

pub(super) fn ensure_projection_building(
    source: &persistence_source::runtime::ReadWriteSourceStorageHandle,
    source_id: &str,
    family: &str,
) -> Result<(), CatalogBuildError> {
    Ok(meta::ensure_projection_building(source, source_id, family)?)
}

pub(super) fn catalog_projection_is_published(
    source: &persistence_source::runtime::ReadWriteSourceStorageHandle,
    source_id: &str,
) -> Result<bool, CatalogBuildError> {
    Ok(meta::is_catalog_projection_published(source, source_id)?)
}

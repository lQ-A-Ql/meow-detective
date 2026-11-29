use domain::{
    structure::{canonical_identity, SourceRevisionRef},
    DataSourceId, DataSourceKind,
};
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo, source_revision_repo::SourceRevisionRepo,
    storage_object_repo::StorageObjectRepo,
};

use super::RegisteredMappingError;

pub fn registered_block_view_id(
    connection: &rusqlite::Connection,
    source: &SourceRevisionRef,
) -> Result<String, RegisteredMappingError> {
    SourceRevisionRepo::new(connection).require_current(source)?;
    let kind =
        DataSourceRepo::new(connection).source_kind(&DataSourceId(source.source_id.clone()))?;
    if matches!(kind, DataSourceKind::Raw | DataSourceKind::E01) {
        return Ok(canonical_identity("registered-backing-view-v1", source)?);
    }
    let version = StorageObjectRepo::new(connection)
        .version_for_source(&source.case_id, &source.source_id)?
        .ok_or(RegisteredMappingError::MissingVersion)?;
    match kind {
        DataSourceKind::LvmLogicalVolume => Ok(canonical_identity(
            "registered-lvm-view-v1",
            &(source, &version.id, "native-lv-range/1"),
        )?),
        DataSourceKind::MdRaid => Ok(canonical_identity(
            "registered-md-view-v1",
            &(
                source,
                &version.id,
                fs_lvm::mdraid::read_plan::MD_READ_PLAN_VERSION,
            ),
        )?),
        DataSourceKind::CephRbd => Ok(canonical_identity(
            "registered-rbd-view-v1",
            &(source, &version.id, &version.adapter_version),
        )?),
        _ => Err(RegisteredMappingError::Unsupported),
    }
}

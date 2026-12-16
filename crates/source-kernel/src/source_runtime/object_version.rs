use domain::structure::{SourceRevisionRef, StorageObjectVersion, StorageObjectVersionKind};
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::repositories::StorageObjectRepo;
use persistence_sqlite::DbError;
use persistence_sqlite::DbResult;

pub fn for_revision(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    source: &SourceRevisionRef,
) -> DbResult<Option<StorageObjectVersion>> {
    let revision = SourceRevisionRepo::new(connection)
        .find_revision(source)?
        .ok_or_else(|| DbError::System("native object source revision is missing".into()))?;
    let objects = StorageObjectRepo::new(connection);
    if DataSourceRepo::new(connection)
        .source_kind(&domain::DataSourceId(source.source_id.clone()))?
        != domain::DataSourceKind::CephRbd
    {
        return revision
            .metadata_identity
            .as_deref()
            .map(|identity| objects.version_by_id(&source.case_id, identity))
            .transpose()
            .map(Option::flatten);
    }
    let versions = objects.versions_for_source(&source.case_id, &source.source_id)?;
    let mut matching = versions.into_iter().filter(|version| {
        let identity = crate::derived_source_catalog::catalog_fingerprint(&version.mapping_sha256);
        version.version_kind == StorageObjectVersionKind::DerivedOutput
            && version.native_object_id.adapter == "ceph-rbd"
            && revision.metadata_identity.as_deref() == Some(identity.as_str())
    });
    let version = matching.next();
    if matching.next().is_some() {
        return Err(DbError::System(
            "native object revision has ambiguous versions".into(),
        ));
    }
    Ok(version)
}

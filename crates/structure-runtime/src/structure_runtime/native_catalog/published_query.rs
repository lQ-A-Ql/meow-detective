use std::{path::Path, sync::atomic::AtomicBool};

use domain::{
    structure::SourceCaptureRef, CaseId, DataSourceId, DataSourceKind, DataSourcePlatform,
};
use persistence_sqlite::repositories::{
    catalog_publication_repo::CatalogPublicationRepo, datasource_repo::DataSourceRepo,
    source_revision_repo::SourceRevisionRepo,
};

use super::{
    super::RuntimeError,
    published_result::{PublishedCatalogPublication, PublishedCatalogResult},
};

pub(super) fn query(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    capture: &SourceCaptureRef,
    cancel: &AtomicBool,
) -> Result<PublishedCatalogResult, RuntimeError> {
    source_kernel::source_runtime::range_view::check_active(cancel, None)
        .map_err(super::super::proof_state::classify)?;
    capture
        .validate()
        .map_err(|_| RuntimeError::InvalidDefinition)?;
    let revisions = SourceRevisionRepo::new(connection);
    revisions
        .require_current(&capture.source)
        .map_err(super::errors::database_error)?;
    let (_, content) = revisions.current(&capture.source.case_id, &capture.source.source_id)?;
    if content.acquisition_id != capture.acquisition_id {
        return Err(RuntimeError::InvalidOutput);
    }
    let id = DataSourceId(capture.source.source_id.clone());
    let sources = DataSourceRepo::new(connection);
    let source_kind = sources.source_kind(&id)?;
    let storage = sources
        .find_storage(&id)?
        .ok_or(RuntimeError::InvalidDefinition)?;
    if sources.case_id(&id)? != CaseId(capture.source.case_id.clone()) {
        return Err(RuntimeError::InvalidOutput);
    }
    if storage.import_state != "ready" {
        return Err(RuntimeError::Target(
            domain::structure::TargetFailure::MissingEvidence {
                requirement: domain::structure::EvidenceRequirement::ReferencedContent,
            },
        ));
    }
    if !matches!(
        source_kind,
        DataSourceKind::MdRaid
            | DataSourceKind::LvmLogicalVolume
            | DataSourceKind::BtrfsPool
            | DataSourceKind::CephRbd
            | DataSourceKind::CephFs
    ) {
        return imported(connection, root, capture, cancel, source_kind);
    }
    persistence_source::publication::catalog_publication::verify_registered_catalog(
        connection,
        root,
        &CaseId(capture.source.case_id.clone()),
        &id,
    )
    .map_err(|error| RuntimeError::Io(std::io::Error::other(error)))?;
    let publication = CatalogPublicationRepo::new(connection)
        .find(&id)?
        .filter(|publication| publication.state == "published")
        .ok_or(RuntimeError::InvalidOutput)?;
    let native = persistence_source::runtime::open_source_read_only(root, &id.0)
        .and_then(|native| native.catalog_handle(&id.0))
        .map_err(|error| RuntimeError::Io(std::io::Error::other(error)))?;
    let manifest = native
        .verified_catalog_manifest(&id.0, cancel)
        .map_err(|error| RuntimeError::Io(std::io::Error::other(error)))?;
    let namespace = import_core::native_catalog_service::published_namespace_locator(
        root,
        &capture.source,
        512,
        1024 * 1024,
    )
    .map_err(super::errors::catalog_error)?;
    let platform = DataSourcePlatform::from_storage_str(Some(&storage.platform))
        .map_err(|_| RuntimeError::InvalidOutput)?
        .as_storage_str()
        .into();
    let result = PublishedCatalogResult {
        capture: capture.clone(),
        source_kind,
        platform,
        manifest,
        namespace,
        publication: PublishedCatalogPublication::Derived(publication.into()),
    };
    source_kernel::source_runtime::range_view::check_active(cancel, None)
        .map_err(super::super::proof_state::classify)?;
    Ok(result)
}

fn imported(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    capture: &SourceCaptureRef,
    cancel: &AtomicBool,
    source_kind: DataSourceKind,
) -> Result<PublishedCatalogResult, RuntimeError> {
    let result = import_core::native_catalog_service::published_catalog_result(
        connection, root, capture, cancel,
    )
    .map_err(super::errors::catalog_error)?;
    Ok(PublishedCatalogResult {
        capture: result.capture,
        source_kind,
        platform: result.platform.as_storage_str().into(),
        manifest: result.publication.manifest.clone(),
        publication: PublishedCatalogPublication::Imported(result.publication),
        namespace: result.namespace.ok_or(RuntimeError::Target(
            domain::structure::TargetFailure::UnsupportedFeature {
                capability: domain::structure::CapabilityKind::Namespace,
            },
        ))?,
    })
}

use std::{path::Path, sync::atomic::AtomicBool};

use ceph_reconstruction::ceph_reconstruction::read_cephfs_presence_evidence;
use domain::{structure::SourceCaptureRef, CaseId, DataSourceId, DataSourceKind};
use persistence_source::repositories::{
    ceph_bluestore_omap_repo::CephBluestoreOmapRepo, ceph_osd_repo::CephOsdRepo,
    ceph_rocksdb_latest_state_repo::CephRocksdbLatestStateRepo,
};
use persistence_sqlite::repositories::{
    catalog_publication_repo::CatalogPublicationRepo, datasource_repo::DataSourceRepo,
    source_revision_repo::SourceRevisionRepo,
};

use super::super::{native_catalog::PublishedCatalogPublication, RuntimeError};
use super::{NativeCephInventory, NativeCephKvState, NativeCephSourceEvidence};

pub(super) fn query(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    capture: &SourceCaptureRef,
    cancel: &AtomicBool,
) -> Result<Option<NativeCephSourceEvidence>, RuntimeError> {
    require_capture(connection, capture)?;
    source_kernel::source_runtime::range_view::check_active(cancel, None)
        .map_err(super::super::proof_state::classify)?;
    let id = DataSourceId(capture.source.source_id.clone());
    let sources = DataSourceRepo::new(connection);
    let storage = sources
        .find_storage(&id)?
        .ok_or(RuntimeError::InvalidOutput)?;
    let platform = domain::DataSourcePlatform::from_storage_str(Some(&storage.platform))
        .map_err(|_| RuntimeError::InvalidOutput)?
        .as_storage_str()
        .to_string();
    if !matches!(storage.import_state.as_str(), "ready" | "ready_metadata") {
        return Err(super::errors::missing(
            domain::structure::EvidenceRequirement::ReferencedContent,
        ));
    }
    let control =
        persistence_source::control::open_registered_source_db_read_only(connection, root, &id)?;
    let inventories = load_inventories(&control, &id, cancel)?;
    super::inventory_dependencies::require(connection, &control, capture, &inventories)?;
    let presence = read_cephfs_presence_evidence(&id, &control).map_err(super::errors::native)?;
    let source_kind = sources.source_kind(&id)?;
    if inventories.is_empty()
        && presence.fsmap.is_none()
        && presence.mdsmap.is_none()
        && presence.fsmap_error.is_none()
        && presence.mdsmap_error.is_none()
        && source_kind != DataSourceKind::CephFs
    {
        return Ok(None);
    }
    let (publication, manifest) = match source_kind {
        DataSourceKind::MdRaid
        | DataSourceKind::LvmLogicalVolume
        | DataSourceKind::BtrfsPool
        | DataSourceKind::CephRbd
        | DataSourceKind::CephFs => {
            persistence_source::publication::catalog_publication::verify_registered_catalog(
                connection,
                root,
                &CaseId(capture.source.case_id.clone()),
                &id,
            )
            .map_err(super::errors::native)?;
            let publication = CatalogPublicationRepo::new(connection)
                .find(&id)?
                .filter(|record| record.state == "published")
                .ok_or(RuntimeError::InvalidOutput)?;
            let native = persistence_source::runtime::open_source_read_only(root, &id.0)
                .and_then(|native| native.catalog_handle(&id.0))
                .map_err(super::errors::native)?;
            let manifest = native
                .verified_catalog_manifest(&id.0, cancel)
                .map_err(super::errors::native)?;
            (
                PublishedCatalogPublication::Derived(publication.into()),
                manifest,
            )
        }
        _ => {
            let published = import_core::native_catalog_service::published_catalog_result(
                connection, root, capture, cancel,
            )
            .map_err(super::errors::native)?;
            (
                PublishedCatalogPublication::Imported(published.publication.clone()),
                published.publication.manifest,
            )
        }
    };
    let namespace = namespace(connection, &control, root, capture, &source_kind)?;
    require_capture(connection, capture)?;
    Ok(Some(NativeCephSourceEvidence {
        capture: capture.clone(),
        source_kind,
        platform,
        publication,
        manifest,
        inventories,
        presence,
        namespace,
    }))
}

fn namespace(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    control: &(impl persistence_source::SourceReadAccess + ?Sized),
    root: &Path,
    capture: &SourceCaptureRef,
    kind: &DataSourceKind,
) -> Result<Option<import_core::native_catalog_service::CatalogNamespaceLocator>, RuntimeError> {
    if *kind != DataSourceKind::CephFs {
        return Ok(None);
    }
    let source = persistence_source::repositories::datasource_repo::DataSourceRepo::new(control)
        .find_by_case(&CaseId(capture.source.case_id.clone()))?
        .into_iter()
        .find(|source| source.id.0 == capture.source.source_id)
        .ok_or(RuntimeError::InvalidOutput)?;
    ceph_reconstruction::ceph_reconstruction::verify_cephfs_published_source(
        connection, root, &source,
    )
    .map_err(super::errors::cephfs)?;
    Ok(Some(
        import_core::native_catalog_service::published_namespace_locator(
            root,
            &capture.source,
            512,
            1024 * 1024,
        )
        .map_err(super::errors::native)?,
    ))
}

fn load_inventories(
    control: &(impl persistence_source::SourceReadAccess + ?Sized),
    id: &DataSourceId,
    cancel: &AtomicBool,
) -> Result<Vec<NativeCephInventory>, RuntimeError> {
    let mut result = Vec::new();
    for record in CephOsdRepo::new(control).find_by_data_source(&id.0)? {
        source_kernel::source_runtime::range_view::check_active(cancel, None)
            .map_err(super::super::proof_state::classify)?;
        let omap = CephBluestoreOmapRepo::new(control).find_aggregate(&record.id)?;
        let kv = CephRocksdbLatestStateRepo::new(control)
            .find(&record.id)?
            .into_iter()
            .map(|state| NativeCephKvState {
                column_family_id: state.column_family_id,
                column_family_name: state.column_family_name,
                largest_sequence: state.largest_sequence,
                latest_state_sha256: state.latest_state_sha256,
                complete: state.scan_complete,
            })
            .collect();
        result.push(NativeCephInventory {
            inventory_id: record.id,
            osd_id: record.whoami,
            osd_uuid: record.osd_uuid,
            ceph_fsid: record.ceph_fsid,
            device_role: record.device_role,
            semantic_sha256: omap
                .as_ref()
                .map(|value| value.scan.semantic_sha256.clone()),
            omap_sha256: omap.map(|value| value.scan.omap_sha256),
            kv,
        });
    }
    result.sort_by(|left, right| left.inventory_id.cmp(&right.inventory_id));
    Ok(result)
}

pub(super) fn require_capture(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    capture: &SourceCaptureRef,
) -> Result<(), RuntimeError> {
    capture
        .validate()
        .map_err(|_| RuntimeError::InvalidOutput)?;
    let sources = DataSourceRepo::new(connection);
    let id = DataSourceId(capture.source.source_id.clone());
    if sources.case_id(&id)?.0 != capture.source.case_id {
        return Err(RuntimeError::InvalidOutput);
    }
    let revisions = SourceRevisionRepo::new(connection);
    revisions
        .require_current(&capture.source)
        .map_err(super::errors::database)?;
    let (_, content) = revisions.current(&capture.source.case_id, &capture.source.source_id)?;
    if content.acquisition_id != capture.acquisition_id {
        return Err(super::errors::changed());
    }
    Ok(())
}

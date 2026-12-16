use std::{collections::BTreeSet, path::Path};

use domain::structure::{EvidenceRequirement, SourceCaptureRef};
use persistence_source::repositories::ceph_osd_device_binding_repo::CephOsdDeviceBindingRepo;
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo, source_revision_repo::SourceRevisionRepo,
};

use super::super::RuntimeError;
use super::NativeCephInventory;

pub(super) fn require(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    control: &(impl persistence_source::SourceReadAccess + ?Sized),
    capture: &SourceCaptureRef,
    inventories: &[NativeCephInventory],
) -> Result<(), RuntimeError> {
    if inventories.is_empty() {
        return Ok(());
    }
    let sources = DataSourceRepo::new(connection);
    let mut allowed = BTreeSet::new();
    for source in SourceRevisionRepo::new(connection).dependency_revisions(&capture.source)? {
        let id = domain::DataSourceId(source.source_id);
        let kind = match sources.source_kind(&id)? {
            domain::DataSourceKind::Raw => "raw",
            domain::DataSourceKind::E01 => "e01",
            _ => continue,
        };
        allowed.insert((
            Path::new(&sources.source_path(&id)?).canonicalize()?,
            kind.to_owned(),
        ));
    }
    let bindings = CephOsdDeviceBindingRepo::new(control);
    for inventory in inventories {
        let Some(device) = bindings
            .find_source_bound_device(&capture.source.source_id, &inventory.inventory_id)?
        else {
            return Err(super::errors::missing(EvidenceRequirement::BackingVersion));
        };
        for physical in device.binding.physical_volumes {
            if !allowed.contains(&(
                Path::new(&physical.canonical_source_path).canonicalize()?,
                physical.source_kind,
            )) {
                return Err(super::errors::missing(EvidenceRequirement::BackingVersion));
            }
        }
    }
    Ok(())
}

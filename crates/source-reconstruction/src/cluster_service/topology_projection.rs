use super::Result;
use domain::{structure::SourceCaptureRef, DataSourceId};
use persistence_source::repositories::FileRepo;

mod ceph;
mod facts;
mod helpers;
mod host;
mod kubernetes;
mod provenance;
mod pve;

pub use facts::{SourceTopologyFacts, TopologyAssertionRecord};

/// Observe one published source without changing source or case storage.
///
/// The caller owns publication validation and capture lifetime. Shared scope
/// records are candidates for this source; publishing them must merge members.
pub fn observe_source_topology(
    source_connection: &(impl persistence_source::SourceReadAccess + ?Sized),
    capture: &SourceCaptureRef,
    projection_id: &str,
    member_index: u32,
) -> Result<SourceTopologyFacts> {
    let source = DataSourceId(capture.source.source_id.clone());
    let mut facts = SourceTopologyFacts::new(capture.clone(), projection_id, member_index);
    host::observe(&mut facts);
    let (pve_files, kubernetes_inventory) = observe_catalog(source_connection, &source)?;
    pve::observe(&mut facts, pve_files);
    kubernetes::observe(&mut facts, source_connection, kubernetes_inventory)?;
    ceph::observe(&mut facts, source_connection)?;
    facts.assertions = provenance::collect(&facts);
    Ok(facts)
}

fn observe_catalog(
    connection: &(impl persistence_source::SourceReadAccess + ?Sized),
    source: &DataSourceId,
) -> Result<(
    Vec<domain::FileEntry>,
    super::kubernetes_inventory::KubernetesMemberArtifactInventory,
)> {
    let mut pve_files = Vec::new();
    let mut kubernetes = super::kubernetes_inventory::MemberArtifactCollector::new(source.clone());
    FileRepo::new(connection).visit_all(Some(&source.0), |entry| {
        if helpers::is_pve_path(&entry.path) {
            pve_files.push(entry.clone());
        }
        kubernetes.observe(entry);
        Ok(())
    })?;
    let inventory = kubernetes.finish();
    inventory.require_complete()?;
    Ok((pve_files, inventory))
}

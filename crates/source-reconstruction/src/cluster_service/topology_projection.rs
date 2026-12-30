use std::collections::{BTreeMap, BTreeSet};

use super::{kubernetes_inventory::MemberArtifactCollector, Result};
use domain::{structure::SourceCaptureRef, DataSourceId};
use persistence_source::repositories::FileRepo;

mod ceph;
mod configuration;
mod facts;
mod helpers;
mod kubernetes;
mod provenance;
mod pve;
mod resources;
mod system;

pub use facts::{SourceTopologyFacts, TopologyAssertionRecord};

/// Observe one published source without changing source or case storage.
///
/// The caller owns publication validation and capture lifetime. Shared scope
/// records are candidates for this source; publishing them must merge members.
pub fn observe_source_topology(
    source_connection: &(impl persistence_source::SourceReadAccess + ?Sized),
    capture: &SourceCaptureRef,
    mut reader: Option<&mut evidence_access::file_service::SourceReadContext<'_>>,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<SourceTopologyFacts> {
    let source = DataSourceId(capture.source.source_id.clone());
    let mut facts = SourceTopologyFacts::new(capture.clone());
    let mut budget = 16 * 1024 * 1024;
    for (root, (files, collector)) in observe_catalog(source_connection, &source, &mut facts)? {
        let inventory = collector.finish();
        inventory.require_complete()?;
        let mut config = configuration::Configuration::default();
        if let Some(reader) = reader.as_mut() {
            config.read(reader, &files, &inventory, &mut budget, cancel)?;
        }
        pve::observe(&mut facts, files, &config, &root);
        kubernetes::observe(&mut facts, source_connection, inventory, &config, &root)?;
    }
    // Replicated configurations on multiple roots keep all their file evidence.
    let mut scopes = BTreeSet::new();
    facts.scopes.retain(|scope| scopes.insert(scope.id.clone()));
    let mut members = BTreeSet::new();
    facts
        .memberships
        .retain(|m| members.insert((m.scope_id.clone(), m.role.clone())));
    let mut edges = BTreeSet::new();
    facts.edges.retain(|edge| {
        edges.insert((
            edge.source_scope_id.clone(),
            edge.target_scope_id.clone(),
            edge.edge_kind.clone(),
        ))
    });
    ceph::observe(&mut facts, source_connection)?;
    facts.assertions = provenance::collect(&facts);
    Ok(facts)
}

type Catalog = BTreeMap<String, (Vec<domain::FileEntry>, MemberArtifactCollector)>;

fn observe_catalog(
    connection: &(impl persistence_source::SourceReadAccess + ?Sized),
    source: &DataSourceId,
    facts: &mut SourceTopologyFacts,
) -> Result<Catalog> {
    let mut roots = Catalog::new();
    FileRepo::new(connection).visit_all(Some(&source.0), |entry| {
        system::observe(facts, &entry);
        let root = helpers::system_root(&entry.path);
        let (pve_files, kubernetes) = match roots.get_mut(root) {
            Some(catalog) => catalog,
            None => roots
                .entry(root.to_owned())
                .or_insert_with(|| (Vec::new(), MemberArtifactCollector::new(source.clone()))),
        };
        if helpers::is_pve_path(&entry.path) {
            pve_files.push(entry.clone());
        }
        kubernetes.observe(entry);
        Ok(())
    })?;
    Ok(roots)
}

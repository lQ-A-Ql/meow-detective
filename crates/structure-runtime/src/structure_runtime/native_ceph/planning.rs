use std::{collections::BTreeSet, path::Path, sync::atomic::AtomicBool};

use ceph_reconstruction::ceph_reconstruction::{
    assess_cephfs_presence, assess_inventory_coverage, load_native_osdmap, load_verified_osdmap,
    InventoryEvidence, PoolPlacement, RadosReplicaSource, RbdImageDescriptor, ReplicaIdentity,
    VerifiedOsdMapDocument,
};
use domain::{structure::canonical_blake3, CaseId, DataSourceId};

use source_reconstruction::derived_source_service::load_rbd_inputs;
use source_reconstruction::derived_source_service::AuthorizedRbdInputs;

use super::super::{native_discovery::NativeInputBinding, RuntimeError};
use super::{NativeCephDiscovery, NativeCephSourceEvidence, NativeRbdPlan};

pub(super) fn discover(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    inputs: &[NativeInputBinding],
    cancel: &AtomicBool,
) -> Result<NativeCephDiscovery, RuntimeError> {
    let sources = inputs
        .iter()
        .map(|input| {
            super::evidence::query(connection, root, &input.capture, cancel)?
                .ok_or(RuntimeError::InvalidOutput)
        })
        .collect::<Result<Vec<_>, _>>()?;
    discover_from_sources(connection, root, inputs, sources, cancel)
}

pub(super) fn discover_from_sources(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    inputs: &[NativeInputBinding],
    sources: Vec<NativeCephSourceEvidence>,
    cancel: &AtomicBool,
) -> Result<NativeCephDiscovery, RuntimeError> {
    let anchor = inputs.first().ok_or(RuntimeError::InvalidDefinition)?;
    let cluster = cluster_identity(&sources)?.ok_or(RuntimeError::InvalidOutput)?;
    let scope_id = scope_id(&cluster, inputs)?;
    let evidence = sources
        .iter()
        .map(|source| source.presence.clone())
        .collect::<Vec<_>>();
    let presence = assess_cephfs_presence(&evidence, evidence.len());
    let mut discovery = NativeCephDiscovery {
        placements: Vec::new(),
        capture: anchor.capture.clone(),
        inputs: inputs.to_vec(),
        sources,
        ceph_scope_id: scope_id,
        presence,
        rbd: Vec::new(),
    };
    let (parents, authorized) = authorized_inputs(connection, root, &discovery, cancel)?;
    let replicas = authorized
        .as_ref()
        .map_or(&[][..], |input| input.replicas.as_slice());
    let map = resolve_map(root, &discovery.ceph_scope_id, replicas, cancel)?;
    if let Some(map) = &map {
        let identities = discovery
            .sources
            .iter()
            .flat_map(|source| &source.inventories)
            .filter(|osd| osd.osd_id.is_some())
            .map(|osd| {
                ReplicaIdentity::from_inventory(osd.osd_id, &osd.osd_uuid, osd.ceph_fsid.clone())
            })
            .collect::<Vec<_>>();
        map.validate_membership(&identities)
            .map_err(super::errors::osdmap)?;
        discovery.placements = map.pool_placements().map_err(super::errors::osdmap)?;
    }
    if let Some(inputs) = authorized.filter(|inputs| !inputs.descriptors.is_empty()) {
        let map = map.as_ref().ok_or_else(|| {
            super::errors::missing(domain::structure::EvidenceRequirement::NativeVersionWitness)
        })?;
        discovery.rbd = plans(&discovery, map, &parents, &inputs)?;
    }
    Ok(discovery)
}

fn resolve_map(
    root: &Path,
    scope: &str,
    replicas: &[RadosReplicaSource],
    cancel: &AtomicBool,
) -> Result<Option<VerifiedOsdMapDocument>, RuntimeError> {
    let external = load_verified_osdmap(root, scope).map_err(super::errors::osdmap)?;
    let native = load_native_osdmap(replicas, cancel).map_err(super::errors::osdmap)?;
    if let (Some(external), Some(native)) = (&external, &native) {
        external
            .require_same_placement(native)
            .map_err(super::errors::osdmap)?;
    }
    Ok(native.or(external))
}

pub(super) fn cluster_identity(
    sources: &[NativeCephSourceEvidence],
) -> Result<Option<String>, RuntimeError> {
    let identities = sources
        .iter()
        .flat_map(|source| {
            source
                .inventories
                .iter()
                .filter_map(|inventory| inventory.ceph_fsid.as_deref())
                .chain(
                    source
                        .presence
                        .fsmap
                        .iter()
                        .map(|snapshot| snapshot.cluster_identity.as_str()),
                )
                .chain(
                    source
                        .presence
                        .mdsmap
                        .iter()
                        .map(|snapshot| snapshot.cluster_identity.as_str()),
                )
        })
        .filter(|identity| !identity.trim().is_empty())
        .collect::<BTreeSet<_>>();
    if identities.len() > 1 {
        return Err(super::errors::changed());
    }
    Ok(identities.into_iter().next().map(str::to_owned))
}

pub(super) fn scope_id(
    cluster: &str,
    inputs: &[NativeInputBinding],
) -> Result<String, RuntimeError> {
    Ok(format!(
        "scope:ceph:{}",
        canonical_blake3(
            "native-ceph-authorized-scope-v1",
            &(
                cluster,
                inputs
                    .iter()
                    .map(|input| &input.capture)
                    .collect::<Vec<_>>()
            ),
        )?
    ))
}

fn authorized_inputs(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    discovery: &NativeCephDiscovery,
    cancel: &AtomicBool,
) -> Result<(Vec<NativeInputBinding>, Option<AuthorizedRbdInputs>), RuntimeError> {
    let selected = discovery
        .sources
        .iter()
        .filter(|source| {
            source
                .inventories
                .iter()
                .any(|inventory| inventory.osd_id.is_some() && inventory.omap_sha256.is_some())
        })
        .map(|source| source.capture.source.source_id.as_str())
        .collect::<BTreeSet<_>>();
    if selected.is_empty() {
        return Ok((Vec::new(), None));
    }
    let parents = discovery
        .inputs
        .iter()
        .filter(|input| selected.contains(input.capture.source.source_id.as_str()))
        .cloned()
        .collect::<Vec<_>>();
    let case_id = CaseId(parents[0].capture.source.case_id.clone());
    let ids = parents
        .iter()
        .map(|input| DataSourceId(input.capture.source.source_id.clone()))
        .collect::<Vec<_>>();
    let inputs = load_rbd_inputs(connection, root, &case_id, &ids, None, cancel)
        .map_err(super::errors::derived)?;
    Ok((parents, Some(inputs)))
}

fn plans(
    discovery: &NativeCephDiscovery,
    map: &VerifiedOsdMapDocument,
    parents: &[NativeInputBinding],
    inputs: &AuthorizedRbdInputs,
) -> Result<Vec<NativeRbdPlan>, RuntimeError> {
    let missing_map =
        || super::errors::missing(domain::structure::EvidenceRequirement::NativeVersionWitness);
    let evidence = Inventory::bind(map, inputs)?;
    let mut plans = Vec::new();
    for descriptor in &inputs.descriptors {
        let index = discovery
            .placements
            .binary_search_by_key(&descriptor.metadata.data_pool_id, |pool| pool.pool_id)
            .map_err(|_| missing_map())?;
        if let Some(plan) = evidence.plan(
            &discovery.placements[index],
            &discovery.ceph_scope_id,
            parents,
            descriptor,
        )? {
            plans.push(plan);
        }
    }
    Ok(plans)
}

struct Inventory {
    replicas: Vec<InventoryEvidence>,
    slots: BTreeSet<u64>,
    osd_count: usize,
}

pub(super) fn reopen(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    case_id: &CaseId,
    plan: &NativeRbdPlan,
    cancel: &AtomicBool,
) -> Result<AuthorizedRbdInputs, RuntimeError> {
    let ids = plan
        .inputs
        .iter()
        .map(|input| DataSourceId(input.capture.source.source_id.clone()))
        .collect::<Vec<_>>();
    let inputs = load_rbd_inputs(
        connection,
        root,
        case_id,
        &ids,
        Some(&plan.image_id),
        cancel,
    )
    .map_err(super::errors::derived)?;
    let [descriptor] = inputs.descriptors.as_slice() else {
        return Err(RuntimeError::InvalidOutput);
    };
    let map = resolve_map(root, &plan.ceph_scope_id, &inputs.replicas, cancel)?
        .ok_or_else(super::errors::changed)?;
    let pool = map
        .pool_placement(descriptor.metadata.data_pool_id)
        .map_err(super::errors::osdmap)?;
    let actual = Inventory::bind(&map, &inputs)?.plan(
        &pool,
        &plan.ceph_scope_id,
        &plan.inputs,
        descriptor,
    )?;
    if actual.as_ref() != Some(plan) {
        return Err(super::errors::changed());
    }
    Ok(inputs)
}

impl Inventory {
    fn bind(
        map: &VerifiedOsdMapDocument,
        inputs: &AuthorizedRbdInputs,
    ) -> Result<Self, RuntimeError> {
        let osd_count = map
            .validate_membership(inputs.replicas.iter().map(|item| &item.identity))
            .map_err(super::errors::osdmap)?;
        Ok(Self {
            replicas: inputs.replicas.iter().map(|item| item.evidence()).collect(),
            slots: inputs
                .replicas
                .iter()
                .filter_map(|item| item.identity.osd_id.map(u64::from))
                .collect(),
            osd_count,
        })
    }

    fn plan(
        &self,
        pool: &PoolPlacement,
        scope_id: &str,
        parents: &[NativeInputBinding],
        descriptor: &RbdImageDescriptor,
    ) -> Result<Option<NativeRbdPlan>, RuntimeError> {
        let Ok(policy) = pool.replica_policy() else {
            return Ok(None);
        };
        // Each PG must use the same replica set. Partial input sets still
        // describe candidates, but only complete coverage can publish a view.
        let first = pool.groups.first().ok_or(RuntimeError::InvalidOutput)?;
        let expected = first.slots.iter().copied().collect::<BTreeSet<_>>();
        if !self.slots.is_subset(&expected)
            || pool.groups.iter().any(|group| {
                group.slots.len() != expected.len()
                    || group.slots.iter().any(|id| !expected.contains(id))
            })
        {
            return Ok(None);
        }
        if policy.expected_count() != expected.len() {
            return Err(super::errors::changed());
        }
        let mut coverage = assess_inventory_coverage(&self.replicas, policy);
        coverage.diagnostics.push(format!(
            "OSDMap epoch-bound policy validated with {} OSD identities",
            self.osd_count
        ));
        let anchor = &parents
            .first()
            .ok_or(RuntimeError::InvalidDefinition)?
            .capture;
        Ok(Some(NativeRbdPlan {
            replicas: self.replicas.clone(),
            protection: pool.groups.clone(),
            native_id: ceph_reconstruction::ceph_reconstruction::rbd_native_object_id(
                &anchor.source.case_id,
                descriptor,
            )
            .native_id,
            anchor: anchor.clone(),
            ceph_scope_id: scope_id.into(),
            inputs: parents.to_vec(),
            image_id: descriptor.metadata.id.clone(),
            logical_size: descriptor.metadata.image_size,
            data_pool_id: descriptor.metadata.data_pool_id,
            descriptor_blake3: descriptor_digest(descriptor)?,
            coverage,
        }))
    }
}

pub(super) fn descriptor_digest(descriptor: &RbdImageDescriptor) -> Result<String, RuntimeError> {
    let metadata = &descriptor.metadata;
    let context = &descriptor.context;
    Ok(canonical_blake3(
        "native-ceph-rbd-descriptor-v1",
        &(
            &metadata.name,
            &metadata.id,
            &metadata.object_prefix,
            metadata.image_size,
            metadata.order,
            metadata.features,
            metadata.stripe_unit,
            metadata.stripe_count,
            metadata.data_pool_id,
            &descriptor.scope_identity,
            (
                context.operation_features,
                context.has_parent,
                context.snapshot_id,
                context.encrypted,
            ),
        ),
    )?)
}

pub(super) fn validate_stored(
    result: &NativeCephDiscovery,
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    cancel: &AtomicBool,
) -> Result<(), RuntimeError> {
    if discover(connection, root, &result.inputs, cancel)? != *result {
        return Err(RuntimeError::InvalidOutput);
    }
    Ok(())
}

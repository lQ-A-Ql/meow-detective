use std::{collections::BTreeSet, path::Path, sync::atomic::AtomicBool};

use ceph_reconstruction::ceph_reconstruction::{
    assess_cephfs_presence, assess_inventory_coverage, InventoryEvidence,
    LoadedClusterPolicyEvidence, RbdImageDescriptor, ReplicaIdentity,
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
    let policy =
        LoadedClusterPolicyEvidence::load(root, &scope_id).map_err(super::errors::native)?;
    let identities = sources
        .iter()
        .flat_map(|source| &source.inventories)
        .filter(|osd| osd.osd_id.is_some())
        .map(|osd| {
            ReplicaIdentity::from_inventory(osd.osd_id, &osd.osd_uuid, osd.ceph_fsid.clone())
        })
        .collect::<Vec<_>>();
    let placements = policy
        .pool_placements(&identities)
        .map_err(super::errors::native)?;
    let mut discovery = NativeCephDiscovery {
        placements,
        capture: anchor.capture.clone(),
        inputs: inputs.to_vec(),
        sources,
        ceph_scope_id: scope_id,
        presence,
        rbd: Vec::new(),
    };
    discovery.rbd = plans(connection, root, &discovery, &policy, cancel)?;
    Ok(discovery)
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

fn plans(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    discovery: &NativeCephDiscovery,
    cluster_policy: &LoadedClusterPolicyEvidence,
    cancel: &AtomicBool,
) -> Result<Vec<NativeRbdPlan>, RuntimeError> {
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
        return Ok(vec![]);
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
    let inputs = load_rbd_inputs(connection, root, &case_id, &ids, cancel)
        .map_err(super::errors::derived)?;
    let evidence = inventory_evidence(&inputs);
    let slots = evidence
        .iter()
        .filter_map(|entry| entry.identity.osd_id.map(u64::from))
        .collect::<BTreeSet<_>>();
    inputs
        .descriptors
        .iter()
        .filter(|descriptor| {
            discovery
                .placements
                .iter()
                .find(|pool| pool.pool_id == descriptor.metadata.data_pool_id)
                .is_none_or(|pool| !pool.erasure && same_replicas(&pool.groups, &slots))
        })
        .map(|descriptor| {
            plan_with_policy(
                cluster_policy,
                &evidence,
                &discovery.ceph_scope_id,
                &parents[0].capture,
                &parents,
                descriptor,
            )
        })
        .collect()
}

fn same_replicas(groups: &[domain::structure::ProtectionGroup], slots: &BTreeSet<u64>) -> bool {
    groups.iter().all(|group| {
        group.slots.len() == slots.len() && group.slots.iter().all(|id| slots.contains(id))
    })
}

pub(super) fn plan(
    root: &Path,
    scope_id: &str,
    anchor: &domain::structure::SourceCaptureRef,
    parents: &[NativeInputBinding],
    inputs: &AuthorizedRbdInputs,
    descriptor: &RbdImageDescriptor,
) -> Result<NativeRbdPlan, RuntimeError> {
    let cluster_policy =
        LoadedClusterPolicyEvidence::load(root, scope_id).map_err(super::errors::native)?;
    let evidence = inventory_evidence(inputs);
    plan_with_policy(
        &cluster_policy,
        &evidence,
        scope_id,
        anchor,
        parents,
        descriptor,
    )
}

fn inventory_evidence(inputs: &AuthorizedRbdInputs) -> Vec<InventoryEvidence> {
    inputs
        .replicas
        .iter()
        .map(|replica| InventoryEvidence {
            source_id: replica.data_source_id.0.clone(),
            inventory_id: replica.inventory_id.clone(),
            identity: replica.identity.clone(),
        })
        .collect()
}

fn plan_with_policy(
    cluster_policy: &LoadedClusterPolicyEvidence,
    evidence: &[InventoryEvidence],
    scope_id: &str,
    anchor: &domain::structure::SourceCaptureRef,
    parents: &[NativeInputBinding],
    descriptor: &RbdImageDescriptor,
) -> Result<NativeRbdPlan, RuntimeError> {
    let resolution = cluster_policy
        .resolve_policy(Some(descriptor.metadata.data_pool_id), evidence.len())
        .map_err(super::errors::native)?;
    let mut coverage = assess_inventory_coverage(evidence, &resolution.policy);
    let identities = evidence
        .iter()
        .map(|entry| entry.identity.clone())
        .collect::<Vec<_>>();
    cluster_policy
        .validate_inventory_membership(&identities)
        .map_err(super::errors::native)?;
    let slots = identities
        .iter()
        .filter_map(|item| item.osd_id)
        .map(u64::from)
        .collect::<BTreeSet<_>>();
    if !same_replicas(&resolution.protection, &slots) {
        return Err(super::errors::changed());
    }
    coverage.diagnostics.extend(resolution.diagnostics);
    Ok(NativeRbdPlan {
        replicas: evidence.to_vec(),
        protection: resolution.protection,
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
        policy: resolution.policy,
        coverage,
    })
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

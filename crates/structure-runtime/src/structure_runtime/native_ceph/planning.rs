use std::{collections::BTreeSet, path::Path, sync::atomic::AtomicBool};

use ceph_reconstruction::ceph_reconstruction::{
    assess_cephfs_presence, assess_inventory_coverage, resolve_rbd_replica_policy,
    validate_inventory_membership, InventoryEvidence, RbdImageDescriptor,
};
use domain::{structure::canonical_identity_digest, CaseId, DataSourceId};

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
    let anchor = inputs.first().ok_or(RuntimeError::InvalidDefinition)?;
    let sources = inputs
        .iter()
        .map(|input| {
            super::evidence::query(connection, root, &input.capture, cancel)?
                .ok_or(RuntimeError::InvalidOutput)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let cluster = cluster_identity(&sources)?.ok_or(RuntimeError::InvalidOutput)?;
    let scope_id = scope_id(&cluster, inputs)?;
    let evidence = sources
        .iter()
        .map(|source| source.presence.clone())
        .collect::<Vec<_>>();
    let presence = assess_cephfs_presence(&evidence, evidence.len());
    let rbd = plans(connection, root, &scope_id, inputs, &sources, cancel)?;
    Ok(NativeCephDiscovery {
        capture: anchor.capture.clone(),
        inputs: inputs.to_vec(),
        sources,
        ceph_scope_id: scope_id,
        presence,
        rbd,
    })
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
        canonical_identity_digest(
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
    scope_id: &str,
    bindings: &[NativeInputBinding],
    sources: &[NativeCephSourceEvidence],
    cancel: &AtomicBool,
) -> Result<Vec<NativeRbdPlan>, RuntimeError> {
    let selected = sources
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
    let parents = bindings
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
    validate_inventory_membership(
        root,
        scope_id,
        &inputs
            .replicas
            .iter()
            .map(|replica| replica.identity.clone())
            .collect::<Vec<_>>(),
    )
    .map_err(super::errors::native)?;
    inputs
        .descriptors
        .iter()
        .map(|descriptor| {
            plan(
                root,
                scope_id,
                &bindings[0].capture,
                &parents,
                &inputs,
                descriptor,
            )
        })
        .collect()
}

pub(super) fn plan(
    root: &Path,
    scope_id: &str,
    anchor: &domain::structure::SourceCaptureRef,
    parents: &[NativeInputBinding],
    inputs: &AuthorizedRbdInputs,
    descriptor: &RbdImageDescriptor,
) -> Result<NativeRbdPlan, RuntimeError> {
    let resolution = resolve_rbd_replica_policy(
        root,
        scope_id,
        Some(descriptor.metadata.data_pool_id),
        inputs.replicas.len(),
    )
    .map_err(super::errors::native)?;
    let evidence = inputs
        .replicas
        .iter()
        .map(|replica| InventoryEvidence {
            source_id: replica.data_source_id.0.clone(),
            inventory_id: replica.inventory_id.clone(),
            identity: replica.identity.clone(),
        })
        .collect::<Vec<_>>();
    let mut coverage = assess_inventory_coverage(&evidence, &resolution.policy);
    coverage.diagnostics.extend(resolution.diagnostics);
    Ok(NativeRbdPlan {
        anchor: anchor.clone(),
        ceph_scope_id: scope_id.into(),
        inputs: parents.to_vec(),
        image_id: descriptor.metadata.id.clone(),
        logical_size: descriptor.metadata.image_size,
        data_pool_id: descriptor.metadata.data_pool_id,
        descriptor_sha256: descriptor_digest(descriptor)?,
        policy: resolution.policy,
        coverage,
    })
}

pub(super) fn descriptor_digest(descriptor: &RbdImageDescriptor) -> Result<String, RuntimeError> {
    let metadata = &descriptor.metadata;
    let context = &descriptor.context;
    Ok(canonical_identity_digest(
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

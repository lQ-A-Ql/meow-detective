use domain::structure::{
    ByteRange, NativeVersion, ObservationLocation, RunOwner, SourceRevisionRef, StorageInventory,
    StorageMember, StorageObjectVersion, StorageProposal, StoragePublication, StorageSelection,
};
use evidence_access::datasource_service::normalize_lvm_uuid_for_match;
use evidence_access::storage_pools::{BtrfsDeviceIdentity, MdRaidMemberOrigin, MdRaidSuperblock};
use persistence_sqlite::repositories::{CephRbdLineageRepo, SourceRevisionRepo, StorageObjectRepo};
use persistence_sqlite::CaseWriteTx;

use super::super::{native_ceph::NativeCephResult, NativeActivityResult, RuntimeError};
use super::{
    NativeObservationKind, NativeObservationResult, NativePlanReference, NativeStoragePlan,
};

mod missing_volumes;
mod pools;
mod protection;

pub(in crate::structure_runtime) fn record_inventory(
    tx: &CaseWriteTx<'_>,
    owner: &RunOwner,
    native: &NativeActivityResult,
    receipt: &str,
    selection: Option<&StorageSelection>,
) -> Result<(), RuntimeError> {
    let repo = StorageObjectRepo::new(tx);
    let inspect = selection.filter(|s| s.publication == StoragePublication::Inspect);
    match native {
        NativeActivityResult::Observation(result)
            if result.kind == NativeObservationKind::Probe =>
        {
            for (kind, id, member) in observations(tx, result)? {
                repo.record_member(owner, kind, &id, &member, receipt)?;
            }
        }
        NativeActivityResult::Observation(result) => {
            if result.probe["group"]
                .as_str()
                .is_some_and(|id| id.starts_with("lvm:"))
            {
                missing_volumes::record(tx, owner, result, receipt)?;
            }
            let Some(selection) = inspect else {
                return Ok(());
            };
            for plan in &result.plans {
                let inventory = planned(tx, plan)?;
                let proposal = plan.proposal(selection);
                record_plan(tx, owner, receipt, None, Some(&proposal), inventory)?;
            }
        }
        NativeActivityResult::Ceph(NativeCephResult::Discovery(result)) => {
            pools::record(tx, owner, receipt, result)?;
            if let Some(selection) = inspect {
                for plan in result.rbd.iter().filter(|plan| plan.coverage.is_complete()) {
                    record_plan(
                        tx,
                        owner,
                        receipt,
                        None,
                        Some(&plan.proposal(selection)?),
                        rbd_inventory(tx, plan)?,
                    )?;
                }
            }
        }
        NativeActivityResult::Derived(result) => {
            let inventory = planned(tx, &result.plan)?;
            record_plan(tx, owner, receipt, Some(&result.version), None, inventory)?;
        }
        NativeActivityResult::Ceph(NativeCephResult::Rbd(result)) => {
            let aggregate = CephRbdLineageRepo::new(tx)
                .find_by_data_source(&result.capture.source.source_id)?
                .ok_or(RuntimeError::InvalidOutput)?;
            let plan = &result.plan;
            if result.version.native_object_id.native_id != plan.native_id
                || aggregate.replicas.len() != plan.replicas.len()
                || aggregate.replicas.iter().zip(&plan.replicas).any(|(a, b)| {
                    a.source_data_source_id != b.source_id
                        || a.inventory_id != b.inventory_id
                        || Some(a.osd_id) != b.identity.osd_id
                })
            {
                return Err(RuntimeError::InvalidOutput);
            }
            let inventory = rbd_inventory(tx, plan)?;
            record_plan(tx, owner, receipt, Some(&result.version), None, inventory)?;
        }
        NativeActivityResult::Ceph(NativeCephResult::Source { evidence, .. }) => {
            for osd in &evidence.inventories {
                let Some(fsid) = osd.ceph_fsid.as_deref().filter(|id| !id.is_empty()) else {
                    continue;
                };
                let mut input = member(
                    tx,
                    &evidence.capture.source,
                    &osd.osd_uuid,
                    &osd.device_role,
                )?;
                input.slot = osd.osd_id.map(u64::from);
                input.native_version = osd.inventory_id.clone();
                repo.record_member(owner, "ceph", fsid, &input, receipt)?;
            }
        }
        NativeActivityResult::Ceph(NativeCephResult::CephFs { evidence, .. }) => {
            let source = &evidence.capture.source;
            if let Some(version) = repo.version_for_source(&source.case_id, &source.source_id)? {
                record_cephfs(tx, owner, receipt, &version, &source.source_id)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn record_cephfs(
    tx: &CaseWriteTx<'_>,
    owner: &RunOwner,
    receipt: &str,
    version: &StorageObjectVersion,
    source: &str,
) -> Result<(), RuntimeError> {
    let Some(lineage) = persistence_sqlite::repositories::CephFsDerivedLineageRepo::new(tx)
        .find_by_data_source(source)?
    else {
        return Ok(());
    };
    let mut members = Vec::new();
    for pool in lineage.pools {
        for input in pool.sources {
            let parent = version
                .parent_source_revisions
                .iter()
                .find(|p| p.source_id == input.source_data_source_id)
                .ok_or(RuntimeError::InvalidOutput)?;
            let mut item = member(tx, parent, &input.inventory_id, &pool.role)?;
            item.native_version = format!("{}:{}", pool.pool_id, lineage.lineage.fsmap_epoch);
            members.push(item);
        }
    }
    if members.is_empty() {
        return Ok(());
    }
    let inventory = StorageInventory {
        protection: vec![],
        missing_devices: Default::default(),
        kind: "ceph_fs".into(),
        native_id: version.native_object_id.native_id.clone(),
        members,
    };
    record_plan(tx, owner, receipt, Some(version), None, inventory)
}

fn rbd_inventory(
    tx: &CaseWriteTx<'_>,
    plan: &super::super::NativeRbdPlan,
) -> Result<StorageInventory, RuntimeError> {
    if plan.inputs.len() != plan.replicas.len() {
        return Err(RuntimeError::InvalidOutput);
    }
    let mut members = Vec::with_capacity(plan.replicas.len());
    for (input, replica) in plan.inputs.iter().zip(&plan.replicas) {
        if input.capture.source.source_id != replica.source_id {
            return Err(RuntimeError::InvalidOutput);
        }
        let mut item = member(tx, &input.capture.source, &replica.inventory_id, "osd")?;
        item.slot = replica.identity.osd_id.map(u64::from);
        item.native_version = plan.descriptor_blake3.clone();
        members.push(item);
    }
    Ok(StorageInventory {
        protection: plan.protection.clone(),
        missing_devices: Default::default(),
        kind: "ceph_rbd".into(),
        native_id: plan.native_id.clone(),
        members,
    })
}

fn record_plan(
    tx: &CaseWriteTx<'_>,
    owner: &RunOwner,
    receipt: &str,
    version: Option<&StorageObjectVersion>,
    proposal: Option<&StorageProposal>,
    inventory: StorageInventory,
) -> Result<(), RuntimeError> {
    let repo = StorageObjectRepo::new(tx);
    let mut ids = Vec::with_capacity(inventory.members.len());
    for input in &inventory.members {
        ids.push(repo.record_member(
            owner,
            &inventory.kind,
            &inventory.native_id,
            input,
            receipt,
        )?);
    }
    repo.record_inventory(owner, &inventory, &ids, version, proposal)?;
    Ok(())
}

fn member(
    tx: &CaseWriteTx<'_>,
    source: &SourceRevisionRef,
    device: &str,
    role: &str,
) -> Result<StorageMember, RuntimeError> {
    Ok(StorageMember {
        source: source.clone(),
        device_id: device.into(),
        slot: None,
        role: role.into(),
        range: None,
        native_version: String::new(),
        roots: SourceRevisionRepo::new(tx).storage_roots(source)?,
        expected_members: None,
    })
}

fn md(
    tx: &CaseWriteTx<'_>,
    source: &SourceRevisionRef,
    metadata: &MdRaidSuperblock,
    range: Option<ByteRange>,
) -> Result<StorageMember, RuntimeError> {
    let mut input = member(tx, source, &hex::encode(metadata.device_uuid), "md")?;
    input.slot = metadata.slot_index().map(u64::from);
    input.range = range;
    input.expected_members = Some(metadata.raid_disks.into());
    input.native_version = metadata.events.to_string();
    Ok(input)
}

fn btrfs(
    tx: &CaseWriteTx<'_>,
    source: &SourceRevisionRef,
    device: &BtrfsDeviceIdentity,
    offset: u64,
) -> Result<StorageMember, RuntimeError> {
    let mut input = member(tx, source, &device.device_uuid, "btrfs")?;
    input.slot = Some(device.devid);
    input.native_version = device.generation.to_string();
    input.expected_members = Some(device.device_count);
    input.range =
        Some(ByteRange::new(offset, device.device_size).map_err(|_| RuntimeError::InvalidOutput)?);
    Ok(input)
}

fn vg_member(
    tx: &CaseWriteTx<'_>,
    source: &SourceRevisionRef,
    details: &serde_json::Value,
    seqno: u64,
) -> Result<StorageMember, RuntimeError> {
    let uuid = details["pvUuid"]
        .as_str()
        .filter(|id| !id.trim().is_empty())
        .ok_or(RuntimeError::InvalidOutput)?;
    let mut input = member(tx, source, uuid, "vg")?;
    input.range = serde::Deserialize::deserialize(&details["pvRange"])?;
    input.native_version = seqno.to_string();
    Ok(input)
}

fn observations(
    tx: &CaseWriteTx<'_>,
    result: &NativeObservationResult,
) -> Result<Vec<(&'static str, String, StorageMember)>, RuntimeError> {
    let source = &result.capture.source;
    let mut rows = Vec::new();
    for observation in &result.observations {
        let range = match observation.location {
            ObservationLocation::SourceWindow {
                byte_offset,
                byte_length,
            } => Some(
                ByteRange::new(byte_offset, byte_length)
                    .map_err(|_| RuntimeError::InvalidOutput)?,
            ),
            ObservationLocation::Unavailable { .. } => None,
        };
        match &observation.version {
            NativeVersion::Md { .. } => {
                let details = observation
                    .details
                    .get("superblock")
                    .unwrap_or(&observation.details);
                let metadata: MdRaidSuperblock = serde_json::from_value(details.clone())?;
                let mut input = md(tx, source, &metadata, range)?;
                if let Some(lv) = observation.details["lvUuid"].as_str() {
                    input.role = format!("lv:{lv}");
                }
                rows.push(("md_raid", hex::encode(metadata.array_uuid), input));
            }
            NativeVersion::LvmLabel => {
                let id = observation.native_identity.trim_start_matches("lvm-pv:");
                let mut input = member(tx, source, id, "pv")?;
                input.range = range;
                input.native_version = observation.parser_version.clone();
                rows.push((
                    "lvm_physical_volume",
                    normalize_lvm_uuid_for_match(id),
                    input,
                ));
            }
            NativeVersion::LvmCommitted { vg_uuid, seqno } => {
                let input = vg_member(tx, source, &observation.details, *seqno)?;
                rows.push(("volume_group", normalize_lvm_uuid_for_match(vg_uuid), input));
            }
            _ => {}
        }
    }
    let devices: Vec<(u64, BtrfsDeviceIdentity)> =
        serde_json::from_value(result.probe["btrfsDevices"].clone())?;
    for (offset, device) in devices {
        rows.push((
            "btrfs_pool",
            device.fsid.clone(),
            btrfs(tx, source, &device, offset)?,
        ));
    }
    Ok(rows)
}

fn planned(
    tx: &CaseWriteTx<'_>,
    result: &NativePlanReference,
) -> Result<StorageInventory, RuntimeError> {
    let contents = super::inputs::distinct_inputs(&result.plan)?;
    if contents.len() != result.parents.len() {
        return Err(RuntimeError::InvalidOutput);
    }
    let sources = contents
        .into_iter()
        .zip(&result.parents)
        .map(|(content, binding)| (content.source_path(), &binding.capture.source))
        .collect::<std::collections::BTreeMap<_, _>>();
    let source = |path: &str| {
        sources
            .get(path)
            .copied()
            .ok_or(RuntimeError::InvalidOutput)
    };
    let mut members = Vec::new();
    let (kind, native_id) = match &result.plan {
        NativeStoragePlan::Md(plan) => {
            for entry in &plan.members {
                match &entry.origin {
                    MdRaidMemberOrigin::Direct {
                        source_path,
                        byte_offset,
                        byte_length,
                        ..
                    } => {
                        let range = ByteRange::new(*byte_offset, *byte_length)
                            .map_err(|_| RuntimeError::InvalidOutput)?;
                        members.push(md(
                            tx,
                            source(source_path)?,
                            &entry.superblock,
                            Some(range),
                        )?);
                    }
                    MdRaidMemberOrigin::Lvm { identity, .. } => {
                        for pv in &identity.pv_sources {
                            let mut input =
                                md(tx, source(&pv.source_path)?, &entry.superblock, None)?;
                            input.role = format!("lv:{}", identity.lv_uuid);
                            members.push(input);
                        }
                    }
                }
            }
            ("md_raid", hex::encode(plan.array_uuid))
        }
        NativeStoragePlan::Lvm(plan) => {
            for pv in &plan.sources {
                let mut input = member(tx, source(&pv.source_path)?, &pv.pv_uuid, "pv")?;
                input.native_version = plan.vg_seqno.to_string();
                members.push(input);
            }
            (
                "lvm_logical_volume",
                normalize_lvm_uuid_for_match(&plan.lv_uuid),
            )
        }
        NativeStoragePlan::Btrfs(plan) => {
            for entry in &plan.members {
                members.push(btrfs(
                    tx,
                    source(entry.content.source_path())?,
                    &entry.identity,
                    entry.offset,
                )?);
            }
            ("btrfs_pool", plan.identity.devices[0].fsid.clone())
        }
    };
    Ok(StorageInventory {
        protection: protection::groups(&result.plan)?,
        missing_devices: Default::default(),
        kind: kind.into(),
        native_id,
        members,
    })
}

#[cfg(test)]
#[path = "../../../tests/unit/native_discovery_inventory.rs"]
mod tests;

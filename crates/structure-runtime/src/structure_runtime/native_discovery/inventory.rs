use std::collections::BTreeSet;

use domain::structure::{
    ByteRange, NativeVersion, ObservationLocation, RunOwner, SourceRevisionRef, StorageInventory,
    StorageMember, StorageObjectVersion,
};
use evidence_access::datasource_service::normalize_lvm_uuid_for_match;
use evidence_access::storage_pools::{BtrfsDeviceIdentity, MdRaidMemberOrigin, MdRaidSuperblock};
use persistence_sqlite::repositories::{CephRbdLineageRepo, SourceRevisionRepo, StorageObjectRepo};
use persistence_sqlite::CaseWriteTx;

use super::super::{native_ceph::NativeCephResult, NativeActivityResult, RuntimeError};
use super::{
    DerivedPublicationResult, NativeObservationKind, NativeObservationResult, NativeStoragePlan,
};

pub(in crate::structure_runtime) fn record_inventory(
    tx: &CaseWriteTx<'_>,
    owner: &RunOwner,
    native: &NativeActivityResult,
    receipt: &str,
) -> Result<(), RuntimeError> {
    let repo = StorageObjectRepo::new(tx);
    match native {
        NativeActivityResult::Observation(result)
            if result.kind == NativeObservationKind::Probe =>
        {
            for (kind, id, member) in observations(tx, result)? {
                repo.record_member(owner, kind, &id, &member, receipt)?;
            }
        }
        NativeActivityResult::Derived(result) => {
            let inventory = published(tx, result)?;
            record_publication(tx, owner, receipt, &result.version, inventory)?;
        }
        NativeActivityResult::Ceph(NativeCephResult::Rbd(result)) => {
            let aggregate = CephRbdLineageRepo::new(tx)
                .find_by_data_source(&result.capture.source.source_id)?
                .ok_or(RuntimeError::InvalidOutput)?;
            let mut members = Vec::new();
            for replica in aggregate.replicas {
                let input = result
                    .inputs
                    .iter()
                    .find(|item| item.capture.source.source_id == replica.source_data_source_id)
                    .ok_or(RuntimeError::InvalidOutput)?;
                let mut member = member(tx, &input.capture.source, &replica.inventory_id, "osd")?;
                member.slot = Some(replica.osd_id.into());
                member.native_version = result.plan.descriptor_blake3.clone();
                members.push(member);
            }
            let inventory = StorageInventory {
                kind: "ceph_rbd".into(),
                native_id: result.version.native_object_id.native_id.clone(),
                members,
            };
            record_publication(tx, owner, receipt, &result.version, inventory)?;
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
        _ => {}
    }
    Ok(())
}

fn record_publication(
    tx: &CaseWriteTx<'_>,
    owner: &RunOwner,
    receipt: &str,
    version: &StorageObjectVersion,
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
    repo.record_inventory(owner, &inventory, &ids, Some(version))?;
    Ok(())
}

fn member(
    tx: &CaseWriteTx<'_>,
    source: &SourceRevisionRef,
    device: &str,
    role: &str,
) -> Result<StorageMember, RuntimeError> {
    let roots = SourceRevisionRepo::new(tx).root_captures(source)?;
    let root_ids = roots
        .into_iter()
        .map(|root| root.source.source_id)
        .collect::<BTreeSet<_>>();
    Ok(StorageMember {
        source: source.clone(),
        device_id: device.into(),
        slot: None,
        role: role.into(),
        range: None,
        native_version: String::new(),
        roots_complete: root_ids.len() == 1,
        root_ids,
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
                let mut input = member(tx, source, &source.source_id, "vg")?;
                input.native_version = seqno.to_string();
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

fn published(
    tx: &CaseWriteTx<'_>,
    result: &DerivedPublicationResult,
) -> Result<StorageInventory, RuntimeError> {
    let contents = super::inputs::distinct_inputs(&result.plan.plan)?;
    let source = |path: &str| {
        contents
            .iter()
            .position(|content| content.source_path() == path)
            .and_then(|index| result.parents.get(index))
            .map(|binding| &binding.capture.source)
            .ok_or(RuntimeError::InvalidOutput)
    };
    let mut members = Vec::new();
    let kind = match &result.plan.plan {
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
            "md_raid"
        }
        NativeStoragePlan::Lvm(plan) => {
            for pv in &plan.sources {
                let mut input = member(tx, source(&pv.source_path)?, &pv.pv_uuid, "pv")?;
                input.native_version = plan.vg_seqno.to_string();
                members.push(input);
            }
            "lvm_logical_volume"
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
            "btrfs_pool"
        }
    };
    Ok(StorageInventory {
        kind: kind.into(),
        native_id: result.version.native_object_id.native_id.clone(),
        members,
    })
}

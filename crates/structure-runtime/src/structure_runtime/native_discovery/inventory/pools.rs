use std::collections::BTreeSet;

use domain::structure::{RunOwner, StorageInventory};
use persistence_sqlite::CaseWriteTx;

use super::{member, record_plan, RuntimeError};
use crate::structure_runtime::NativeCephDiscovery;

pub(super) fn record(
    tx: &CaseWriteTx<'_>,
    owner: &RunOwner,
    receipt: &str,
    discovery: &NativeCephDiscovery,
) -> Result<(), RuntimeError> {
    for pool in &discovery.placements {
        let slots = pool
            .groups
            .iter()
            .flat_map(|group| group.slots.iter().copied())
            .collect::<BTreeSet<_>>();
        let mut missing = slots.clone();
        let mut members = Vec::new();
        for source in &discovery.sources {
            for osd in &source.inventories {
                let Some(slot) = osd.osd_id.map(u64::from).filter(|id| slots.contains(id)) else {
                    continue;
                };
                let mut item = member(tx, &source.capture.source, &osd.osd_uuid, "osd")?;
                item.slot = Some(slot);
                item.native_version = pool.evidence_digest.clone();
                members.push(item);
                missing.remove(&slot);
            }
        }
        if members.is_empty() {
            continue;
        }
        let fsid = discovery
            .sources
            .iter()
            .flat_map(|source| &source.inventories)
            .find_map(|osd| osd.ceph_fsid.as_ref())
            .ok_or(RuntimeError::InvalidOutput)?;
        let inventory = StorageInventory {
            kind: "ceph_pool".into(),
            native_id: format!("{fsid}:{}", pool.pool_id),
            members,
            missing_devices: missing.iter().map(|slot| format!("osd.{slot}")).collect(),
            protection: pool.groups.clone(),
        };
        record_plan(tx, owner, receipt, None, None, inventory)?;
    }
    Ok(())
}

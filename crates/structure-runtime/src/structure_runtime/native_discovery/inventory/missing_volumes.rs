use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

use super::{
    member, normalize_lvm_uuid_for_match, record_plan, CaseWriteTx, NativeObservationResult,
    NativeVersion, RunOwner, RuntimeError, StorageInventory,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Volume {
    uuid: String,
    visible: bool,
    required_devices: Option<BTreeSet<String>>,
}

pub(super) fn record(
    tx: &CaseWriteTx<'_>,
    owner: &RunOwner,
    result: &NativeObservationResult,
    receipt: &str,
) -> Result<(), RuntimeError> {
    let snapshot = result.collection_snapshot()?;
    let mut devices = BTreeMap::new();
    let mut groups = BTreeMap::new();
    for (input, facts) in result.inputs.iter().zip(&snapshot.observations) {
        let source = &input.capture.source;
        for fact in facts {
            match &fact.version {
                NativeVersion::LvmLabel => {
                    let uuid = fact.native_identity.trim_start_matches("lvm-pv:");
                    devices.insert(normalize_lvm_uuid_for_match(uuid), (source, uuid));
                }
                NativeVersion::LvmCommitted { vg_uuid, seqno } => {
                    let group = groups.entry(vg_uuid).or_insert((seqno, source, fact));
                    if seqno > group.0 {
                        *group = (seqno, source, fact);
                    }
                }
                _ => {}
            }
        }
    }
    for (seqno, source, fact) in groups.into_values() {
        let volumes = Vec::<Volume>::deserialize(&fact.details["logicalVolumes"])?;
        for volume in volumes.into_iter().filter(|v| v.visible) {
            let Some(required) = volume.required_devices else {
                continue;
            };
            let missing_devices = required
                .iter()
                .filter(|id| !devices.contains_key(*id))
                .cloned()
                .collect::<BTreeSet<_>>();
            if missing_devices.is_empty() {
                continue;
            }
            let mut members = Vec::new();
            for (parent, uuid) in required.iter().filter_map(|id| devices.get(id)) {
                let mut pv = member(tx, parent, uuid, "pv")?;
                pv.native_version = seqno.to_string();
                members.push(pv);
            }
            if members.is_empty() {
                members.push(super::vg_member(tx, source, &fact.details, *seqno)?);
            }
            let inventory = StorageInventory {
                protection: vec![],
                kind: "lvm_logical_volume".into(),
                native_id: normalize_lvm_uuid_for_match(&volume.uuid),
                members,
                missing_devices,
            };
            record_plan(tx, owner, receipt, None, None, inventory)?;
        }
    }
    Ok(())
}

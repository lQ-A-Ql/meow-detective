//! Runtime observations shared by standard and workstation benchmark payloads.
use source_kernel::resources::{
    configure_process_profile, global_pool, process_resource_policy,
    start_resource_pressure_monitor, ResourcePressureMonitor, ResourceProfile,
};

pub(super) fn start(profile: ResourceProfile) -> ResourcePressureMonitor {
    configure_process_profile(profile).expect("explicit resource profile before process root use");
    start_resource_pressure_monitor().expect("resource pressure monitor must start")
}

pub(super) fn attach(payload: &mut serde_json::Value) {
    let policy = process_resource_policy();
    let root = global_pool();
    let actual = payload["report"]["partitionAggregates"]
        .as_array()
        .expect("partition observations")
        .iter()
        .filter_map(|sample| sample["mftReadersActual"].as_u64())
        .max();
    payload["resourcePolicy"] = serde_json::json!({
        "schemaVersion": 1,
        "profile": policy.profile.as_str(),
        "rootBytes": policy.root_bytes,
        "residentTargetBytes": policy.resident_target_bytes,
        "rootEffectiveBytes": root.limits().bytes,
        "rootGrantedBytes": root.snapshot().0.bytes,
        "observationScope": "after-import-and-oracle",
    });
    payload["mftReadersMaxPartitionOpened"] = actual.into();
    payload["actualWorkerScope"] = "max-single-partition-opened-mft-readers".into();
}

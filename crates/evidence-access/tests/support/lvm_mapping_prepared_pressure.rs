use super as source_identity;

use std::{
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    sync::atomic::AtomicBool,
};

use domain::structure::ByteRange;
use evidence_access::storage_pools::mapping_discovery_count;
use evidence_access::storage_pools::open_lvm_volume_reader;
use evidence_access::storage_pools::plan_lvm_range;
use evidence_access::storage_pools::LvmRangePlan;
use source_kernel::resources::global_pool;
use source_kernel::resources::ResourceError;
use source_kernel::resources::Resources;
use source_kernel::resources::MIB;

#[test]
fn warmed_native_lvm_mapping_keeps_exact_plan_under_occupied_memory_budget() {
    let _budget = source_identity::NATIVE_BUDGET.lock().unwrap();
    let fixture = source_identity::native_fixture();
    let cancel = AtomicBool::new(false);
    let range = ByteRange::new(0, fixture.plan.logical_size).unwrap();
    let expected = plan_lvm_range(&fixture.plan, range, &cancel).unwrap();
    let expected = mapping_value(&expected);
    let discoveries = mapping_discovery_count();
    let workspace = global_pool()
        .bounded_scope(
            Resources {
                bytes: 512 * MIB,
                metadata: 512 * MIB,
                readers: 4,
                handles: 64,
                cpu: 2,
                workers: 2,
                ..global_pool().limits()
            },
            None,
        )
        .unwrap();
    let pool = workspace.pool();
    let routing = pool.enter();
    let occupied = pool
        .try_acquire(
            Resources {
                bytes: 192 * MIB,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    assert!(pool.available().bytes < 384 * MIB);
    assert!(pool.available().bytes > 128 * MIB);
    let before = pool.snapshot().0;
    let actual = plan_lvm_range(&fixture.plan, range, &cancel).unwrap_or_else(|error| {
        panic!(
            "a validated warm LVM mapping must not reserve another RAW parser workspace: {error:?}"
        )
    });
    assert_eq!(mapping_value(&actual), expected);
    assert_eq!(mapping_discovery_count(), discoveries);
    assert_eq!(pool.snapshot().0, before);
    drop(occupied);
    assert_eq!(pool.snapshot().0, Resources::default());
    drop(routing);
    drop(workspace);

    let mut reader = open_lvm_volume_reader(&fixture.plan, &cancel).unwrap();
    let (length, digest) = source_identity::hash_reader(&mut *reader);
    assert_eq!(length, 80 * MIB);
    assert_eq!(digest, source_identity::KERNEL_LV_SHA256);
    assert_eq!(mapping_discovery_count(), discoveries);
}

#[test]
fn warmed_native_lvm_mapping_under_pressure_rejects_changed_physical_snapshot() {
    let _budget = source_identity::NATIVE_BUDGET.lock().unwrap();
    let fixture = source_identity::native_fixture();
    let cancel = AtomicBool::new(false);
    let range = ByteRange::new(0, fixture.plan.logical_size).unwrap();
    plan_lvm_range(&fixture.plan, range, &cancel).unwrap();
    let discoveries = mapping_discovery_count();
    let path = &fixture.plan.sources[0].source_path;
    let before = std::fs::metadata(path).unwrap();
    let mut changed = File::options().read(true).write(true).open(path).unwrap();
    changed.seek(SeekFrom::Start(2 * MIB)).unwrap();
    let mut byte = [0u8];
    changed.read_exact(&mut byte).unwrap();
    changed.seek(SeekFrom::Start(2 * MIB)).unwrap();
    changed.write_all(&[byte[0] ^ 0x80]).unwrap();
    changed.sync_all().unwrap();
    changed
        .set_times(std::fs::FileTimes::new().set_modified(before.modified().unwrap()))
        .unwrap();
    drop(changed);
    let after = std::fs::metadata(path).unwrap();
    assert_eq!(after.len(), before.len());
    assert_eq!(after.modified().unwrap(), before.modified().unwrap());
    assert!(fixture.plan.source_snapshot.validate().is_err());
    let workspace = global_pool()
        .bounded_scope(
            Resources {
                bytes: 512 * MIB,
                metadata: 512 * MIB,
                readers: 4,
                handles: 64,
                cpu: 2,
                workers: 2,
                ..global_pool().limits()
            },
            None,
        )
        .unwrap();
    let pool = workspace.pool();
    let _routing = pool.enter();
    let _occupied = pool
        .try_acquire(
            Resources {
                bytes: 192 * MIB,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let error = plan_lvm_range(&fixture.plan, range, &cancel)
        .err()
        .expect("changed physical evidence must invalidate a warm mapping under pressure");
    assert!(
        ResourceError::find(&error).is_none(),
        "native identity rejection must take precedence over parser admission: {error:?}"
    );
    assert_eq!(mapping_discovery_count(), discoveries);
}

fn mapping_value(mapping: &LvmRangePlan) -> serde_json::Value {
    serde_json::json!({
        "native": mapping.native,
        "sources": mapping.sources.iter().map(|source| serde_json::json!({
            "sourcePath": source.source_path,
            "pvUuid": source.pv_uuid,
            "offset": source.offset,
        })).collect::<Vec<_>>(),
    })
}

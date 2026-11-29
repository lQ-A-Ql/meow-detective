use import_core::import_scheduler::{ImportActivity, ImportSchedulingPolicy, ImportWorkload};
use source_kernel::resource_budget::WORKSPACE_BYTES;

#[test]
fn collection_concurrency_uses_all_memory_slots_without_a_member_cap() {
    let policy = ImportSchedulingPolicy::for_capacity(32, 32, 32, 12, 8 * WORKSPACE_BYTES);
    assert_eq!(policy.source_concurrency, 8);
    assert_eq!(policy.source_worker_count(12), 8);
    assert_eq!(policy.import_workers, 32);
    assert_eq!(policy.analysis_workers, 32);
}

#[test]
fn disk_work_can_outnumber_cpu_cores_when_memory_is_available() {
    let policy = ImportSchedulingPolicy::for_capacity(2, 2, 2, 12, 12 * WORKSPACE_BYTES);
    assert_eq!(policy.source_concurrency, 12);
    assert_eq!(policy.source_worker_count(0), 0);
}

#[test]
fn explicit_worker_limits_and_memory_pressure_are_applied_independently() {
    let policy = ImportSchedulingPolicy::for_capacity(32, 3, 5, 12, WORKSPACE_BYTES);
    assert_eq!(policy.source_concurrency, 1);
    assert_eq!(policy.import_workers, 3);
    assert_eq!(policy.analysis_workers, 5);
}

#[test]
fn ordinary_import_uses_available_cpu() {
    let policy = ImportSchedulingPolicy::for_workload(ImportWorkload::SingleSource, None, None);
    assert_eq!(
        policy.import_workers,
        import_core::import_scheduler::default_cpu_budget()
    );
    assert_eq!(policy.source_concurrency, 1);
}

#[test]
fn independent_import_activity_has_no_cpu_admission_wait_and_releases_guards() {
    let activity = ImportActivity::default();
    let guards = (0..32).map(|_| activity.begin()).collect::<Vec<_>>();
    assert_eq!(activity.snapshot().active_sources, 32);
    drop(guards);
    assert_eq!(activity.snapshot().active_sources, 0);
    assert_eq!(activity.snapshot().peak_active_sources, 32);
}

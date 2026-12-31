//! Process resource budgets and performance metrics.
pub use crate::performance::{elapsed_ms, measure_rows, metric, report, rows_per_sec, PerfSample};
pub use crate::resource_budget::{
    configure_process_profile, configured_process_resource_policy, current_pool,
    default_cpu_budget, default_resource_profile, global_pool, host_memory_snapshot,
    process_resource_policy, register_reclaimer, resolve_analysis_worker_count,
    resolve_analysis_worker_count_for_memory, validate_process_profile, HostMemorySnapshot,
    MemoryCharge, PressureReclaimer, ProcessResourcePolicy, ProfileError, ResourceChange,
    ResourceError, ResourceKind, ResourcePermit, ResourcePool, ResourceProfile, ResourceScope,
    Resources, Workspace, GLOBAL_BYTES, MIB,
};
pub use crate::runtime_resources::{
    current_rss_mb, default_memory_hard_limit_mb, default_memory_soft_limit_mb, peak_rss_mb,
    process_memory_snapshot, start_resource_pressure_monitor, ProcessCounterSnapshot,
    ProcessIoCounters, ProcessMemorySnapshot, ResourcePressureMonitor,
};

pub fn pool_for(lease: Option<&crate::source_runtime::SourcePublicationLease>) -> ResourcePool {
    lease
        .map(|l| l.resource_pool())
        .unwrap_or_else(current_pool)
}

//! Process resource budgets, performance metrics, and E01 reader caching.

pub use crate::e01_reader_cache::{
    acquire_analysis_plan, clear_e01_reader_cache, clear_e01_reader_cache_for_case,
    evict_e01_plans_for_case, open_e01_reader_cached, register_factory_plan,
    E01ReaderCacheRegistry, E01_READER_CACHE, E01_READER_CACHE_PER_CASE_MAX_SIZE,
};
pub use crate::performance::{elapsed_ms, measure_rows, metric, report, rows_per_sec, PerfSample};
pub use crate::resource_budget::{
    available_memory_bytes, configure_process_profile, configured_process_resource_policy,
    current_pool, default_cpu_budget, global_pool, host_memory_snapshot, pool_for,
    process_memory_capacity_bytes, process_resource_policy, register_reclaimer,
    resolve_analysis_worker_count, resolve_analysis_worker_count_for_memory,
    validate_process_profile, HostMemorySnapshot, PressureReclaimer, ProcessResourcePolicy,
    ProfileError, ResourceChange, ResourceError, ResourceKind, ResourcePermit, ResourcePool,
    ResourceProfile, ResourceScope, Resources, Workspace, ENUMERATION_BYTES, GLOBAL_BYTES, MIB,
    WORKSPACE_BYTES,
};
pub use crate::runtime_resources::{
    current_rss_mb, default_memory_hard_limit_mb, default_memory_soft_limit_mb,
    memory_hard_limit_exceeded_for_rss, peak_rss_mb, process_memory_snapshot,
    start_resource_pressure_monitor, ProcessCounterSnapshot, ProcessIoCounters,
    ProcessMemorySnapshot, ResourcePressureMonitor,
};

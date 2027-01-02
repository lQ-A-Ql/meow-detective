//! Process resource budgets and performance metrics.
pub use crate::performance::{elapsed_ms, measure_rows, metric, report, rows_per_sec, PerfSample};
pub use crate::resource_budget::{
    bypass_resident_target, configure_process_profile, configured_process_resource_policy,
    current_pool, default_cpu_budget, default_resource_profile, global_pool, host_memory_snapshot,
    process_resource_policy, reclaim_idle, register_reclaimer, resolve_analysis_worker_count,
    resolve_analysis_worker_count_for_memory, validate_process_profile, HostMemorySnapshot,
    MemoryCharge, PressureReclaimer, ProcessResourcePolicy, ProfileError,
    ResidentTargetBypassGuard, ResourceChange, ResourceError, ResourceKind, ResourcePermit,
    ResourcePool, ResourceProfile, ResourceScope, Resources, Workspace,
    DEFAULT_BLOCKING_ADMISSION_TIMEOUT, GLOBAL_BYTES, MIB,
};
pub use crate::runtime_resources::{
    current_rss_mb, default_memory_hard_limit_mb, default_memory_soft_limit_mb, peak_rss_mb,
    process_memory_snapshot, start_resource_pressure_monitor, ProcessCounterSnapshot,
    ProcessIoCounters, ProcessMemorySnapshot, ResourcePressureMonitor,
};

struct SourceStoreReclaimer;
impl PressureReclaimer for SourceStoreReclaimer {
    fn reclaim_idle(&self) {
        let reclaimed = persistence_source::runtime::reclaim_idle_source_stores();
        if reclaimed > 0 {
            tracing::debug!(
                reclaimed,
                "Reclaimed idle source stores under memory pressure"
            );
        }
    }
}

struct SqliteMemoryReclaimer;
impl PressureReclaimer for SqliteMemoryReclaimer {
    fn reclaim_idle(&self) {
        let released = persistence_sqlite::reclaim_idle_memory();
        if released > 0 {
            tracing::debug!(
                released_bytes = released,
                "Released idle SQLite cache memory under pressure"
            );
        }
    }
}

/// Idempotently registers storage cache reclaimers with the process pressure monitor.
pub fn ensure_storage_reclaimers_registered() {
    static REGISTERED: std::sync::OnceLock<[std::sync::Arc<dyn PressureReclaimer>; 2]> =
        std::sync::OnceLock::new();
    REGISTERED.get_or_init(|| {
        let reclaimers: [std::sync::Arc<dyn PressureReclaimer>; 2] = [
            std::sync::Arc::new(SourceStoreReclaimer),
            std::sync::Arc::new(SqliteMemoryReclaimer),
        ];
        for reclaimer in &reclaimers {
            register_reclaimer(std::sync::Arc::clone(reclaimer));
        }
        reclaimers
    });
}

pub fn pool_for(lease: Option<&crate::source_runtime::SourcePublicationLease>) -> ResourcePool {
    lease
        .map(|l| l.resource_pool())
        .unwrap_or_else(current_pool)
}

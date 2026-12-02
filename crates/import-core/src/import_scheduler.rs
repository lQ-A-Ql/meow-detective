//! Import work distribution. Allocation admission belongs to the shared memory pool.
pub use crate::import_group_gate::{
    global_import_group_gate, ImportGroupGateError, ImportGroupLease,
};
pub use source_kernel::resource_budget::{
    default_cpu_budget, resolve_analysis_worker_count, resolve_analysis_worker_count_for_memory,
};

mod activity;
pub use activity::{global_import_activity, ImportActivity, ImportActivitySnapshot};

pub fn resolve_import_worker_count(max_import_workers: Option<usize>) -> usize {
    resolve_requested(max_import_workers, default_cpu_budget())
}

fn resolve_requested(requested: Option<usize>, capacity: usize) -> usize {
    requested
        .filter(|count| *count > 0)
        .unwrap_or(capacity)
        .min(capacity)
        .max(1)
}

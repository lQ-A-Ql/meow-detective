//! Import work distribution. Allocation admission belongs to the shared memory pool.
pub use crate::import_group_gate::{
    global_import_group_gate, ImportGroupGateError, ImportGroupLease,
};
pub use source_kernel::resource_budget::{
    default_cpu_budget, resolve_analysis_worker_count, resolve_analysis_worker_count_for_memory,
};

mod activity;
pub use activity::{global_import_activity, ImportActivity, ImportActivitySnapshot};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportWorkload {
    SingleSource,
    LinuxEvidenceSet { member_count: usize },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImportSchedulingPolicy {
    pub cpu_budget: usize,
    pub import_workers: usize,
    pub analysis_workers: usize,
    pub source_concurrency: usize,
    pub memory_reservation_mb: u64,
}

impl ImportSchedulingPolicy {
    pub fn for_workload(
        workload: ImportWorkload,
        max_import_workers: Option<usize>,
        max_analysis_workers: Option<usize>,
    ) -> Self {
        let cpu = default_cpu_budget();
        let members = match workload {
            ImportWorkload::SingleSource => 1,
            ImportWorkload::LinuxEvidenceSet { member_count } => member_count,
        };
        Self::for_capacity(
            cpu,
            resolve_requested(max_import_workers, cpu),
            resolve_requested(max_analysis_workers, cpu),
            members,
            source_kernel::resource_budget::global_pool()
                .available()
                .bytes,
        )
    }

    pub fn for_capacity(
        cpu_budget: usize,
        requested_import_workers: usize,
        requested_analysis_workers: usize,
        member_count: usize,
        available_memory: u64,
    ) -> Self {
        let cpu_budget = cpu_budget.max(1);
        let memory_slots = available_memory / source_kernel::resource_budget::WORKSPACE_BYTES;
        Self {
            cpu_budget,
            import_workers: requested_import_workers.clamp(1, cpu_budget),
            analysis_workers: requested_analysis_workers.clamp(1, cpu_budget),
            source_concurrency: member_count.min(memory_slots.max(1) as usize).max(1),
            memory_reservation_mb: source_kernel::resource_budget::WORKSPACE_BYTES
                / source_kernel::resource_budget::MIB,
        }
    }

    pub fn source_worker_count(self, queued_sources: usize) -> usize {
        queued_sources.min(self.source_concurrency)
    }
}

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

//! Admission failure closes prepared worker staging just like a worker failure.
use super::{ImportAnalysisError, ImportAnalysisOptions};
use source_kernel::resource_budget::{pool_for, ResourceError, ResourcePermit, Resources, MIB};
pub(super) fn worker_count(options: &ImportAnalysisOptions) -> usize {
    let pool = pool_for(options.publication_lease.as_ref());
    let reader_bytes = options
        .publication_lease
        .as_ref()
        .map_or(0, |lease| lease.reader_memory_bound());
    let cap = (pool.available().bytes / (192 * MIB + reader_bytes)).max(1) as usize;
    super::resolve_analysis_worker_count(options.max_analysis_workers).min(cap)
}
pub(super) fn admit_workers(
    options: &ImportAnalysisOptions,
    workers: &[usize],
) -> Result<ResourcePermit, ImportAnalysisError> {
    let result = pool_for(options.publication_lease.as_ref()).acquire(
        Resources {
            bytes: workers.len() as u64 * 192 * MIB,
            workers: workers.len() as u64,
            ..Default::default()
        },
        Some(&options.cancel_token),
    );
    match result {
        Ok(permit) => Ok(permit),
        Err(error) => {
            let status = if matches!(error, ResourceError::Cancelled) {
                "cancelled"
            } else {
                "failed"
            };
            for worker in workers {
                let conn = crate::staging::open_analysis_staging(
                    &options.case_root,
                    &options.data_source_id.0,
                    *worker,
                )?;
                crate::staging::set_worker_meta(&conn, "status", status)?;
                crate::staging::set_worker_meta(&conn, "merged", "false")?;
            }
            Err(ImportAnalysisError::Io(error.into_io()))
        }
    }
}

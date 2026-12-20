use super::*;

pub(super) fn enumerate_partitions_parallel(
    case_root: &std::path::Path,
    data_source_id: &DataSourceId,
    partitions: Vec<PartitionWork>,
    max_workers: usize,
    cancel_token: std::sync::Arc<std::sync::atomic::AtomicBool>,
    deadline_unix_ms: Option<u64>,
    progress_cb: &dyn Fn(usize, u32, &str),
) -> Result<Vec<PartitionResult>, ParallelEnumError> {
    enumerate_partitions_profiled(
        case_root,
        data_source_id,
        partitions,
        max_workers,
        cancel_token,
        deadline_unix_ms,
        None,
        progress_cb,
        &mut |_| Ok(()),
    )
}

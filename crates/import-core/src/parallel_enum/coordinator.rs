use super::error::ParallelEnumError;
use super::partition_work::enumerate_single_partition_profiled;
use super::partition_work::{enumerate_single_partition, PartitionResult, PartitionWork};
use super::progress::{heartbeat_percent, PROGRESS_CHANNEL_CAPACITY};
use crate::import_pipeline::ImportProfiler;
use crossbeam_channel::{bounded, Receiver, Sender};
use domain::DataSourceId;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

#[derive(Clone)]
struct WorkerExecution {
    cancel_token: Arc<AtomicBool>,
    deadline_unix_ms: Option<u64>,
    profiler: Option<ImportProfiler>,
}

type ProgressMessage = (usize, u64, u64);

struct Channels {
    work_tx: Sender<PartitionWork>,
    work_rx: Receiver<PartitionWork>,
    result_tx: Sender<PartitionResult>,
    result_rx: Receiver<PartitionResult>,
    progress_tx: Sender<ProgressMessage>,
    progress_rx: Receiver<ProgressMessage>,
}

impl Channels {
    fn new(work_capacity: usize, worker_count: usize) -> Self {
        let (work_tx, work_rx) = bounded(work_capacity.max(1));
        let (result_tx, result_rx) = bounded(worker_count.max(1));
        let (progress_tx, progress_rx) = bounded(PROGRESS_CHANNEL_CAPACITY);
        Self {
            work_tx,
            work_rx,
            result_tx,
            result_rx,
            progress_tx,
            progress_rx,
        }
    }
}

/// Enumerate partitions into independent staging databases.
pub fn enumerate_partitions_parallel(
    case_root: &Path,
    data_source_id: &DataSourceId,
    partitions: Vec<PartitionWork>,
    max_workers: usize,
    cancel_token: Arc<AtomicBool>,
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
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn enumerate_partitions_profiled(
    case_root: &Path,
    data_source_id: &DataSourceId,
    mut partitions: Vec<PartitionWork>,
    max_workers: usize,
    cancel_token: Arc<AtomicBool>,
    deadline_unix_ms: Option<u64>,
    profiler: Option<ImportProfiler>,
    progress_cb: &dyn Fn(usize, u32, &str),
) -> Result<Vec<PartitionResult>, ParallelEnumError> {
    if partitions.is_empty() {
        return Ok(Vec::new());
    }

    let worker_count = effective_worker_count(&partitions, max_workers);
    for partition in &mut partitions {
        partition.mft_workers = (max_workers.max(1) / worker_count).max(1);
    }
    let channels = Channels::new(partitions.len(), worker_count);
    let submitted = submit_work(
        partitions,
        &channels.work_tx,
        &cancel_token,
        deadline_unix_ms,
        progress_cb,
    )?;
    if submitted == 0 {
        return Ok(Vec::new());
    }

    let handles = spawn_workers(
        worker_count.min(submitted),
        case_root,
        data_source_id,
        &channels,
        WorkerExecution {
            cancel_token: Arc::clone(&cancel_token),
            deadline_unix_ms,
            profiler,
        },
    )?;
    drop(channels.work_tx);
    drop(channels.result_tx);
    drop(channels.progress_tx);

    let results = collect_results(
        submitted,
        &channels.result_rx,
        &channels.progress_rx,
        &cancel_token,
        deadline_unix_ms,
        progress_cb,
    );
    drop(channels.result_rx);
    drop(channels.progress_rx);
    join_workers(handles)?;
    let mut results = results?;
    results.sort_by_key(|result| result.index);
    Ok(results)
}

/// Resolve the actual partition-worker count after evidence-reader safeguards.
pub fn effective_worker_count(partitions: &[PartitionWork], requested: usize) -> usize {
    let bounded = partitions.len().min(requested.max(1)).max(1);
    partitions.iter().fold(bounded, |workers, partition| {
        let limit = partition.reader_factory.as_ref().map_or(1, |factory| {
            let capabilities = factory.capabilities();
            if capabilities.independent_cursor && capabilities.stable_snapshot {
                capabilities.max_concurrent_readers.max(1)
            } else {
                1
            }
        });
        workers.min(limit)
    })
}

fn submit_work(
    partitions: Vec<PartitionWork>,
    sender: &Sender<PartitionWork>,
    cancel_token: &AtomicBool,
    deadline_unix_ms: Option<u64>,
    progress_cb: &dyn Fn(usize, u32, &str),
) -> Result<usize, ParallelEnumError> {
    let mut submitted = 0;
    for partition in partitions {
        if cancel_token.load(Ordering::Relaxed) {
            break;
        }
        ParallelEnumError::check_active(cancel_token, deadline_unix_ms)?;
        progress_cb(partition.index, 0, &format!("Starting {}", partition.name));
        sender.send(partition).map_err(|error| {
            ParallelEnumError::Filesystem(format!("Failed to queue partition work: {error}"))
        })?;
        submitted += 1;
    }
    Ok(submitted)
}

fn spawn_workers(
    worker_count: usize,
    case_root: &Path,
    data_source_id: &DataSourceId,
    channels: &Channels,
    execution: WorkerExecution,
) -> Result<Vec<JoinHandle<()>>, ParallelEnumError> {
    let mut handles = Vec::with_capacity(worker_count);
    for worker_index in 0..worker_count {
        handles.push(spawn_worker(
            worker_index,
            case_root.to_path_buf(),
            data_source_id.0.clone(),
            channels.work_rx.clone(),
            channels.result_tx.clone(),
            channels.progress_tx.clone(),
            execution.clone(),
        )?);
    }
    Ok(handles)
}

fn spawn_worker(
    worker_index: usize,
    case_root: PathBuf,
    data_source_id: String,
    work_rx: Receiver<PartitionWork>,
    result_tx: Sender<PartitionResult>,
    progress_tx: Sender<ProgressMessage>,
    execution: WorkerExecution,
) -> Result<JoinHandle<()>, ParallelEnumError> {
    let pool = source_kernel::resource_budget::current_pool();
    std::thread::Builder::new()
        .name(format!("enum-worker-{worker_index}"))
        .spawn(move || {
            let _resource_scope = pool.enter();
            let cancel_token = execution.cancel_token;
            while let Ok(partition) = work_rx.recv() {
                let index = partition.index;
                if cancel_token.load(Ordering::Relaxed) {
                    let _ = result_tx.send(PartitionResult::cancelled(index));
                    break;
                }
                let progress = |entries, size| {
                    let _ = progress_tx.try_send((index, entries, size));
                };
                let result = if let Some(profiler) = &execution.profiler {
                    enumerate_single_partition_profiled(
                        &case_root,
                        &data_source_id,
                        partition,
                        &cancel_token,
                        execution.deadline_unix_ms,
                        Some(&progress),
                        Some(profiler.clone()),
                    )
                } else {
                    enumerate_single_partition(
                        &case_root,
                        &data_source_id,
                        partition,
                        &cancel_token,
                        execution.deadline_unix_ms,
                        Some(&progress),
                    )
                };
                if result_tx.send(result).is_err() {
                    break;
                }
                if cancel_token.load(Ordering::Relaxed) {
                    break;
                }
            }
        })
        .map_err(ParallelEnumError::Io)
}

fn collect_results(
    submitted: usize,
    result_rx: &Receiver<PartitionResult>,
    progress_rx: &Receiver<ProgressMessage>,
    cancel: &AtomicBool,
    deadline_unix_ms: Option<u64>,
    progress_cb: &dyn Fn(usize, u32, &str),
) -> Result<Vec<PartitionResult>, ParallelEnumError> {
    let mut results = Vec::with_capacity(submitted);
    while results.len() < submitted {
        if !cancel.load(Ordering::Acquire) {
            ParallelEnumError::check_active(cancel, deadline_unix_ms)?;
        }
        drain_progress(progress_rx, results.len(), submitted, progress_cb);
        match result_rx.recv_timeout(Duration::from_millis(25)) {
            Ok(result) => {
                report_completion(&result, progress_cb);
                results.push(result);
            }
            Err(crossbeam_channel::RecvTimeoutError::Disconnected) => break,
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
        }
    }
    drain_progress(progress_rx, results.len(), submitted, progress_cb);
    Ok(results)
}

fn drain_progress(
    progress_rx: &Receiver<ProgressMessage>,
    done_count: usize,
    submitted: usize,
    progress_cb: &dyn Fn(usize, u32, &str),
) {
    while let Ok((index, entries, _)) = progress_rx.try_recv() {
        let percent = heartbeat_percent(done_count, submitted, entries);
        progress_cb(
            index,
            percent,
            &format!("Partition {index}: {entries} entries"),
        );
    }
}

fn report_completion(result: &PartitionResult, progress_cb: &dyn Fn(usize, u32, &str)) {
    let state = if result.error.is_some() {
        "failed"
    } else {
        "done"
    };
    progress_cb(
        result.index,
        100,
        &format!("Partition {} {state}", result.index),
    );
}

fn join_workers(handles: Vec<JoinHandle<()>>) -> Result<(), ParallelEnumError> {
    let mut panicked = false;
    for handle in handles {
        if let Err(error) = handle.join() {
            tracing::error!("Enumeration thread panicked: {:?}", error);
            panicked = true;
        }
    }
    if panicked {
        Err(ParallelEnumError::Filesystem(
            "Enumeration worker panicked".into(),
        ))
    } else {
        Ok(())
    }
}

/// Get the opt-in upper bound for explicit worker settings.
pub fn default_worker_count() -> usize {
    crate::import_scheduler::resolve_import_worker_count(None)
}

/// Resolve worker count from settings.
pub fn resolve_worker_count(max_import_workers: Option<usize>) -> usize {
    crate::import_scheduler::resolve_import_worker_count(max_import_workers)
}

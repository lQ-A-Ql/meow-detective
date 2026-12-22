//! Opt-in diagnostics. Process-wide counter deltas can overlap across workers;
//! they are logical transfer bytes, not storage-device telemetry.
use source_kernel::resources::ProcessCounterSnapshot;
use std::time::Instant;

pub(crate) fn measure<T, E>(
    stage: &'static str,
    operation: impl FnOnce() -> Result<T, E>,
) -> Result<T, E> {
    measure_with_outcome(stage, operation, |result| {
        if result.is_ok() {
            "complete"
        } else {
            "error"
        }
    })
}

pub(crate) fn measure_with_outcome<T, E>(
    stage: &'static str,
    operation: impl FnOnce() -> Result<T, E>,
    classify: impl FnOnce(&Result<T, E>) -> &'static str,
) -> Result<T, E> {
    if !tracing::enabled!(target: "meow_import_postprocess", tracing::Level::TRACE) {
        return operation();
    }
    let start_counters = ProcessCounterSnapshot::capture();
    let start = Instant::now();
    let result = operation();
    let usage = start_counters.usage_until(ProcessCounterSnapshot::capture(), start.elapsed());
    tracing::trace!(
        target: "meow_import_postprocess",
        stage,
        succeeded = result.is_ok(),
        outcome = classify(&result),
        elapsed_ns = usage.wall_time_ns,
        user_cpu_ns = ?usage.user_cpu_ns,
        kernel_cpu_ns = ?usage.kernel_cpu_ns,
        logical_read_bytes = ?usage.process_read_transfer_bytes,
        logical_write_bytes = ?usage.process_write_transfer_bytes,
        "postprocess stage finished"
    );
    result
}

mod benchmark;
mod journal;
mod parsing;
pub(crate) mod progress;
mod recorder;
pub(crate) mod results;
mod storage;

pub(crate) use benchmark::Counters;
pub use benchmark::ImportProfiler;
pub use journal::ImportProfileOutputError;
pub(crate) use parsing::{bytes_to_mb, elapsed_ms, mb_per_sec, rows_per_sec};
pub(crate) use progress::{
    emit_import_profile_progress, emit_phase_profile, emit_timed_phase_profile,
};
pub(crate) use recorder::PhaseRecorder;
pub(crate) use storage::sample_wal_size;

pub(crate) fn measure_optional<T, E>(
    profiler: Option<&ImportProfiler>,
    phase: domain::import::benchmark::ImportBenchmarkPhase,
    operation: impl FnOnce() -> Result<T, E>,
) -> Result<T, E> {
    match profiler {
        Some(profiler) => profiler.measure(phase, operation),
        None => operation(),
    }
}

pub(crate) fn measure_command<T>(
    profiler: Option<&ImportProfiler>,
    phase: domain::import::benchmark::ImportBenchmarkPhase,
    operation: impl FnOnce() -> Result<T, super::error::CatalogBuildError>,
) -> Result<T, super::error::CatalogBuildError> {
    let started = std::time::Instant::now();
    let result = operation();
    if let Some(profiler) = profiler {
        use domain::import::benchmark::ImportBenchmarkState as State;
        let state = match &result {
            Ok(_) => State::Completed,
            Err(error)
                if domain::error::ServiceErrorCategory::category(error)
                    == domain::error::ErrorCategory::Cancelled =>
            {
                State::Cancelled
            }
            Err(_) => State::Failed,
        };
        profiler.record(
            None,
            phase,
            Some(started.elapsed()),
            state,
            Counters::default(),
        );
        if result.is_ok() {
            profiler.check_output()?;
        }
    }
    result
}

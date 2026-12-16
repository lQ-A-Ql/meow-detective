use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use domain::import::benchmark::{ImportBenchmarkPhase as Phase, ImportBenchmarkState as State};

use super::benchmark::{Counters, ImportProfiler, Measurement};

/// Accumulate chunk timings locally and persist bounded progress checkpoints.
pub(crate) struct PhaseRecorder {
    profiler: Option<ImportProfiler>,
    partition: Option<usize>,
    measurements: BTreeMap<Phase, Measurement>,
    last_persisted: Option<(Phase, Instant)>,
}

impl PhaseRecorder {
    pub(crate) fn new(profiler: Option<ImportProfiler>, partition: Option<usize>) -> Self {
        Self {
            profiler,
            partition,
            measurements: BTreeMap::new(),
            last_persisted: None,
        }
    }

    pub(crate) fn measure<T, E>(
        &mut self,
        phase: Phase,
        operation: impl FnOnce() -> Result<T, E>,
    ) -> Result<T, E> {
        let started = self.start();
        let result = operation();
        self.record(
            phase,
            started,
            if result.is_ok() {
                State::Completed
            } else {
                State::Failed
            },
        );
        result
    }

    pub(crate) fn fork(&self) -> Self {
        Self::new(self.profiler.clone(), self.partition)
    }

    pub(crate) fn start(&self) -> Option<Instant> {
        self.profiler.as_ref().map(|_| Instant::now())
    }

    pub(crate) fn record(&mut self, phase: Phase, started: Option<Instant>, state: State) {
        if let Some(started) = started {
            self.record_duration(phase, Some(started.elapsed()), state);
        }
    }

    pub(crate) fn record_duration(
        &mut self,
        phase: Phase,
        duration: Option<Duration>,
        state: State,
    ) {
        if self.profiler.is_none() {
            return;
        }
        let sample = Measurement {
            state,
            duration,
            counters: Counters::default(),
            failures: u64::from(state == State::Failed),
        };
        match self.measurements.get_mut(&phase) {
            Some(existing) => existing.merge(&sample),
            None => {
                self.measurements.insert(phase, sample);
            }
        }
        self.checkpoint(phase);
    }

    pub(crate) fn count(&mut self, phase: Phase, counters: Counters) {
        if let Some(sample) = self.measurements.get_mut(&phase) {
            sample.counters.add(&counters);
        }
        self.checkpoint(phase);
    }

    pub(crate) fn cancel(&mut self, phase: Phase) {
        if let Some(sample) = self.measurements.get_mut(&phase) {
            sample.state = State::Cancelled;
            sample.failures = 0;
        }
        self.last_persisted = None;
        self.checkpoint(phase);
    }

    pub(crate) fn observe_staging_wal(
        &mut self,
        phase: Phase,
        conn: &(impl persistence_source::staging::StagingReadAccess + ?Sized),
    ) {
        if self.profiler.is_some() {
            let sampled_wal_bytes = conn.database_path().and_then(|path| {
                std::fs::metadata(format!("{}-wal", path.display()))
                    .ok()
                    .map(|metadata| metadata.len())
            });
            self.count(
                phase,
                Counters {
                    sampled_wal_bytes,
                    ..Counters::default()
                },
            );
        }
    }

    fn checkpoint(&mut self, phase: Phase) {
        if self.last_persisted.is_some_and(|(last_phase, time)| {
            last_phase == phase && time.elapsed() < Duration::from_millis(250)
        }) {
            return;
        }
        if let Some(profiler) = &self.profiler {
            profiler.persist_partition_progress(self.partition, &self.measurements);
            self.last_persisted = Some((phase, Instant::now()));
        }
    }
}

impl Drop for PhaseRecorder {
    fn drop(&mut self) {
        if let Some(profiler) = &self.profiler {
            profiler.publish(self.partition, std::mem::take(&mut self.measurements));
        }
    }
}

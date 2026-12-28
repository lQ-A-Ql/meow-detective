use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};
use tracing::{
    field::{Field, Visit},
    Event, Subscriber,
};
use tracing_subscriber::{layer::Context, prelude::*, Layer};

#[derive(Default)]
struct Measurement {
    stage: String,
    elapsed_ns: u64,
}

impl Visit for Measurement {
    fn record_debug(&mut self, _: &Field, _: &dyn std::fmt::Debug) {}
    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "stage" {
            self.stage = value.to_owned();
        }
    }
    fn record_u64(&mut self, field: &Field, value: u64) {
        if field.name() == "elapsed_ns" {
            self.elapsed_ns = value;
        }
    }
}

#[derive(Clone, Default)]
struct Totals {
    stages: Arc<Mutex<BTreeMap<String, (usize, u64)>>>,
}

impl<S: Subscriber> Layer<S> for Totals {
    fn on_event(&self, event: &Event<'_>, _: Context<'_, S>) {
        if event.metadata().fields().field("elapsed_ns").is_none() {
            return;
        }
        let mut sample = Measurement::default();
        event.record(&mut sample);
        let mut stages = self.stages.lock().unwrap();
        let total = stages.entry(sample.stage).or_default();
        total.0 += 1;
        total.1 += sample.elapsed_ns;
    }
}

impl Totals {
    fn report(&self, phase: &str) {
        eprintln!(
            "window phase={phase} stage_calls_and_ns={:?}",
            self.stages.lock().unwrap()
        );
    }
}

// Scoped to the coordinator thread. Nested measurements are inclusive.
pub(super) struct WindowProfile {
    totals: Totals,
    _guard: tracing::subscriber::DefaultGuard,
}

impl WindowProfile {
    pub(super) fn new() -> Self {
        let totals = Totals::default();
        let layer = totals
            .clone()
            .with_filter(tracing_subscriber::filter::filter_fn(|metadata| {
                metadata.target() == "meow_import_postprocess"
            }));
        Self {
            totals,
            _guard: tracing::subscriber::set_default(tracing_subscriber::registry().with(layer)),
        }
    }
    pub(super) fn before_exit(&self) -> impl Fn() + Send + 'static {
        let totals = self.totals.clone();
        move || totals.report("before_exit")
    }
    pub(super) fn finish(self, phase: &str) {
        self.totals.report(phase);
    }
}

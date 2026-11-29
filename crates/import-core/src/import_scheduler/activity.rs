use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock};

#[derive(Default)]
struct Counters {
    active: AtomicUsize,
    peak: AtomicUsize,
}

#[derive(Clone, Default)]
pub struct ImportActivity(Arc<Counters>);

pub struct ImportActivityGuard(Arc<Counters>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImportActivitySnapshot {
    pub active_sources: usize,
    pub peak_active_sources: usize,
}

impl ImportActivity {
    pub fn begin(&self) -> ImportActivityGuard {
        let active = self.0.active.fetch_add(1, Ordering::AcqRel) + 1;
        self.0.peak.fetch_max(active, Ordering::AcqRel);
        ImportActivityGuard(Arc::clone(&self.0))
    }

    pub fn snapshot(&self) -> ImportActivitySnapshot {
        ImportActivitySnapshot {
            active_sources: self.0.active.load(Ordering::Acquire),
            peak_active_sources: self.0.peak.load(Ordering::Acquire),
        }
    }
}

impl Drop for ImportActivityGuard {
    fn drop(&mut self) {
        self.0.active.fetch_sub(1, Ordering::AcqRel);
    }
}

pub fn global_import_activity() -> &'static ImportActivity {
    static ACTIVITY: LazyLock<ImportActivity> = LazyLock::new(ImportActivity::default);
    &ACTIVITY
}

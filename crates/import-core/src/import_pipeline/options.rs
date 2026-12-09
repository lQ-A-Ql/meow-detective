use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use crate::import_pipeline::emit::ImportEventSink;

/// Aggregated outcome counts for an import job.
#[derive(Debug, Clone, Default)]
pub struct JobOutcomeCounts {
    pub warning_count: u32,
    pub skipped_count: u32,
    pub failed_count: u32,
}

/// Options controlling import job execution.
#[derive(Clone, Copy)]
pub struct ImportJobOptions<'a> {
    pub event_sink: Option<&'a dyn ImportEventSink>,
    pub cancel_token: &'a Arc<AtomicBool>,
    pub deadline_unix_ms: Option<u64>,
    pub max_import_workers: Option<usize>,
}

impl JobOutcomeCounts {
    pub(crate) fn add_warnings(&mut self, count: usize) {
        self.warning_count = self.warning_count.saturating_add(count as u32);
    }

    pub(crate) fn add_failed(&mut self, count: u32) {
        self.failed_count = self.failed_count.saturating_add(count);
    }

    pub(crate) fn is_partial(&self) -> bool {
        self.warning_count > 0 || self.skipped_count > 0 || self.failed_count > 0
    }
}

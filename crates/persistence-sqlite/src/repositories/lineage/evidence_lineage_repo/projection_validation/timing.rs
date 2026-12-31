use std::time::Duration;

use super::Requirement;

#[derive(Default)]
struct Checks {
    calls: u64,
    visits: u64,
    cache_hits: u64,
    elapsed: Duration,
}

#[derive(Default)]
pub(super) struct ValidationTiming {
    available: Checks,
    receipt_inputs: Checks,
    output_queries: u64,
    output_rows: usize,
    output_elapsed: Duration,
    pub(super) version_write_elapsed: Duration,
    pub(super) execution_write_elapsed: Duration,
    pub(super) refresh_resets: u64,
    pub(super) output_limit_hits: u64,
}

impl ValidationTiming {
    fn checks(&mut self, requirement: Requirement) -> Option<&mut Checks> {
        match requirement {
            Requirement::Available => Some(&mut self.available),
            Requirement::ReceiptInputs => Some(&mut self.receipt_inputs),
            Requirement::Registered => None,
        }
    }

    pub(super) fn record_check(&mut self, requirement: Requirement, elapsed: Duration) {
        if let Some(checks) = self.checks(requirement) {
            checks.calls += 1;
            checks.elapsed += elapsed;
        }
    }

    pub(super) fn record_visit(&mut self, requirement: Requirement, cached: bool) {
        if let Some(checks) = self.checks(requirement) {
            checks.visits += 1;
            checks.cache_hits += u64::from(cached);
        }
    }

    pub(super) fn record_output_query(&mut self, rows: usize, elapsed: Duration) {
        self.output_queries += 1;
        self.output_rows += rows;
        self.output_elapsed += elapsed;
    }

    pub(super) fn emit(self, memo_capacity_evictions: usize, receipt_capacity_evictions: usize) {
        fn ns(duration: Duration) -> u64 {
            duration.as_nanos().try_into().unwrap_or(u64::MAX)
        }
        tracing::trace!(
            target: "meow_import_postprocess",
            stage = "lineageProjectionValidationInTx",
            available_checks = self.available.calls,
            available_visits = self.available.visits,
            available_cache_hits = self.available.cache_hits,
            available_check_ns = ns(self.available.elapsed),
            receipt_checks = self.receipt_inputs.calls,
            receipt_visits = self.receipt_inputs.visits,
            receipt_cache_hits = self.receipt_inputs.cache_hits,
            receipt_check_ns = ns(self.receipt_inputs.elapsed),
            output_queries = self.output_queries,
            output_rows = self.output_rows,
            output_query_ns = ns(self.output_elapsed),
            version_write_ns = ns(self.version_write_elapsed),
            execution_write_ns = ns(self.execution_write_elapsed),
            memo_capacity_evictions,
            receipt_capacity_evictions,
            refresh_resets = self.refresh_resets,
            output_limit_hits = self.output_limit_hits,
            "lineage validation measured before SQLite commit"
        );
    }
}

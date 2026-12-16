mod acceptance;
pub use acceptance::ImportAcceptance;

pub mod benchmark;
mod progress;

pub use progress::{
    CancellationState, ImportPhase, ImportPhaseMetrics, ImportPhaseProgress, ImportPhaseState,
    IndexCacheStatus, JobCancellation, PartialResult, PartialResultKind, PerformanceMetric,
    PerformanceReport, PerformanceReportSummary, ResultFreshness,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimelineWork {
    TimelineIdentity,
    TimelineWorkspace,
    TimelineEvents,
    TimelineGraphPrepare,
    TimelineGraph,
}

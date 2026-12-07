use domain::analysis_query::AnalysisExtractionProgressDto;
use domain::import::TimelineWork;

pub trait NativeProcessingProgress: Send + Sync {
    fn run_changed(&self, signal: &domain::structure_query::RunSignal);

    fn analysis(&self, progress: AnalysisExtractionProgressDto);

    fn timeline(
        &self,
        case_id: &str,
        source_id: &str,
        work: TimelineWork,
        done: u64,
        total: Option<u64>,
    );
}

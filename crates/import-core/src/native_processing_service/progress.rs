use domain::analysis_query::AnalysisExtractionProgressDto;
use transport::dto::TaskProgressWorkDto;

pub trait NativeProcessingProgress: Send + Sync {
    fn run_changed(&self, signal: &domain::structure_query::RunSignal);

    fn analysis(&self, progress: AnalysisExtractionProgressDto);

    fn timeline(
        &self,
        case_id: &str,
        source_id: &str,
        work: TaskProgressWorkDto,
        done: u64,
        total: Option<u64>,
    );
}

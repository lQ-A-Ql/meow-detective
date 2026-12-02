use transport::dto::{AnalysisExtractionProgressDto, TaskProgressWorkDto};

pub trait NativeProcessingProgress: Send + Sync {
    fn run_changed(&self, signal: &transport::dto::StructureRunSignalDto);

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

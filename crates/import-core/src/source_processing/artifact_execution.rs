use analysis_core::analysis_service::{
    self, AnalysisExtractionExecution, AnalysisServiceError, ImportSourceExtractionRequest,
};
use domain::DataSourcePlatform;
use transport::dto::AnalysisExtractionProgressDto;

pub(crate) fn execute(
    mut request: ImportSourceExtractionRequest<'_>,
    platform: DataSourcePlatform,
    progress: impl FnMut(AnalysisExtractionProgressDto),
) -> Result<AnalysisExtractionExecution, AnalysisServiceError> {
    request.categories = crate::import_pipeline::artifact_extraction_categories(platform)
        .ok_or_else(|| {
            AnalysisServiceError::Unsupported(
                "Source platform has no host artifact extraction".into(),
            )
        })?;
    analysis_service::run_import_source_extraction(request, progress)
}

pub(crate) fn has_retryable_failures(execution: &AnalysisExtractionExecution) -> bool {
    execution.retryable_failure_count > 0
}

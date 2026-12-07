use analysis_core::analysis_service::{
    self, AnalysisExtractionExecution, AnalysisServiceError, ImportSourceExtractionRequest,
};
use domain::analysis_query::AnalysisExtractionProgressDto;
use domain::DataSourcePlatform;

pub(crate) fn execute(
    request: ImportSourceExtractionRequest<'_>,
    platform: DataSourcePlatform,
    progress: impl FnMut(AnalysisExtractionProgressDto),
) -> Result<AnalysisExtractionExecution, AnalysisServiceError> {
    let categories =
        crate::import_pipeline::artifact_extraction_categories(platform).ok_or_else(|| {
            AnalysisServiceError::Unsupported(
                "Source platform has no host artifact extraction".into(),
            )
        })?;
    execute_selected(request, categories, progress)
}

pub(crate) fn execute_selected(
    mut request: ImportSourceExtractionRequest<'_>,
    categories: &'static [&'static str],
    progress: impl FnMut(AnalysisExtractionProgressDto),
) -> Result<AnalysisExtractionExecution, AnalysisServiceError> {
    request.categories = categories;
    analysis_service::run_import_source_extraction(request, progress)
}

pub(crate) fn has_retryable_failures(execution: &AnalysisExtractionExecution) -> bool {
    execution.retryable_failure_count > 0
}

use analysis_core::analysis_service::{
    self, AnalysisExtractionExecution, AnalysisInput, AnalysisRequest, AnalysisServiceError,
};
use domain::analysis_query::AnalysisExtractionProgressDto;

pub(crate) fn execute(
    input: &mut AnalysisInput<'_>,
    request: AnalysisRequest<'_>,
    progress: impl FnMut(AnalysisExtractionProgressDto),
) -> Result<AnalysisExtractionExecution, AnalysisServiceError> {
    let categories = crate::import_pipeline::artifact_extraction_categories(input.platform())
        .ok_or_else(|| {
            AnalysisServiceError::Unsupported(
                "Source platform has no host artifact extraction".into(),
            )
        })?;
    execute_selected(input, request, categories, progress)
}

pub(crate) fn execute_selected(
    input: &mut AnalysisInput<'_>,
    mut request: AnalysisRequest<'_>,
    categories: &'static [&'static str],
    progress: impl FnMut(AnalysisExtractionProgressDto),
) -> Result<AnalysisExtractionExecution, AnalysisServiceError> {
    request.categories = categories;
    analysis_service::run_bound_analysis(input, request, progress)
}

pub(crate) fn has_retryable_failures(execution: &AnalysisExtractionExecution) -> bool {
    execution.retryable_failure_count > 0
}

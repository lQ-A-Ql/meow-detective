use analysis_core::analysis_service::{self, AnalysisSourceReadRuntime};
use domain::analysis_query::AnalysisParseStatusDto;

use super::{
    admission::ProcessingInput, result::WorkOutput, NativeProcessingError, NativeProcessingRequest,
};

pub(super) fn execute(
    request: &NativeProcessingRequest<'_>,
    input: &ProcessingInput,
) -> Result<WorkOutput, NativeProcessingError> {
    let runtime = AnalysisSourceReadRuntime::default()
        .with_publication(input.publication.clone())
        .with_max_workers(request.max_workers);
    let result = analysis_service::run_source_android_analysis_with_cancel(
        request.case_conn,
        request.case_root,
        &input.case_id,
        &input.source_id,
        input.scope.clone(),
        &runtime,
        &request.cancel,
    )?;
    let mut output = WorkOutput::new(serde_json::json!({
        "analysis": result, "parser": "android.system-packages.v1",
    }));
    output.counts.scanned_inputs = result.scanned_file_count;
    if result.status == AnalysisParseStatusDto::Partial {
        output.counts.failed_inputs = 1;
    }
    output.diagnostics = result.warnings;
    Ok(output)
}

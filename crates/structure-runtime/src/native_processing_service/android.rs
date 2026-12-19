use analysis_core::analysis_service::{self, AnalysisInput};
use domain::analysis_query::AnalysisParseStatusDto;

use super::{
    admission::ProcessingInput, result::WorkOutput, NativeProcessingError, NativeProcessingRequest,
};

pub(super) fn execute(
    request: &mut NativeProcessingRequest<'_>,
    input: &mut ProcessingInput,
) -> Result<WorkOutput, NativeProcessingError> {
    let runtime = request
        .read_runtime
        .clone()
        .with_max_workers(request.max_workers);
    let mut analysis = AnalysisInput::new(
        &mut *request.case_conn,
        &mut input.source,
        request.case_root,
        input.scope.clone(),
        input.publication.clone(),
        input.platform,
    )?;
    let result =
        analysis_service::run_bound_android_analysis(&mut analysis, &runtime, &request.cancel)?;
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

use persistence_source::analysis_results::{AnalysisResult, AnalysisResultError};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ResultManifest {
    pub generation: String,
}

#[derive(Debug, Deserialize)]
struct ResultOutput {
    manifest: ResultManifest,
}

pub(crate) fn parse(result: &AnalysisResult) -> Result<ResultManifest, AnalysisResultError> {
    let output: ResultOutput = serde_json::from_value(result.output.clone())
        .map_err(|error| AnalysisResultError::Json(error))?;
    Ok(output.manifest)
}

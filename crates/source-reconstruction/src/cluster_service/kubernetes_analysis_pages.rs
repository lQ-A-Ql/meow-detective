use std::path::Path;

use domain::structure::SourceRevisionRef;
use persistence_source::analysis_results::{
    read_analysis_result, AnalysisResultError, AnalysisResultRef,
};
use serde::Deserialize;
use serde_json::Value;

use super::{ClusterServiceError, Result};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PageManifest {
    page_count: u64,
    record_count: u64,
    last_page: Option<AnalysisResultRef>,
    page_rows: u32,
    page_bytes: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StoredPage {
    index: u64,
    previous: Option<AnalysisResultRef>,
    records: Vec<Value>,
}

pub(super) enum ArtifactSummariesRead {
    Loaded(Vec<Value>),
    Stale,
}

pub(super) fn read_artifact_summaries(
    case_root: &Path,
    revision: &SourceRevisionRef,
    output: &Value,
) -> Result<ArtifactSummariesRead> {
    let Some(raw_manifest) = output.get("artifactPages") else {
        let inline = output
            .get("artifacts")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        return Ok(ArtifactSummariesRead::Loaded(inline));
    };
    let manifest: PageManifest = serde_json::from_value(raw_manifest.clone())?;
    if manifest.page_count == 0 {
        if manifest.record_count != 0 || manifest.last_page.is_some() {
            return Err(invalid_page("artifactPages manifest mismatch"));
        }
        return Ok(ArtifactSummariesRead::Loaded(Vec::new()));
    }
    let mut cursor = manifest.last_page.clone();
    let mut remaining = manifest.page_count;
    let mut total_records = 0u64;
    let mut pages = Vec::with_capacity(manifest.page_count as usize);
    while let Some(reference) = cursor {
        let stored = match read_analysis_result(case_root, revision, &reference.receipt_id) {
            Ok(stored) => stored,
            Err(
                AnalysisResultError::SourceChanged
                | AnalysisResultError::GenerationMismatch
                | AnalysisResultError::GenerationRetired,
            ) => return Ok(ArtifactSummariesRead::Stale),
            Err(error) => {
                return Err(ClusterServiceError::Db(
                    persistence_sqlite::DbError::System(error.to_string()),
                ));
            }
        };
        if stored.reference != reference
            || stored.receipt.source_revision != *revision
            || remaining == 0
            || serde_json::to_vec(&stored.output)?.len() as u64 > manifest.page_bytes
        {
            return Err(invalid_page("artifact summary page integrity check failed"));
        }
        let page: StoredPage = serde_json::from_value(stored.output)?;
        remaining -= 1;
        if page.index != remaining
            || page.records.is_empty()
            || page.records.len() > manifest.page_rows as usize
        {
            return Err(invalid_page("artifact summary page sequence check failed"));
        }
        total_records += page.records.len() as u64;
        cursor = page.previous;
        pages.push(page.records);
    }
    if remaining != 0 || total_records != manifest.record_count {
        return Err(invalid_page("artifact summary page count mismatch"));
    }
    let mut records = Vec::with_capacity(total_records as usize);
    for page in pages.into_iter().rev() {
        records.extend(page);
    }
    Ok(ArtifactSummariesRead::Loaded(records))
}

fn invalid_page(message: &'static str) -> ClusterServiceError {
    ClusterServiceError::Db(persistence_sqlite::DbError::System(message.to_string()))
}

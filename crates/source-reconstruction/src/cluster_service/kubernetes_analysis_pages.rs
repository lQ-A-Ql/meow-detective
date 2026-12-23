use std::path::Path;

use domain::structure::{SnapshotAnalysisReceipt, SourceRevisionRef};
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
    root_receipt: &SnapshotAnalysisReceipt,
    output: &Value,
) -> Result<ArtifactSummariesRead> {
    let expected_count = output
        .pointer("/inventory/artifactCount")
        .and_then(Value::as_u64);
    let Some(raw_manifest) = output.get("artifactPages") else {
        if output.get("schemaVersion").and_then(Value::as_u64) != Some(1) {
            return Err(invalid_page(
                "artifactPages is required for kubernetes-metadata schemaVersion >= 2",
            ));
        }
        let inline = output
            .get("artifacts")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if expected_count.is_some_and(|count| count != inline.len() as u64) {
            return Err(invalid_page("inline artifact count mismatch"));
        }
        return Ok(ArtifactSummariesRead::Loaded(inline));
    };
    let manifest: PageManifest = serde_json::from_value(raw_manifest.clone())?;
    if expected_count.is_some_and(|count| count != manifest.record_count) {
        return Err(invalid_page(
            "artifactPages record count does not match inventory.artifactCount",
        ));
    }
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
            Err(AnalysisResultError::SourceChanged | AnalysisResultError::GenerationRetired) => {
                if root_is_changed_or_retired(case_root, revision, &root_receipt.id)? {
                    return Ok(ArtifactSummariesRead::Stale);
                }
                return Err(invalid_page(
                    "artifact summary page is stale or retired while root receipt remains valid",
                ));
            }
            Err(error) => {
                return Err(ClusterServiceError::Db(
                    persistence_sqlite::DbError::System(error.to_string()),
                ));
            }
        };
        if stored.reference != reference
            || stored.receipt.source_revision != *revision
            || stored.receipt.generation_identity != root_receipt.generation_identity
            || stored.receipt.attempt != root_receipt.attempt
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
    if remaining != 0
        || total_records != manifest.record_count
        || expected_count.is_some_and(|count| count != total_records)
    {
        return Err(invalid_page("artifact summary page count mismatch"));
    }
    let mut records = Vec::with_capacity(total_records as usize);
    for page in pages.into_iter().rev() {
        records.extend(page);
    }
    Ok(ArtifactSummariesRead::Loaded(records))
}

fn root_is_changed_or_retired(
    case_root: &Path,
    revision: &SourceRevisionRef,
    root_receipt_id: &str,
) -> Result<bool> {
    match read_analysis_result(case_root, revision, root_receipt_id) {
        Err(AnalysisResultError::SourceChanged | AnalysisResultError::GenerationRetired) => {
            Ok(true)
        }
        Ok(_) => Ok(false),
        Err(error) => Err(ClusterServiceError::Db(
            persistence_sqlite::DbError::System(error.to_string()),
        )),
    }
}

fn invalid_page(message: &'static str) -> ClusterServiceError {
    ClusterServiceError::Db(persistence_sqlite::DbError::System(message.to_string()))
}

#[cfg(test)]
#[path = "../../tests/unit/cluster_service/kubernetes_analysis_pages.rs"]
mod tests;

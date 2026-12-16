mod aggregation;
mod fields;

use crate::analysis_service::AnalysisServiceError;
use domain::report::ReportSourceSummary;
use persistence_source::store as meta;
use persistence_source::store::ArtifactRecordStore;
use persistence_source::store::ScanDirection;
use persistence_source::store::SourceStore;
use std::sync::atomic::AtomicBool;

pub use aggregation::Summary as ReportSummaryAccumulator;

pub fn summary_key(source_id: &str) -> Result<Vec<u8>, AnalysisServiceError> {
    meta::report_summary_key(source_id)
        .map_err(|error| AnalysisServiceError::Other(error.to_string()))
}

pub(crate) fn uses_family(family: &str) -> bool {
    fields::FAMILIES.contains(&family)
}

pub(crate) fn rebuild_if_needed(
    store: &SourceStore,
    source_id: &str,
    changed: bool,
    cancel: &AtomicBool,
) -> Result<(), AnalysisServiceError> {
    crate::analysis_service::ensure_not_cancelled(cancel)?;
    if !changed
        && meta::has_report_summary(store, source_id)
            .map_err(|error| AnalysisServiceError::Other(error.to_string()))?
    {
        return Ok(());
    }
    rebuild(store, source_id, cancel)
}

pub(crate) fn rebuild(
    store: &SourceStore,
    source_id: &str,
    cancel: &AtomicBool,
) -> Result<(), AnalysisServiceError> {
    let repository = ArtifactRecordStore::from_source_store(store.clone());
    let snapshot = repository.read_snapshot();
    let mut summary = aggregation::Summary::default();
    for family in fields::FAMILIES {
        let mut cursor = None;
        loop {
            crate::analysis_service::ensure_not_cancelled(cancel)?;
            let page = repository
                .list_by_type(
                    &snapshot,
                    source_id,
                    family,
                    cursor.as_deref(),
                    ScanDirection::Forward,
                    64,
                )
                .map_err(|error| AnalysisServiceError::Other(error.to_string()))?;
            for record in page.records {
                summary.push(&record.artifact_type, &record.attrs)?;
            }
            cursor = page.next_cursor;
            if cursor.is_none() {
                break;
            }
        }
    }
    let data: ReportSourceSummary = summary.finish();
    meta::write_report_summary(store, source_id, &data)
        .map_err(|error| AnalysisServiceError::Other(error.to_string()))?;
    Ok(())
}

#[cfg(test)]
#[path = "../../../tests/unit/analysis_service/report_summary.rs"]
mod tests;

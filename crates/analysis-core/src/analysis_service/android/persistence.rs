use domain::DataSourceId;
use persistence_source::store::{ParserRecordStore, PersistMode};
use persistence_source::SourceWriteAccess;
use std::sync::atomic::AtomicBool;

use super::{
    model::{AndroidFact, AndroidPackage},
    records,
};
use crate::analysis_service::{cancellation::ensure_not_cancelled, AnalysisServiceError};

#[cfg(test)]
#[path = "../../../tests/unit/analysis_service/android/persistence.rs"]
mod tests;

pub(super) fn persist_android_analysis(
    source_conn: &(impl SourceWriteAccess + ?Sized),
    data_source_id: &DataSourceId,
    facts: &[AndroidFact],
    packages: &[AndroidPackage],
    cancel: &AtomicBool,
) -> Result<(), AnalysisServiceError> {
    ensure_not_cancelled(cancel)?;
    let owner = persistence_source::control::identity::source_id(source_conn)?;
    if owner.as_deref() != Some(data_source_id.0.as_str()) {
        return Err(AnalysisServiceError::InvalidInput(
            "Android output source does not match the bound source writer".into(),
        ));
    }
    let source =
        persistence_source::runtime::open_store_for_write(source_conn)?.ok_or_else(|| {
            AnalysisServiceError::InvalidInput("source detail storage is missing".into())
        })?;
    let mut output = Vec::with_capacity(facts.len().saturating_add(packages.len()));
    for fact in facts {
        ensure_not_cancelled(cancel)?;
        output.push(records::fact_record(fact, data_source_id)?);
    }
    for package in packages {
        ensure_not_cancelled(cancel)?;
        output.push(records::package_record(package, data_source_id)?);
    }
    ParserRecordStore::from_source_store((*source).clone())
        .replace_family_with_control(
            &data_source_id.0,
            records::FAMILY,
            &output,
            PersistMode::SyncAll,
            cancel,
            |_| {},
        )
        .map(|_| ())
        .map_err(|error| match error {
            persistence_source::store::StorageError::Cancelled => AnalysisServiceError::Cancelled,
            error => AnalysisServiceError::Other(error.to_string()),
        })
}

use std::sync::atomic::AtomicBool;

use persistence_source::store::clear_unconfirmed_analysis_outputs;
use persistence_source::store::AnalysisBaselineError;
use persistence_source::store::SourceStore;

use crate::analysis_service::AnalysisServiceError;

pub(super) fn clear_unconfirmed(
    store: &SourceStore,
    cancel: &AtomicBool,
) -> Result<(), AnalysisServiceError> {
    clear_unconfirmed_analysis_outputs(store, cancel).map_err(|error| match error {
        AnalysisBaselineError::Cancelled => AnalysisServiceError::Cancelled,
        AnalysisBaselineError::CatalogMetadataChanged
        | AnalysisBaselineError::MissingCatalogMetadata => {
            AnalysisServiceError::InvalidInput(error.to_string())
        }
        AnalysisBaselineError::Storage(error) => super::clone_error(error),
    })
}

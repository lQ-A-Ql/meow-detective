use std::sync::{atomic::AtomicBool, Arc, RwLockWriteGuard};

use persistence_source::store as analysis_baseline;
use persistence_source::store::AnalysisBaselineError;
use persistence_source::store::SourceReadHandle;
use persistence_source::store::SourceReadSnapshot;
use persistence_source::store::SourceStore;
use source_kernel::source_runtime::SourceReadScope;

use super::{clone_error, AnalysisServiceError};
use crate::analysis_service::ensure_not_cancelled;

#[cfg(test)]
#[path = "../../../../tests/unit/analysis_service/extraction/native_output_metadata.rs"]
mod tests;

pub(super) struct MetadataPublication {
    source: Arc<SourceReadHandle>,
    sequence: u64,
}

impl MetadataPublication {
    pub(super) fn generation_name(&self) -> Result<&str, AnalysisServiceError> {
        self.source
            .path()
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| {
                AnalysisServiceError::InvalidInput("source generation name is invalid".into())
            })
    }

    pub(super) fn capture(
        source: Arc<SourceReadHandle>,
    ) -> Result<(Self, SourceReadSnapshot), AnalysisServiceError> {
        let sequence = source.catalog_update_sequence().map_err(clone_error)?;
        let fence = source.catalog_update_fence(sequence).map_err(clone_error)?;
        let snapshot = source.read_snapshot();
        drop(fence);
        Ok((Self { source, sequence }, snapshot))
    }

    pub(super) fn fence(&self) -> Result<RwLockWriteGuard<'_, ()>, AnalysisServiceError> {
        self.source
            .catalog_update_fence(self.sequence)
            .map_err(|error| match error {
                persistence_source::store::StorageError::WriteConflict => {
                    AnalysisServiceError::InvalidInput(
                        "source metadata changed after the analysis snapshot".into(),
                    )
                }
                error => clone_error(error),
            })
    }
}

pub(super) fn capture_current(
    connection: &(impl persistence_source::SourceReadAccess + ?Sized),
    scope: &SourceReadScope,
    cancel: &AtomicBool,
) -> Result<(MetadataPublication, SourceReadSnapshot), AnalysisServiceError> {
    ensure_not_cancelled(cancel)?;
    scope.validate_full()?;
    let source = &scope.source().source_id;
    let current = persistence_source::runtime::require_source_store(connection)?;
    let manifest = current.generation_manifest(source).map_err(clone_error)?;
    let catalog_identity =
        serde_json::json!({"immutable":manifest.immutable_data_digest}).to_string();
    if catalog_identity != scope.generation_identity() {
        return Err(AnalysisServiceError::InvalidInput(
            "current metadata belongs to another catalog".into(),
        ));
    }
    MetadataPublication::capture(Arc::new(current))
}

pub(super) fn merge_snapshot(
    scope: &SourceReadScope,
    target: &SourceStore,
    published: &SourceReadSnapshot,
    cancel: &AtomicBool,
) -> Result<(), AnalysisServiceError> {
    let retained = target.database().read_snapshot();
    merge_retained(target, &retained, published, cancel)?;
    merge_new(target, &retained, published, cancel)?;
    ensure_not_cancelled(cancel)?;
    scope.validate_full()?;
    Ok(())
}

fn merge_retained(
    target: &SourceStore,
    retained: &SourceReadSnapshot,
    published: &SourceReadSnapshot,
    cancel: &AtomicBool,
) -> Result<(), AnalysisServiceError> {
    analysis_baseline::merge_retained_metadata(target, retained, published, cancel)
        .map_err(map_baseline_error)
}

fn merge_new(
    target: &SourceStore,
    retained: &SourceReadSnapshot,
    published: &SourceReadSnapshot,
    cancel: &AtomicBool,
) -> Result<(), AnalysisServiceError> {
    analysis_baseline::merge_new_metadata(target, retained, published, cancel)
        .map_err(map_baseline_error)
}

fn map_baseline_error(error: AnalysisBaselineError) -> AnalysisServiceError {
    match error {
        AnalysisBaselineError::Cancelled => AnalysisServiceError::Cancelled,
        AnalysisBaselineError::CatalogMetadataChanged
        | AnalysisBaselineError::MissingCatalogMetadata => {
            AnalysisServiceError::InvalidInput(error.to_string())
        }
        AnalysisBaselineError::Storage(error) => clone_error(error),
    }
}

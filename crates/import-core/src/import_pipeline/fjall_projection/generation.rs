use crate::native_catalog_service::NativeCatalogError as CatalogBuildError;
pub(super) use persistence_source::publication::active_generation_root;
use persistence_source::publication::publish_generation;
pub(super) use persistence_source::publication::GenerationProgress;
pub(super) use persistence_source::publication::GenerationPublication;
use persistence_source::publication::GenerationPublicationError;
use std::sync::atomic::AtomicBool;

pub(super) fn publish(
    request: GenerationPublication<'_>,
    progress: impl FnMut(GenerationProgress),
) -> Result<(), CatalogBuildError> {
    publish_generation(request, progress).map_err(|error| match error {
        GenerationPublicationError::Cancelled => CatalogBuildError::Cancelled,
        GenerationPublicationError::DeadlineExceeded => CatalogBuildError::Io(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            "source publication deadline expired",
        )),
        GenerationPublicationError::PathMismatch => CatalogBuildError::PublicationPathMismatch,
        GenerationPublicationError::InUse => CatalogBuildError::GenerationInUse,
        GenerationPublicationError::Storage(error) => CatalogBuildError::Storage(error),
        GenerationPublicationError::Generation(error) => CatalogBuildError::Fjall(error),
    })
}

pub(super) fn check_active(
    cancel: &AtomicBool,
    deadline_unix_ms: Option<u64>,
) -> Result<(), CatalogBuildError> {
    Ok(evidence_core::reader::check_read_control(
        cancel,
        deadline_unix_ms,
    )?)
}

#[cfg(test)]
#[path = "../../../tests/unit/import_pipeline/fjall_projection/generation.rs"]
mod tests;

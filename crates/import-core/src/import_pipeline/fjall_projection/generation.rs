use persistence_source::fjall::{DatabaseConfig, PersistMode, SourceBuildLayout, SourceStore};
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};
use transport::CommandError;

pub(super) fn active_generation_root(layout: &SourceBuildLayout) -> (bool, PathBuf) {
    let published = layout.published_path().is_dir();
    let root = if published {
        layout.published_path()
    } else {
        layout.build_path()
    };
    (published, root)
}

pub(super) fn publication_receipt(
    connection: &rusqlite::Connection,
    source_id: &str,
) -> Result<String, CommandError> {
    let source = persistence_source::detail::require_source_store(connection)
        .map_err(CommandError::from_service_error)?;
    let manifest = persistence_source::fjall::read_source_generation_manifest(&source, source_id)
        .map_err(|error| CommandError::internal(error.to_string()))?;
    let mut digest = [0u8; 32];
    hex::decode_to_slice(&manifest.projection_batch_digest, &mut digest)
        .map_err(|error| CommandError::internal(error.to_string()))?;
    let receipt = source
        .database()
        .batch_receipt_state_for_digest(&digest)
        .map_err(|error| CommandError::internal(error.to_string()))?;
    if !matches!(
        receipt,
        persistence_source::fjall::BatchReceiptState::Present { .. }
    ) {
        return Err(CommandError::internal(
            "published source generation batch receipt is missing or corrupt",
        ));
    }
    Ok(manifest.projection_batch_digest)
}

pub(super) struct GenerationPublication<'a> {
    pub layout: &'a SourceBuildLayout,
    pub root: &'a Path,
    pub existing: bool,
    pub source_id: &'a str,
    pub attempt: &'a str,
    pub digest: &'a str,
    pub cancel: &'a AtomicBool,
}

pub(super) enum GenerationProgress {
    Verifying { records: u64, bytes: u64 },
    Verified,
}

pub(super) fn publish(
    request: GenerationPublication<'_>,
    mut progress: impl FnMut(GenerationProgress),
) -> Result<(), CommandError> {
    let GenerationPublication {
        layout,
        root,
        existing,
        source_id,
        attempt,
        digest,
        cancel,
    } = request;
    check_cancel(cancel)?;
    let expected = if existing {
        layout.published_path()
    } else {
        layout.build_path()
    };
    if expected != root {
        return Err(CommandError::internal(
            "source publication path does not match generation state",
        ));
    }
    let _guard = source_kernel::storage_runtime::close_source_store_at_path(root)
        .map_err(|error| CommandError::internal(error.to_string()))?
        .ok_or_else(|| CommandError::internal("Fjall source generation is still in use"))?;
    let source = SourceStore::open(root, DatabaseConfig::default())
        .map_err(|error| CommandError::internal(error.to_string()))?;
    let verification_progress =
        |records, bytes| progress(GenerationProgress::Verifying { records, bytes });
    if existing {
        persistence_source::fjall::replace_source_generation_with_control(
            &source,
            source_id,
            attempt,
            digest,
            cancel,
            verification_progress,
        )
    } else {
        persistence_source::fjall::seal_source_generation_with_control(
            &source,
            source_id,
            attempt,
            digest,
            cancel,
            verification_progress,
        )
    }
    .map_err(storage_error)?;
    check_cancel(cancel)?;
    source
        .database()
        .persist(PersistMode::SyncAll)
        .map_err(|error| CommandError::internal(error.to_string()))?;
    drop(source);
    progress(GenerationProgress::Verified);
    check_cancel(cancel)?;
    if !existing {
        persistence_source::fjall::publish_source_generation(root, layout.published_path())
            .map_err(storage_error)?;
    }
    Ok(())
}

pub(super) fn check_cancel(cancel: &AtomicBool) -> Result<(), CommandError> {
    if cancel.load(Ordering::Acquire) {
        return Err(CommandError::cancelled("Catalog projection cancelled"));
    }
    Ok(())
}

fn storage_error(error: persistence_source::fjall::FjallStorageError) -> CommandError {
    match error {
        persistence_source::fjall::FjallStorageError::Cancelled => {
            CommandError::cancelled("Catalog generation verification cancelled")
        }
        error => CommandError::internal(error.to_string()),
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/import_pipeline/fjall_projection/generation.rs"]
mod tests;

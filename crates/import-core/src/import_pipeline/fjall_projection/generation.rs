use persistence_source::fjall::{DatabaseConfig, PersistMode, SourceBuildLayout, SourceStore};
use std::{
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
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

pub(super) struct GenerationPublication<'a> {
    pub layout: &'a SourceBuildLayout,
    pub root: &'a Path,
    pub existing: bool,
    pub source_id: &'a str,
    pub attempt: &'a str,
    pub digest: &'a str,
    pub cancel: &'a AtomicBool,
    pub deadline_unix_ms: Option<u64>,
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
        deadline_unix_ms,
    } = request;
    check_active(cancel, deadline_unix_ms)?;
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
    check_active(cancel, deadline_unix_ms)?;
    source
        .database()
        .persist(PersistMode::SyncAll)
        .map_err(|error| CommandError::internal(error.to_string()))?;
    drop(source);
    progress(GenerationProgress::Verified);
    check_active(cancel, deadline_unix_ms)?;
    if !existing {
        persistence_source::fjall::publish_source_generation(root, layout.published_path())
            .map_err(storage_error)?;
    }
    Ok(())
}

pub(super) fn check_active(
    cancel: &AtomicBool,
    deadline_unix_ms: Option<u64>,
) -> Result<(), CommandError> {
    evidence_core::reader::check_read_control(cancel, deadline_unix_ms)
        .map_err(crate::import_pipeline::resource_error::command_error)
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

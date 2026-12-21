use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

use persistence_fjall::{DatabaseConfig, FjallStorageError, PersistMode, SourceBuildLayout};

use crate::runtime::{close_source_store_at_path, StorageRuntimeError};

pub fn active_generation_root(layout: &SourceBuildLayout) -> (bool, PathBuf) {
    let published = layout.published_path().is_dir();
    let root = if published {
        layout.published_path()
    } else {
        layout.build_path()
    };
    (published, root)
}

pub struct GenerationPublication<'a> {
    pub layout: &'a SourceBuildLayout,
    pub root: &'a Path,
    pub existing: bool,
    pub source_id: &'a str,
    pub attempt: &'a str,
    pub digest: &'a str,
    pub cancel: &'a AtomicBool,
    pub deadline_unix_ms: Option<u64>,
}

pub enum GenerationProgress {
    Verifying { records: u64, bytes: u64 },
    Verified,
}

#[derive(Debug, thiserror::Error)]
pub enum GenerationPublicationError {
    #[error("source generation publication was cancelled")]
    Cancelled,
    #[error("source generation publication deadline expired")]
    DeadlineExceeded,
    #[error("publication path differs from its generation")]
    PathMismatch,
    #[error("source generation is still in use")]
    InUse,
    #[error(transparent)]
    Storage(#[from] StorageRuntimeError),
    #[error(transparent)]
    Generation(#[from] FjallStorageError),
}

pub fn publish_generation(
    request: GenerationPublication<'_>,
    mut progress: impl FnMut(GenerationProgress),
) -> Result<(), GenerationPublicationError> {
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
        return Err(GenerationPublicationError::PathMismatch);
    }
    let verification_progress =
        |records, bytes| progress(GenerationProgress::Verifying { records, bytes });
    let initial_seal = existing
        && !root
            .join(persistence_fjall::SOURCE_GENERATION_MANIFEST_FILE)
            .try_exists()
            .map_err(FjallStorageError::Io)?
        && !root
            .join(persistence_fjall::SOURCE_GENERATION_SEAL_FILE)
            .try_exists()
            .map_err(FjallStorageError::Io)?;
    let guard;
    let source = if initial_seal {
        crate::runtime::open_source_store_at_path(root)?
    } else {
        guard = close_source_store_at_path(root)?.ok_or(GenerationPublicationError::InUse)?;
        std::sync::Arc::new(guard.open_exclusive(DatabaseConfig::default())?)
    };
    let seal_start = std::time::Instant::now();
    if existing && !initial_seal {
        persistence_fjall::replace_source_generation_with_control(
            &source,
            source_id,
            attempt,
            digest,
            cancel,
            verification_progress,
        )
    } else {
        persistence_fjall::seal_source_generation_with_control(
            &source,
            source_id,
            attempt,
            digest,
            cancel,
            verification_progress,
        )
    }?;
    tracing::trace!(target:"meow_import_postprocess",stage="catalogSeal",
        elapsed_ns=seal_start.elapsed().as_nanos() as u64,existing,initial_seal,"catalog seal written");
    check_active(cancel, deadline_unix_ms)?;
    let switch_start = std::time::Instant::now();
    source.database().persist(PersistMode::SyncAll)?;
    drop(source);
    progress(GenerationProgress::Verified);
    check_active(cancel, deadline_unix_ms)?;
    if !existing {
        persistence_fjall::publish_source_generation(root, layout.published_path())?;
    }
    tracing::trace!(target:"meow_import_postprocess",stage="catalogSwitch",
        elapsed_ns=switch_start.elapsed().as_nanos() as u64,"catalog synchronized and published");
    Ok(())
}

fn check_active(
    cancel: &AtomicBool,
    deadline_unix_ms: Option<u64>,
) -> Result<(), GenerationPublicationError> {
    if cancel.load(Ordering::Acquire) {
        return Err(GenerationPublicationError::Cancelled);
    }
    if deadline_unix_ms.is_some_and(|deadline| {
        i128::from(chrono::Utc::now().timestamp_millis()) >= i128::from(deadline)
    }) {
        return Err(GenerationPublicationError::DeadlineExceeded);
    }
    Ok(())
}

//! Generation lifecycle, cloning, manifest inspection, and stream-replace helpers
//! with default storage tuning encapsulated inside `persistence-source`.

use std::{path::Path, sync::atomic::AtomicBool};

use persistence_fjall::{
    clone_catalog_generation_with_control, clone_verified_generation_with_control, DatabaseConfig,
    FjallStorageError, PersistMode, SegmentLimits, SegmentedReplaceOutcome, SourceCloneProgress,
    SourceReadSnapshot, SourceStore, TimelineRecord, TimelineRecordStore, TimelineStreamError,
    VerifiedGenerationClone, WriteSessionConfig, SOURCE_GENERATION_MANIFEST_FILE,
    SOURCE_GENERATION_SEAL_FILE,
};

use super::WriteDurability;

pub fn open_store_default(path: impl AsRef<Path>) -> Result<SourceStore, FjallStorageError> {
    SourceStore::open(path.as_ref(), DatabaseConfig::default())
}

pub fn has_generation_manifest(dir: impl AsRef<Path>) -> bool {
    dir.as_ref().join(SOURCE_GENERATION_MANIFEST_FILE).is_file()
}

pub fn has_generation_markers(dir: &Path) -> std::io::Result<bool> {
    Ok(dir.join(SOURCE_GENERATION_MANIFEST_FILE).try_exists()?
        || dir.join(SOURCE_GENERATION_SEAL_FILE).try_exists()?)
}

pub fn read_generation_seal_bytes(store: &SourceStore) -> std::io::Result<Option<Vec<u8>>> {
    read_generation_seal_at(store.database().path())
}

pub fn read_generation_seal_bytes_from_read(
    store: &persistence_fjall::SourceReadHandle,
) -> std::io::Result<Option<Vec<u8>>> {
    read_generation_seal_at(store.path())
}

fn read_generation_seal_at(path: &Path) -> std::io::Result<Option<Vec<u8>>> {
    match std::fs::read(path.join(SOURCE_GENERATION_SEAL_FILE)) {
        Ok(seal) => Ok(Some(seal)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

pub fn clone_verified_generation_default<F>(
    source: &SourceStore,
    snapshot: &SourceReadSnapshot,
    source_id: &str,
    target_dir: impl AsRef<Path>,
    cancel: &AtomicBool,
    on_progress: F,
) -> Result<(SourceStore, VerifiedGenerationClone), FjallStorageError>
where
    F: FnMut(SourceCloneProgress),
{
    clone_verified_generation_with_control(
        source,
        snapshot,
        source_id,
        target_dir.as_ref(),
        DatabaseConfig::default(),
        cancel,
        on_progress,
    )
}

pub fn clone_catalog_generation_default<F>(
    source: &SourceStore,
    source_id: &str,
    target_dir: impl AsRef<Path>,
    cancel: &AtomicBool,
    on_progress: F,
) -> Result<SourceStore, FjallStorageError>
where
    F: FnMut(SourceCloneProgress),
{
    clone_catalog_generation_with_control(
        source,
        source_id,
        target_dir.as_ref(),
        DatabaseConfig::default(),
        cancel,
        on_progress,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn replace_timeline_by_parser_prefix_parallel<E, F>(
    timeline: &TimelineRecordStore,
    source_id: &str,
    parser_prefix: &str,
    identity: &str,
    durability: WriteDurability,
    cancel: &AtomicBool,
    next_batch: F,
) -> Result<SegmentedReplaceOutcome, TimelineStreamError<E>>
where
    F: FnMut() -> Result<Option<Vec<TimelineRecord>>, E>,
    E: std::error::Error + 'static,
{
    timeline.replace_by_parser_prefix_parallel(
        source_id,
        parser_prefix,
        identity,
        PersistMode::from(durability),
        SegmentLimits::default_limits(),
        WriteSessionConfig::default(),
        cancel,
        next_batch,
    )
}

pub fn clone_verified_generation_from_read_default<F>(
    source: &persistence_fjall::SourceReadHandle,
    snapshot: &SourceReadSnapshot,
    source_id: &str,
    target_dir: impl AsRef<Path>,
    cancel: &AtomicBool,
    on_progress: F,
) -> Result<(SourceStore, VerifiedGenerationClone), FjallStorageError>
where
    F: FnMut(SourceCloneProgress),
{
    persistence_fjall::clone_verified_generation_from_read_with_control(
        source,
        snapshot,
        source_id,
        target_dir.as_ref(),
        DatabaseConfig::default(),
        cancel,
        on_progress,
    )
}

pub fn clone_catalog_generation_from_read_default<F>(
    source: &persistence_fjall::SourceReadHandle,
    source_id: &str,
    target_dir: impl AsRef<Path>,
    cancel: &AtomicBool,
    on_progress: F,
) -> Result<SourceStore, FjallStorageError>
where
    F: FnMut(SourceCloneProgress),
{
    persistence_fjall::clone_catalog_generation_from_read_with_control(
        source,
        source_id,
        target_dir.as_ref(),
        DatabaseConfig::default(),
        cancel,
        on_progress,
    )
}

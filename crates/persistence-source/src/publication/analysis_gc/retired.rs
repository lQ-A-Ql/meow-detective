use super::{
    deletion::QuarantinedGeneration,
    identity,
    intent::{self, PendingIntent},
};
use crate::{
    control::connections::SourceGenerationGcGuard,
    runtime::{close_source_store_at_path, SourceStoreCloseGuard},
};
use domain::DataSourceId;
use persistence_sqlite::{DbError, DbResult};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

pub(super) enum Outcome {
    Quarantined(QuarantinedGeneration),
    Finished,
    Skipped,
}

fn close(path: &Path) -> DbResult<Option<SourceStoreCloseGuard>> {
    close_source_store_at_path(path).map_err(|error| DbError::System(error.to_string()))
}

pub(super) fn stage(
    _guard: &SourceGenerationGcGuard,
    directory: &Path,
    current: &Path,
    original: &Path,
    source: &DataSourceId,
    published: &HashSet<PathBuf>,
) -> DbResult<Outcome> {
    if original == current || original.parent() != Some(directory) {
        return Err(DbError::System(
            "cleanup target is not a retired generation".into(),
        ));
    }
    if published.contains(original) || required_catalog(current, original)? {
        return Ok(Outcome::Skipped);
    }
    let Some(_original_close) = close(original)? else {
        return Ok(Outcome::Skipped);
    };
    persistence_fjall::read_source_generation_manifest_at_path(original, &source.0)
        .map_err(|error| DbError::System(error.to_string()))?;
    let intent = intent::create(directory, original, source)?;
    let quarantine = intent.quarantine(directory);
    let Some(quarantine_close) = close(&quarantine)? else {
        return Ok(Outcome::Skipped);
    };
    identity::rename(original, &quarantine)?;
    if !intent.matches(&quarantine)? {
        return Err(DbError::System(
            "quarantined cleanup directory identity changed".into(),
        ));
    }
    Ok(Outcome::Quarantined(QuarantinedGeneration::new(
        intent,
        quarantine,
        quarantine_close,
    )))
}

pub(super) fn start(
    guard: &SourceGenerationGcGuard,
    directory: &Path,
    current: &Path,
    original: &Path,
    source: &DataSourceId,
    published: &HashSet<PathBuf>,
) -> DbResult<Outcome> {
    stage(guard, directory, current, original, source, published)
}

pub(super) fn resume(
    _guard: &SourceGenerationGcGuard,
    directory: &Path,
    current: &Path,
    intent: PendingIntent,
    published: &HashSet<PathBuf>,
) -> DbResult<Outcome> {
    let original = intent.original(directory);
    let quarantine = intent.quarantine(directory);
    if published.contains(&original) || required_catalog(current, &original)? {
        return Ok(Outcome::Skipped);
    }
    if quarantine.try_exists()? {
        if quarantine == current || !intent.matches(&quarantine)? {
            return Err(DbError::System(
                "quarantined cleanup directory identity changed".into(),
            ));
        }
        let Some(close) = close(&quarantine)? else {
            return Ok(Outcome::Skipped);
        };
        if !intent.matches(&quarantine)? {
            return Err(DbError::System(
                "quarantined cleanup directory identity changed".into(),
            ));
        }
        return Ok(Outcome::Quarantined(QuarantinedGeneration::new(
            intent, quarantine, close,
        )));
    }
    if !original.try_exists()? {
        intent::finish(intent)?;
        return Ok(Outcome::Finished);
    }
    if original == current || !intent.matches(&original)? {
        return Err(DbError::System(
            "authorized cleanup directory identity changed".into(),
        ));
    }
    let Some(_original_close) = close(&original)? else {
        return Ok(Outcome::Skipped);
    };
    let Some(quarantine_close) = close(&quarantine)? else {
        return Ok(Outcome::Skipped);
    };
    identity::rename(&original, &quarantine)?;
    if !intent.matches(&quarantine)? {
        return Err(DbError::System(
            "quarantined cleanup directory identity changed".into(),
        ));
    }
    Ok(Outcome::Quarantined(QuarantinedGeneration::new(
        intent,
        quarantine,
        quarantine_close,
    )))
}

fn required_catalog(current: &Path, target: &Path) -> DbResult<bool> {
    persistence_fjall::source_generation_catalog_path(current)
        .map(|catalog| catalog.as_deref() == Some(target))
        .map_err(|error| DbError::System(error.to_string()))
}

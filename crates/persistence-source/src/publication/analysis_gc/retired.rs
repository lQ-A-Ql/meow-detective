use super::{
    identity,
    intent::{self, PendingIntent},
};
use crate::control::connections::SourceGenerationGcGuard;
use domain::DataSourceId;
use persistence_sqlite::{DbError, DbResult};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

struct ClosedTarget {
    _runtime: crate::runtime::SourceStoreCloseGuard,
    _shared: persistence_fjall::SharedSourceStoreCloseGuard,
}

pub(super) struct PreparedRemoval {
    intent: PendingIntent,
    quarantine: Option<(PathBuf, ClosedTarget)>,
}

impl PreparedRemoval {
    pub(super) fn remove(self) -> DbResult<()> {
        if let Some((quarantine, _closed)) = &self.quarantine {
            if !self.intent.matches(quarantine)? {
                return Err(DbError::System(
                    "quarantined cleanup directory identity changed".into(),
                ));
            }
            std::fs::remove_dir_all(quarantine)?;
        }
        intent::finish(self.intent)
    }
}

fn close(path: &Path) -> DbResult<Option<ClosedTarget>> {
    let Some(runtime) = crate::runtime::close_source_store_at_path(path)
        .map_err(|error| DbError::System(error.to_string()))?
    else {
        return Ok(None);
    };
    let Some(shared) = persistence_fjall::close_shared_source_stores_under(path)
        .map_err(|error| DbError::System(error.to_string()))?
    else {
        return Ok(None);
    };
    Ok(Some(ClosedTarget {
        _runtime: runtime,
        _shared: shared,
    }))
}

pub(super) fn stage(
    _guard: &SourceGenerationGcGuard,
    directory: &Path,
    current: &Path,
    original: &Path,
    source: &DataSourceId,
    published: &HashSet<PathBuf>,
) -> DbResult<Option<PendingIntent>> {
    if original == current || original.parent() != Some(directory) {
        return Err(DbError::System(
            "cleanup target is not a retired generation".into(),
        ));
    }
    if published.contains(original) || required_catalog(current, original)? {
        return Ok(None);
    }
    let Some(_closed) = close(original)? else {
        return Ok(None);
    };
    persistence_fjall::read_source_generation_manifest_at_path(original, &source.0)
        .map_err(|error| DbError::System(error.to_string()))?;
    let intent = intent::create(directory, original, source)?;
    let quarantine = intent.quarantine(directory);
    let Some(_quarantine) = close(&quarantine)? else {
        return Ok(Some(intent));
    };
    identity::rename(original, &quarantine)?;
    Ok(Some(intent))
}

pub(super) fn prepare_removal(
    _guard: &SourceGenerationGcGuard,
    directory: &Path,
    current: &Path,
    intent: PendingIntent,
    published: &HashSet<PathBuf>,
) -> DbResult<Option<PreparedRemoval>> {
    let original = intent.original(directory);
    let quarantine = intent.quarantine(directory);
    if published.contains(&original) || required_catalog(current, &original)? {
        return Ok(None);
    }
    if quarantine.try_exists()? {
        return prepare_quarantine(directory, current, intent);
    }
    if !original.try_exists()? {
        return Ok(Some(PreparedRemoval {
            intent,
            quarantine: None,
        }));
    }
    if original == current || !intent.matches(&original)? {
        return Err(DbError::System(
            "authorized cleanup directory identity changed".into(),
        ));
    }
    let Some(_closed) = close(&original)? else {
        return Ok(None);
    };
    let Some(closed_quarantine) = close(&quarantine)? else {
        return Ok(None);
    };
    identity::rename(&original, &quarantine)?;
    if !intent.matches(&quarantine)? {
        return Err(DbError::System(
            "quarantined cleanup directory identity changed".into(),
        ));
    }
    Ok(Some(PreparedRemoval {
        intent,
        quarantine: Some((quarantine, closed_quarantine)),
    }))
}

fn required_catalog(current: &Path, target: &Path) -> DbResult<bool> {
    persistence_fjall::source_generation_catalog_path(current)
        .map(|catalog| catalog.as_deref() == Some(target))
        .map_err(|error| DbError::System(error.to_string()))
}

fn prepare_quarantine(
    directory: &Path,
    current: &Path,
    intent: PendingIntent,
) -> DbResult<Option<PreparedRemoval>> {
    let quarantine = intent.quarantine(directory);
    if quarantine == current || !intent.matches(&quarantine)? {
        return Err(DbError::System(
            "quarantined cleanup directory identity changed".into(),
        ));
    }
    let Some(closed) = close(&quarantine)? else {
        return Ok(None);
    };
    if !intent.matches(&quarantine)? {
        return Err(DbError::System(
            "quarantined cleanup directory identity changed".into(),
        ));
    }
    Ok(Some(PreparedRemoval {
        intent,
        quarantine: Some((quarantine, closed)),
    }))
}

#[cfg(test)]
#[path = "../../../tests/unit/analysis_gc_ownership.rs"]
mod tests;

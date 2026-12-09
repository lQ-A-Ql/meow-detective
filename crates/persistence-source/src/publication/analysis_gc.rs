use crate::control::connections::try_begin_generation_gc;
use deletion::QuarantinedGeneration;
use domain::DataSourceId;
use persistence_sqlite::{DbError, DbResult};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

mod deletion;
mod identity;
mod intent;
mod published;
mod retired;

const MAX_DIRECTORY_ENTRIES: usize = 4_096;
const MAX_RECLAIMED_GENERATIONS: usize = 8;
const PREFIX: &str = "source.fjall.build.analysis-";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AnalysisGenerationGcOutcome {
    pub removed: usize,
    pub pending: bool,
}

pub fn reclaim_analysis_generations(
    source_directory: &Path,
) -> DbResult<Option<AnalysisGenerationGcOutcome>> {
    let Some((mut outcome, quarantined)) = quarantine_analysis_generations(source_directory)?
    else {
        return Ok(None);
    };
    for generation in quarantined {
        generation.remove()?;
        outcome.removed += 1;
    }
    Ok(Some(outcome))
}

fn quarantine_analysis_generations(
    source_directory: &Path,
) -> DbResult<Option<(AnalysisGenerationGcOutcome, Vec<QuarantinedGeneration>)>> {
    if !source_directory.exists() {
        return Ok(Some((AnalysisGenerationGcOutcome::default(), Vec::new())));
    }
    let directory = std::fs::canonicalize(source_directory)?;
    let source = source_identity(&directory)?;
    let Some(guard) = try_begin_generation_gc(&directory)? else {
        return Ok(None);
    };
    let current = guard.current_generation_root(&source)?;
    let published = published::generations(&directory, &source)?;
    let (intents, pending) = intent::pending(&directory, &source)?;
    let mut reserved = intents
        .iter()
        .map(|intent| intent.original(&directory))
        .collect::<HashSet<_>>();
    if let Some(catalog) = persistence_fjall::source_generation_catalog_path(&current)
        .map_err(|error| DbError::System(error.to_string()))?
    {
        reserved.insert(catalog);
    }
    reserved.extend(published.iter().cloned());
    let mut outcome = AnalysisGenerationGcOutcome {
        pending,
        ..Default::default()
    };
    let mut quarantined = Vec::new();
    let mut attempts = 0;
    for intent in intents {
        attempts += 1;
        match retired::resume(&guard, &directory, &current, intent, &published)? {
            retired::Outcome::Quarantined(generation) => quarantined.push(generation),
            retired::Outcome::Finished => outcome.removed += 1,
            retired::Outcome::Skipped => outcome.pending = true,
        }
    }
    if attempts == MAX_RECLAIMED_GENERATIONS {
        return Ok(Some((outcome, quarantined)));
    }
    let (candidates, more) = candidates(
        &directory,
        &current,
        &source,
        &reserved,
        MAX_RECLAIMED_GENERATIONS - attempts,
    )?;
    outcome.pending |= more;
    for path in candidates {
        match retired::start(&guard, &directory, &current, &path, &source, &published)? {
            retired::Outcome::Quarantined(generation) => quarantined.push(generation),
            retired::Outcome::Finished => outcome.removed += 1,
            retired::Outcome::Skipped => outcome.pending = true,
        }
    }
    Ok(Some((outcome, quarantined)))
}

fn candidates(
    directory: &Path,
    current: &Path,
    source: &DataSourceId,
    reserved: &HashSet<PathBuf>,
    limit: usize,
) -> DbResult<(Vec<PathBuf>, bool)> {
    let mut candidates = Vec::new();
    for (index, entry) in std::fs::read_dir(directory)?.enumerate() {
        if index == MAX_DIRECTORY_ENTRIES {
            return Err(DbError::System(
                "source generation directory exceeds reclamation scan limit".into(),
            ));
        }
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if !is_analysis_name(&name) {
            continue;
        }
        let uuid = name.strip_prefix(PREFIX).expect("validated analysis name");
        let metadata = std::fs::symlink_metadata(entry.path())?;
        if !metadata.is_dir() || identity::linked(&metadata) {
            continue;
        }
        let path = std::fs::canonicalize(entry.path())?;
        if path.parent() != Some(directory) || path == current || reserved.contains(&path) {
            continue;
        }
        let Ok(manifest) =
            persistence_fjall::read_source_generation_manifest_at_path(&path, &source.0)
        else {
            continue;
        };
        if manifest.attempt_id != name && manifest.attempt_id != format!("analysis-{uuid}") {
            continue;
        }
        candidates.push(path);
        if candidates.len() == limit {
            candidates.sort();
            return Ok((candidates, true));
        }
    }
    candidates.sort();
    Ok((candidates, false))
}

fn is_analysis_name(name: &str) -> bool {
    name.strip_prefix(PREFIX)
        .is_some_and(|value| uuid::Uuid::parse_str(value).is_ok())
}

fn source_identity(directory: &Path) -> DbResult<DataSourceId> {
    let source = DataSourceId(
        directory
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| DbError::System("source directory has no valid identity".into()))?
            .to_owned(),
    );
    crate::control::identity::validate_source_storage_id(&source)?;
    Ok(source)
}

pub fn has_pending_analysis_gc(source_directory: &Path) -> DbResult<bool> {
    if !source_directory.try_exists()? {
        return Ok(false);
    }
    let directory = std::fs::canonicalize(source_directory)?;
    let source = source_identity(&directory)?;
    if !intent::pending(&directory, &source)?.0.is_empty() {
        return Ok(true);
    }
    let case_root = directory
        .parent()
        .and_then(Path::parent)
        .ok_or_else(|| DbError::System("source directory has no case root".into()))?;
    let current = crate::control::current_source_generation_root(case_root, &source)?;
    let mut reserved = published::generations(&directory, &source)?;
    if let Some(catalog) = persistence_fjall::source_generation_catalog_path(&current)
        .map_err(|error| DbError::System(error.to_string()))?
    {
        reserved.insert(catalog);
    }
    Ok(!candidates(&directory, &current, &source, &reserved, 1)?
        .0
        .is_empty())
}

#[cfg(test)]
#[path = "../../tests/unit/analysis_gc_intent.rs"]
mod tests;

#[cfg(test)]
#[path = "../../tests/unit/analysis_gc_two_phase.rs"]
mod two_phase_tests;

use super::{read_source_generation_manifest_at_path, validate_identity, write_atomic};
use crate::{DatabaseConfig, FjallStorageError, Result, SourceStore};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

const REFERENCE_FILE: &str = "source-catalog.ref.json";

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CatalogReference {
    source_id: String,
    generation: String,
    immutable_data_digest: String,
}

pub fn source_generation_catalog_path(path: impl AsRef<Path>) -> Result<Option<PathBuf>> {
    let path = path.as_ref();
    let file = path.join(REFERENCE_FILE);
    if !file.try_exists()? {
        return Ok(None);
    }
    let reference: CatalogReference = serde_json::from_slice(&std::fs::read(file)?)
        .map_err(|error| FjallStorageError::Deserialization(error.to_string()))?;
    validate_identity(&reference.generation)?;
    validate_identity(&reference.source_id)?;
    let parent = path
        .parent()
        .ok_or_else(|| invalid("catalog reference has no parent"))?
        .canonicalize()?;
    let base = parent.join(reference.generation).canonicalize()?;
    if base.parent() != Some(parent.as_path())
        || base == path.canonicalize()?
        || base.join(REFERENCE_FILE).try_exists()?
    {
        return Err(invalid(
            "catalog reference must identify a direct sibling catalog",
        ));
    }
    let manifest = read_source_generation_manifest_at_path(&base, &reference.source_id)?;
    if manifest.immutable_data_digest != reference.immutable_data_digest {
        return Err(invalid("catalog reference content identity does not match"));
    }
    if path
        .join(super::SOURCE_GENERATION_MANIFEST_FILE)
        .try_exists()?
    {
        let own = read_source_generation_manifest_at_path(path, &reference.source_id)?;
        if own.immutable_data_digest != reference.immutable_data_digest {
            return Err(invalid(
                "generation catalog identity does not match its reference",
            ));
        }
    }
    Ok(Some(base))
}

pub(crate) fn open(path: &Path, config: DatabaseConfig) -> Result<Option<Arc<SourceStore>>> {
    source_generation_catalog_path(path)?
        .map(|base| {
            let (manifest, _) = super::read_manifest(&base)?;
            let store = crate::open_shared_source_store(base, config)?;
            super::pin_verified_immutable_catalog(
                &store,
                &manifest.source_id,
                &std::sync::atomic::AtomicBool::new(false),
            )?;
            Ok(store)
        })
        .transpose()
}

pub(super) fn write(
    target: &Path,
    base: &crate::SourceDatabase,
    source: &str,
    digest: &str,
) -> Result<()> {
    let base_path = base.path();
    let parent = target
        .parent()
        .ok_or_else(|| invalid("generation has no parent"))?
        .canonicalize()?;
    if base_path.parent() != Some(parent.as_path()) {
        return Err(invalid(
            "generation and catalog must belong to the same source directory",
        ));
    }
    let generation = base_path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| invalid("catalog generation has no name"))?;
    validate_identity(generation)?;
    let reference = CatalogReference {
        source_id: source.into(),
        generation: generation.into(),
        immutable_data_digest: digest.into(),
    };
    let bytes = serde_json::to_vec(&reference)
        .map_err(|error| FjallStorageError::Serialization(error.to_string()))?;
    std::fs::create_dir_all(target)?;
    write_atomic(&target.join(REFERENCE_FILE), &bytes)
}

fn invalid(message: &str) -> FjallStorageError {
    FjallStorageError::InvalidEnvelope(message.into())
}

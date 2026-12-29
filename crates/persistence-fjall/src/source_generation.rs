use crate::{
    errors::{FjallStorageError, Result},
    keyspaces::KeyspaceName,
    source_store::{ensure_not_cancelled, SourceStore},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
#[cfg(unix)]
use std::fs::File;
use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

pub(crate) mod catalog_reference;
mod digest;
mod immutable;
mod verified_clone;
pub use catalog_reference::source_generation_catalog_path;
use digest::immutable_data_digest;
pub use immutable::pin_verified_immutable_catalog;
pub use verified_clone::{
    clone_catalog_generation_from_read_with_control,
    clone_verified_generation_from_read_with_control, VerifiedGenerationClone,
};
#[cfg(feature = "test-fixtures")]
pub use verified_clone::{
    clone_catalog_generation_with_control, clone_verified_generation_with_control,
};

pub const SOURCE_GENERATION_MANIFEST_FILE: &str = "source-generation.manifest.json";
pub const SOURCE_GENERATION_SEAL_FILE: &str = "source-generation.seal";
const SOURCE_GENERATION_VERSION: u32 = 3;
const SOURCE_GENERATION_SEAL_FORMAT: &str = "source-generation-blake3-v1";
const SEALED_KEYSPACES: [KeyspaceName; 4] = [
    KeyspaceName::CatalogRecords,
    KeyspaceName::CatalogIndexes,
    KeyspaceName::PartitionRecords,
    KeyspaceName::PartitionIndexes,
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceGenerationManifest {
    pub version: u32,
    pub source_id: String,
    pub attempt_id: String,
    pub immutable_data_digest: String,
    pub projection_batch_digest: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceGenerationReceipt {
    pub path: PathBuf,
    pub manifest_digest: String,
    pub reused: bool,
}

pub fn seal_source_generation_with_control(
    source: &SourceStore,
    source_id: &str,
    attempt_id: &str,
    projection_batch_digest: &str,
    cancel: &AtomicBool,
    mut progress: impl FnMut(u64, u64),
) -> Result<String> {
    write_source_generation_markers(
        source,
        source_id,
        attempt_id,
        projection_batch_digest,
        cancel,
        false,
        &mut progress,
        None,
    )
}

pub fn seal_source_generation_with_catalog(
    source: &SourceStore,
    source_id: &str,
    attempt_id: &str,
    projection_batch_digest: &str,
    cancel: &AtomicBool,
    mut visit: impl FnMut(crate::FileEntryRecord) -> Result<()>,
) -> Result<String> {
    write_source_generation_markers(
        source,
        source_id,
        attempt_id,
        projection_batch_digest,
        cancel,
        false,
        &mut |_, _| {},
        Some(&mut visit),
    )
}

#[cfg(feature = "test-fixtures")]
pub fn replace_source_generation(
    source: &SourceStore,
    source_id: &str,
    attempt_id: &str,
    projection_batch_digest: &str,
) -> Result<String> {
    replace_source_generation_with_control(
        source,
        source_id,
        attempt_id,
        projection_batch_digest,
        &AtomicBool::new(false),
        |_, _| {},
    )
}

pub fn replace_source_generation_with_control(
    source: &SourceStore,
    source_id: &str,
    attempt_id: &str,
    projection_batch_digest: &str,
    cancel: &AtomicBool,
    mut progress: impl FnMut(u64, u64),
) -> Result<String> {
    write_source_generation_markers(
        source,
        source_id,
        attempt_id,
        projection_batch_digest,
        cancel,
        true,
        &mut progress,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
fn write_source_generation_markers(
    source: &SourceStore,
    source_id: &str,
    attempt_id: &str,
    projection_batch_digest: &str,
    cancel: &AtomicBool,
    replace: bool,
    progress: &mut impl FnMut(u64, u64),
    catalog: Option<&mut digest::CatalogVisitor<'_>>,
) -> Result<String> {
    ensure_not_cancelled(cancel)?;
    validate_identity(source_id)?;
    validate_identity(attempt_id)?;
    validate_digest(projection_batch_digest)?;
    let epoch = source.database().immutable_epoch();
    source.database().seal_immutable(epoch, || {
        let path = source.database().path();
        // A visitor still needs the catalog records. Otherwise use only a
        // digest pinned to this live database's current immutable epoch.
        let cached = if catalog.is_none() {
            source
                .database()
                .inner
                .verified_catalog
                .lock()
                .map_err(|_| FjallStorageError::LockPoisoned)?
                .as_ref()
                .filter(|(bound, _)| *bound == epoch)
                .map(|(_, digest)| digest.clone())
        } else {
            None
        };
        let immutable_data_digest = match cached {
            Some(digest) => {
                progress(0, 0);
                ensure_not_cancelled(cancel)?;
                digest
            }
            None => digest::digest_with_catalog(source.database(), cancel, progress, catalog)?,
        };
        let manifest = SourceGenerationManifest {
            version: SOURCE_GENERATION_VERSION,
            source_id: source_id.to_owned(),
            attempt_id: attempt_id.to_owned(),
            immutable_data_digest,
            projection_batch_digest: projection_batch_digest.to_owned(),
        };
        ensure_not_cancelled(cancel)?;
        if path.join(SOURCE_GENERATION_MANIFEST_FILE).try_exists()?
            || path.join(SOURCE_GENERATION_SEAL_FILE).try_exists()?
        {
            let (prior, digest) = read_manifest(path)?;
            if prior.immutable_data_digest != manifest.immutable_data_digest {
                return Err(FjallStorageError::ManifestDigestMismatch {
                    expected: prior.immutable_data_digest,
                    actual: manifest.immutable_data_digest,
                });
            }
            if prior == manifest {
                return Ok(digest);
            }
            if !replace
                || prior.source_id != manifest.source_id
                || prior.version != manifest.version
            {
                return Err(FjallStorageError::PublicationConflict(path.to_owned()));
            }
        }
        let result = write_manifest(source, &manifest, cancel)?;
        let mut verified = source
            .database()
            .inner
            .verified_catalog
            .lock()
            .map_err(|_| FjallStorageError::LockPoisoned)?;
        *verified = Some((epoch, manifest.immutable_data_digest));
        Ok(result)
    })
}

fn write_manifest(
    source: &SourceStore,
    manifest: &SourceGenerationManifest,
    cancel: &AtomicBool,
) -> Result<String> {
    source.database().ensure_regular_write()?;
    let path = source.database().path();
    let manifest_path = path.join(SOURCE_GENERATION_MANIFEST_FILE);
    let seal_path = path.join(SOURCE_GENERATION_SEAL_FILE);
    let bytes = serde_json::to_vec(&manifest)
        .map_err(|error| FjallStorageError::Serialization(error.to_string()))?;
    let digest = digest_hex(&bytes);
    ensure_not_cancelled(cancel)?;
    write_atomic(&manifest_path, &bytes)?;
    write_atomic(
        &seal_path,
        format!("{SOURCE_GENERATION_SEAL_FORMAT}\n{digest}\n").as_bytes(),
    )?;
    sync_directory(path)?;
    Ok(digest)
}

pub fn verify_source_generation_with_control(
    source: &SourceStore,
    expected_source_id: &str,
    cancel: &AtomicBool,
    mut progress: impl FnMut(u64, u64),
) -> Result<SourceGenerationManifest> {
    source.database().ensure_regular_write()?;
    ensure_not_cancelled(cancel)?;
    validate_identity(expected_source_id)?;
    let path = source.database().path();
    let (manifest, _) = read_manifest(path)?;
    if manifest.version != SOURCE_GENERATION_VERSION
        || manifest.source_id != expected_source_id
        || !valid_identity(&manifest.attempt_id)
    {
        return Err(FjallStorageError::InvalidEnvelope(
            "source generation manifest identity is invalid".to_owned(),
        ));
    }
    validate_digest(&manifest.projection_batch_digest)?;
    let actual = immutable_data_digest(source, cancel, &mut progress)?;
    if actual != manifest.immutable_data_digest {
        return Err(FjallStorageError::ManifestDigestMismatch {
            expected: manifest.immutable_data_digest,
            actual,
        });
    }
    Ok(manifest)
}

pub fn read_source_generation_manifest(
    source: &SourceStore,
    expected_source_id: &str,
) -> Result<SourceGenerationManifest> {
    read_source_generation_manifest_at_path(source.database().path(), expected_source_id)
}

pub fn read_source_generation_manifest_at_path(
    path: impl AsRef<Path>,
    expected_source_id: &str,
) -> Result<SourceGenerationManifest> {
    validate_identity(expected_source_id)?;
    let (manifest, _) = read_manifest(path.as_ref())?;
    if manifest.version != SOURCE_GENERATION_VERSION
        || manifest.source_id != expected_source_id
        || !valid_identity(&manifest.attempt_id)
    {
        return Err(FjallStorageError::InvalidEnvelope(
            "source generation manifest identity is invalid".to_owned(),
        ));
    }
    validate_digest(&manifest.projection_batch_digest)?;
    Ok(manifest)
}

pub fn publish_source_generation(
    build_path: impl AsRef<Path>,
    published_path: impl AsRef<Path>,
) -> Result<SourceGenerationReceipt> {
    let build_path = build_path.as_ref();
    let published_path = published_path.as_ref();
    if !build_path.is_dir() || build_path.parent() != published_path.parent() {
        return Err(FjallStorageError::InvalidBuildPath(
            build_path.display().to_string(),
        ));
    }
    let (_, digest) = read_manifest(build_path)?;
    if published_path.exists() {
        let (_, existing_digest) = read_manifest(published_path)?;
        if existing_digest != digest {
            return Err(FjallStorageError::PublicationConflict(
                published_path.to_path_buf(),
            ));
        }
        return Ok(SourceGenerationReceipt {
            path: published_path.to_path_buf(),
            manifest_digest: digest,
            reused: true,
        });
    }
    match rename_directory(build_path, published_path) {
        Ok(()) => {
            sync_directory(published_path.parent().unwrap_or_else(|| Path::new(".")))?;
            Ok(SourceGenerationReceipt {
                path: published_path.to_path_buf(),
                manifest_digest: digest,
                reused: false,
            })
        }
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            let (_, existing_digest) = read_manifest(published_path)?;
            if existing_digest != digest {
                return Err(FjallStorageError::PublicationConflict(
                    published_path.to_path_buf(),
                ));
            }
            Ok(SourceGenerationReceipt {
                path: published_path.to_path_buf(),
                manifest_digest: digest,
                reused: true,
            })
        }
        Err(error) => Err(FjallStorageError::Io(error)),
    }
}

fn rename_directory(source: &Path, target: &Path) -> io::Result<()> {
    const ATTEMPTS: usize = 40;
    for attempt in 0..ATTEMPTS {
        match fs::rename(source, target) {
            Ok(()) => return Ok(()),
            Err(error)
                if cfg!(windows)
                    && attempt + 1 < ATTEMPTS
                    && matches!(error.kind(), io::ErrorKind::PermissionDenied) =>
            {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(error) => return Err(error),
        }
    }
    unreachable!("bounded directory rename loop always returns")
}

pub fn source_generation_manifest_digest(path: impl AsRef<Path>) -> Result<String> {
    read_manifest(path.as_ref()).map(|(_, digest)| digest)
}

fn read_manifest(path: &Path) -> Result<(SourceGenerationManifest, String)> {
    let manifest_path = path.join(SOURCE_GENERATION_MANIFEST_FILE);
    let bytes = fs::read(&manifest_path).map_err(|error| marker_error(error, path, false))?;
    let manifest: SourceGenerationManifest = serde_json::from_slice(&bytes)
        .map_err(|error| FjallStorageError::Deserialization(error.to_string()))?;
    let digest = digest_hex(&bytes);
    let seal = fs::read_to_string(path.join(SOURCE_GENERATION_SEAL_FILE))
        .map_err(|error| marker_error(error, path, true))?;
    let mut lines = seal.lines();
    if lines.next() != Some(SOURCE_GENERATION_SEAL_FORMAT)
        || manifest.version != SOURCE_GENERATION_VERSION
    {
        return Err(FjallStorageError::MissingSeal(path.to_path_buf()));
    }
    let expected = lines
        .next()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| FjallStorageError::MissingSeal(path.to_path_buf()))?;
    if expected != digest {
        return Err(FjallStorageError::ManifestDigestMismatch {
            expected: expected.to_owned(),
            actual: digest,
        });
    }
    Ok((manifest, expected.to_owned()))
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let file_name = path
        .file_name()
        .ok_or_else(|| FjallStorageError::InvalidBuildPath(path.display().to_string()))?;
    let temporary_path = path.with_file_name(format!(".{}.tmp", file_name.to_string_lossy()));
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&temporary_path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&temporary_path, path)?;
    Ok(())
}

fn marker_error(error: io::Error, path: &Path, seal: bool) -> FjallStorageError {
    if error.kind() == io::ErrorKind::NotFound {
        if seal {
            FjallStorageError::MissingSeal(path.to_path_buf())
        } else {
            FjallStorageError::MissingManifest(path.to_path_buf())
        }
    } else {
        FjallStorageError::Io(error)
    }
}

fn digest_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn validate_identity(value: &str) -> Result<()> {
    if valid_identity(value) {
        Ok(())
    } else {
        Err(FjallStorageError::InvalidBuildPath(value.to_owned()))
    }
}

fn valid_identity(value: &str) -> bool {
    !value.is_empty() && value != "." && value != ".." && !value.contains(['/', '\\', ':', '\0'])
}

fn validate_digest(value: &str) -> Result<()> {
    if value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        Ok(())
    } else {
        Err(FjallStorageError::InvalidEnvelope(
            "source generation digest is invalid".to_owned(),
        ))
    }
}

fn sync_directory(path: &Path) -> Result<()> {
    #[cfg(unix)]
    File::open(path)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

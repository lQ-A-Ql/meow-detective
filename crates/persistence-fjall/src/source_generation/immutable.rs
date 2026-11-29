use super::{
    digest::immutable_data_digest, read_source_generation_manifest, SourceGenerationManifest,
};
use crate::{FjallStorageError, Result, SourceStore};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

pub fn pin_verified_immutable_catalog(
    source: &SourceStore,
    source_id: &str,
    cancel: &AtomicBool,
) -> Result<SourceGenerationManifest> {
    crate::source_store::ensure_not_cancelled(cancel)?;
    let manifest = read_source_generation_manifest(source, source_id)?;
    let base = source.database().inner.catalog.as_deref().unwrap_or(source);
    let database = &base.database().inner;
    let _guard = database
        .lifecycle
        .write()
        .map_err(|_| FjallStorageError::LockPoisoned)?;
    base.database().ensure_regular_write()?;
    let mut verified = database
        .verified_catalog
        .lock()
        .map_err(|_| FjallStorageError::LockPoisoned)?;
    let epoch = base.database().immutable_epoch();
    let digest = if let Some((_, digest)) = verified.as_ref().filter(|(bound, _)| *bound == epoch) {
        digest.clone()
    } else {
        let digest = immutable_data_digest(base, cancel, &mut |_, _| {})?;
        if digest != manifest.immutable_data_digest {
            return Err(FjallStorageError::ManifestDigestMismatch {
                expected: manifest.immutable_data_digest,
                actual: digest,
            });
        }
        *verified = Some((epoch, digest.clone()));
        digest
    };
    if digest != manifest.immutable_data_digest {
        return Err(FjallStorageError::ManifestDigestMismatch {
            expected: manifest.immutable_data_digest,
            actual: digest,
        });
    }
    database.immutable_sealed.store(true, Ordering::Release);
    crate::source_store::ensure_not_cancelled(cancel)?;
    Ok(manifest)
}

pub(super) fn catalog_owner(source: &SourceStore) -> Arc<SourceStore> {
    source
        .database()
        .inner
        .catalog
        .clone()
        .unwrap_or_else(|| Arc::new(source.clone()))
}

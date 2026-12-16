use super::SourceGenerationManifest;
use crate::{FjallStorageError, Result, SourceStore};
use std::sync::atomic::{AtomicBool, Ordering};

pub fn pin_verified_immutable_catalog(
    source: &SourceStore,
    source_id: &str,
    cancel: &AtomicBool,
) -> Result<SourceGenerationManifest> {
    pin_verified_database_catalog(source.database(), source_id, cancel)
}

impl crate::SourceReadHandle {
    pub fn pin_verified_immutable_catalog(
        &self,
        source_id: &str,
        cancel: &AtomicBool,
    ) -> Result<SourceGenerationManifest> {
        pin_verified_database_catalog(self.database(), source_id, cancel)
    }
}

pub(super) fn pin_verified_database_catalog(
    source: &crate::SourceDatabase,
    source_id: &str,
    cancel: &AtomicBool,
) -> Result<SourceGenerationManifest> {
    crate::source_store::ensure_not_cancelled(cancel)?;
    let manifest = super::read_source_generation_manifest_at_path(source.path(), source_id)?;
    let base = catalog_owner(source);
    let database = &base.inner;
    let _guard = database
        .lifecycle
        .write()
        .map_err(|_| FjallStorageError::LockPoisoned)?;
    base.ensure_regular_write()?;
    let mut verified = database
        .verified_catalog
        .lock()
        .map_err(|_| FjallStorageError::LockPoisoned)?;
    let epoch = base.immutable_epoch();
    let digest = if let Some((_, digest)) = verified.as_ref().filter(|(bound, _)| *bound == epoch) {
        digest.clone()
    } else {
        let digest = super::digest::immutable_database_digest(&base, cancel, &mut |_, _| {})?;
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

pub(super) fn catalog_owner(source: &crate::SourceDatabase) -> crate::SourceDatabase {
    source
        .inner
        .catalog
        .as_ref()
        .map(|store| store.database().clone())
        .unwrap_or_else(|| source.clone())
}

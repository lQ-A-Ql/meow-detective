use super::{
    immutable::catalog_owner, validate_identity, write_manifest, SourceGenerationManifest,
    SEALED_KEYSPACES, SOURCE_GENERATION_MANIFEST_FILE, SOURCE_GENERATION_SEAL_FILE,
};
use crate::{
    source_store::{ensure_not_cancelled, read_bounded_page},
    DatabaseConfig, FjallStorageError, Result, SourceCloneProgress, SourceReadSnapshot,
    SourceStore, SourceWriteSession, WriteAction, WriteSessionConfig,
};
use std::{
    path::Path,
    sync::{atomic::AtomicBool, Arc, Weak},
};

pub struct VerifiedGenerationClone {
    target: Weak<crate::database::DatabaseState>,
    immutable_epoch: u64,
    manifest: SourceGenerationManifest,
}

impl VerifiedGenerationClone {
    pub(crate) fn validate_unpublished_target(
        &self,
        store: &SourceStore,
        source_id: &str,
    ) -> Result<()> {
        if self.manifest.source_id != source_id {
            return Err(FjallStorageError::InvalidEnvelope(
                "verified clone belongs to another source".into(),
            ));
        }
        if !Weak::ptr_eq(&self.target, &Arc::downgrade(&store.database().inner)) {
            return Err(FjallStorageError::InvalidEnvelope(
                "verified clone belongs to another target".into(),
            ));
        }
        if store
            .database()
            .path()
            .join(SOURCE_GENERATION_MANIFEST_FILE)
            .exists()
            || store
                .database()
                .path()
                .join(SOURCE_GENERATION_SEAL_FILE)
                .exists()
        {
            return Err(FjallStorageError::PublicationConflict(
                store.database().path().to_owned(),
            ));
        }
        Ok(())
    }

    pub fn seal(self, store: &SourceStore, attempt: &str, cancel: &AtomicBool) -> Result<String> {
        ensure_not_cancelled(cancel)?;
        validate_identity(attempt)?;
        if !Weak::ptr_eq(&self.target, &Arc::downgrade(&store.database().inner)) {
            return Err(FjallStorageError::InvalidEnvelope(
                "verified clone belongs to another target".into(),
            ));
        }
        if store
            .database()
            .path()
            .join(SOURCE_GENERATION_MANIFEST_FILE)
            .exists()
            || store
                .database()
                .path()
                .join(SOURCE_GENERATION_SEAL_FILE)
                .exists()
        {
            return Err(FjallStorageError::PublicationConflict(
                store.database().path().to_owned(),
            ));
        }
        let manifest = SourceGenerationManifest {
            attempt_id: attempt.to_owned(),
            ..self.manifest
        };
        store.database().seal_immutable(self.immutable_epoch, || {
            ensure_not_cancelled(cancel)?;
            write_manifest(store, &manifest, cancel)
        })
    }
}

#[cfg(feature = "test-fixtures")]
pub fn clone_verified_generation_with_control(
    source: &SourceStore,
    snapshot: &SourceReadSnapshot,
    expected_source: &str,
    path: impl AsRef<Path>,
    config: DatabaseConfig,
    cancel: &AtomicBool,
    progress: impl FnMut(SourceCloneProgress),
) -> Result<(SourceStore, VerifiedGenerationClone)> {
    clone_verified_generation_from_read_with_control(
        &source.database().read_handle(),
        snapshot,
        expected_source,
        path,
        config,
        cancel,
        progress,
    )
}

/// Creates a new writable generation while retaining query-only access to its input.
pub fn clone_verified_generation_from_read_with_control(
    source: &crate::SourceReadHandle,
    snapshot: &SourceReadSnapshot,
    expected_source: &str,
    path: impl AsRef<Path>,
    config: DatabaseConfig,
    cancel: &AtomicBool,
    progress: impl FnMut(SourceCloneProgress),
) -> Result<(SourceStore, VerifiedGenerationClone)> {
    ensure_not_cancelled(cancel)?;
    let source = source.database();
    let manifest =
        super::immutable::pin_verified_database_catalog(source, expected_source, cancel)?;
    snapshot.require_database(source)?;
    let base = catalog_owner(source);
    let path = path.as_ref();
    if path.exists() && std::fs::read_dir(path)?.next().is_some() {
        return Err(FjallStorageError::PublicationConflict(path.to_owned()));
    }
    crate::source_store::register_existing(&base)?;
    super::catalog_reference::write(
        path,
        &base,
        expected_source,
        &manifest.immutable_data_digest,
    )?;
    let target = (*crate::open_shared_source_store(path, config)?).clone();
    copy_keyspaces(source, snapshot, &target, false, cancel, progress)?;
    let verified = VerifiedGenerationClone {
        target: Arc::downgrade(&target.database().inner),
        immutable_epoch: target.database().immutable_epoch(),
        manifest,
    };
    Ok((target, verified))
}

/// Copies a verified catalog and its current mutable records into an unsealed
/// generation. The caller must seal the completed catalog before publishing it.
#[cfg(feature = "test-fixtures")]
pub fn clone_catalog_generation_with_control(
    source: &SourceStore,
    expected_source: &str,
    path: impl AsRef<Path>,
    config: DatabaseConfig,
    cancel: &AtomicBool,
    progress: impl FnMut(SourceCloneProgress),
) -> Result<SourceStore> {
    clone_catalog_generation_from_read_with_control(
        &source.database().read_handle(),
        expected_source,
        path,
        config,
        cancel,
        progress,
    )
}

/// Copies a verified catalog into a new writable, unsealed generation.
pub fn clone_catalog_generation_from_read_with_control(
    source: &crate::SourceReadHandle,
    expected_source: &str,
    path: impl AsRef<Path>,
    config: DatabaseConfig,
    cancel: &AtomicBool,
    progress: impl FnMut(SourceCloneProgress),
) -> Result<SourceStore> {
    source.pin_verified_immutable_catalog(expected_source, cancel)?;
    let snapshot = source.read_snapshot();
    let path = path.as_ref();
    if path.exists() && std::fs::read_dir(path)?.next().is_some() {
        return Err(FjallStorageError::PublicationConflict(path.to_owned()));
    }
    let target = SourceStore::open(path, config)?;
    copy_keyspaces(
        source.database(),
        &snapshot,
        &target,
        true,
        cancel,
        progress,
    )?;
    Ok(target)
}

fn copy_keyspaces(
    source: &crate::SourceDatabase,
    snapshot: &SourceReadSnapshot,
    target: &SourceStore,
    include_catalog: bool,
    cancel: &AtomicBool,
    mut progress: impl FnMut(SourceCloneProgress),
) -> Result<()> {
    let session = target
        .database()
        .begin_write_session(WriteSessionConfig::default())?;
    let mut remaining = source
        .keyspace_names()
        .filter(|name| include_catalog || !SEALED_KEYSPACES.contains(name))
        .collect::<Vec<_>>();
    remaining.sort_unstable_by_key(|name| name.as_str());
    let spaces = remaining;
    let mut state = SourceCloneProgress {
        keyspace: None,
        completed_keyspaces: 0,
        total_keyspaces: spaces.len(),
        records_copied: 0,
        bytes_copied: 0,
        durable: false,
        native_writes: None,
    };
    progress(state);
    for space in spaces {
        state.keyspace = Some(space);
        copy_space(snapshot, &session, cancel, &mut state, &mut progress)?;
        state.completed_keyspaces += 1;
        progress(state);
    }
    ensure_not_cancelled(cancel)?;
    state.native_writes = Some(session.finish()?);
    state.keyspace = None;
    state.durable = true;
    progress(state);
    Ok(())
}

fn copy_space(
    snapshot: &SourceReadSnapshot,
    session: &SourceWriteSession,
    cancel: &AtomicBool,
    state: &mut SourceCloneProgress,
    progress: &mut impl FnMut(SourceCloneProgress),
) -> Result<()> {
    let space = state.keyspace.expect("copy keyspace is selected");
    let mut cursor = None;
    session.run(
        cancel,
        || {
            ensure_not_cancelled(cancel)?;
            let (page, bytes) = read_bounded_page(snapshot, space, cursor.as_deref(), cancel)?;
            if page.is_empty() {
                return Ok(None);
            }
            let count = page.len() as u64;
            cursor = page.last().map(|entry| entry.key.clone());
            state.records_copied = state
                .records_copied
                .checked_add(count)
                .ok_or_else(overflow)?;
            state.bytes_copied = state.bytes_copied.checked_add(bytes).ok_or_else(overflow)?;
            progress(*state);
            Ok(Some(page))
        },
        |entry| {
            use std::hash::{Hash, Hasher};
            let mut hash = std::collections::hash_map::DefaultHasher::new();
            entry.key.hash(&mut hash);
            hash.finish()
        },
        |_, entries| {
            Ok(entries
                .into_iter()
                .map(|entry| WriteAction::Put {
                    keyspace: space,
                    key: entry.key,
                    value: entry.value,
                })
                .collect())
        },
    )
}

fn overflow() -> FjallStorageError {
    FjallStorageError::InvalidEnvelope("verified clone progress overflowed".into())
}

impl SourceStore {
    pub fn catalog_update_sequence(&self) -> Result<u64> {
        self.database().catalog_update_sequence()
    }

    pub fn catalog_update_fence(
        &self,
        expected_sequence: u64,
    ) -> Result<std::sync::RwLockWriteGuard<'_, ()>> {
        self.database().catalog_update_fence(expected_sequence)
    }
}

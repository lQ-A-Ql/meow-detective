//! Read-only artifact object access without artifact write or removal methods.
use super::storage::{CaseStorageHandle, ReadOnly, ReadWrite, SourceStorageHandle};
use artifact_storage::{ArtifactStorageError, ArtifactStore, ObjectAddress};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy)]
pub struct ReadOnlyArtifactStore<'a> {
    pub(super) store: &'a ArtifactStore,
}

impl ReadOnlyArtifactStore<'_> {
    pub fn read(&self, address: &ObjectAddress) -> Result<Vec<u8>, ArtifactStorageError> {
        self.store.read(address)
    }

    pub fn read_object(&self, address: &ObjectAddress) -> Result<Vec<u8>, ArtifactStorageError> {
        self.store.read_object(address)
    }

    pub fn get(&self, address: &ObjectAddress) -> Result<Vec<u8>, ArtifactStorageError> {
        self.store.get(address)
    }

    pub fn verify(&self, address: &ObjectAddress) -> Result<u64, ArtifactStorageError> {
        self.store.verify(address)
    }

    pub fn case_root(&self) -> &Path {
        self.store.case_root()
    }

    pub fn objects_root(&self) -> &Path {
        self.store.objects_root()
    }

    pub fn object_path(&self, address: &ObjectAddress) -> PathBuf {
        self.store.object_path(address)
    }
}

impl CaseStorageHandle<ReadOnly> {
    pub fn artifacts(&self) -> super::ReadOnlyArtifactStore<'_> {
        super::ReadOnlyArtifactStore {
            store: self.artifact_store(),
        }
    }
}
impl CaseStorageHandle<ReadWrite> {
    pub fn artifacts(&self) -> &ArtifactStore {
        self.artifact_store()
    }
}
impl SourceStorageHandle<ReadOnly> {
    pub fn artifacts(&self) -> super::ReadOnlyArtifactStore<'_> {
        super::ReadOnlyArtifactStore {
            store: self.artifact_store(),
        }
    }
}
impl SourceStorageHandle<ReadWrite> {
    pub fn artifacts(&self) -> &ArtifactStore {
        self.artifact_store()
    }
}

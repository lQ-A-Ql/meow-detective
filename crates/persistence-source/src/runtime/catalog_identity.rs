use persistence_fjall::FjallStorageError;

use super::{ReadOnlySourceStorageHandle, ReadOnlyStorageRuntime, StorageRuntimeError};

impl ReadOnlySourceStorageHandle {
    pub fn catalog_handle(&self, source: &str) -> Result<Self, StorageRuntimeError> {
        let active = self.generation_manifest(source)?;
        let Some(root) = persistence_fjall::source_generation_catalog_path(self.source_root())?
        else {
            return Ok(self.clone());
        };
        let catalog = ReadOnlyStorageRuntime::open(root)?.source();
        let original = catalog.generation_manifest(source)?;
        if active.immutable_data_digest != original.immutable_data_digest
            || active.projection_batch_digest != original.projection_batch_digest
        {
            return Err(FjallStorageError::InvalidEnvelope(
                "analysis generation does not reference its published catalog".into(),
            )
            .into());
        }
        Ok(catalog)
    }
}

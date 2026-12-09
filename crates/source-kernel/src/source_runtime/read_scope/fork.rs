use super::SourceReadScope;
use crate::source_runtime::SourceInvalidated;
use std::{io, path::Path, sync::Arc};

impl SourceReadScope {
    /// Retains source identity and revocation while giving a worker its own SQLite readers.
    pub fn fork(&self) -> io::Result<Self> {
        self.validate_full()?;
        let mut worker = {
            let database = self
                .0
                .database
                .lock()
                .map_err(|_| io::Error::other("source scope lock poisoned"))?;
            let root = database
                .connection
                .path()
                .and_then(|path| Path::new(path).parent())
                .ok_or_else(|| io::Error::other("source scope has no registered case path"))?;
            let worker = if self.0.physical_content {
                Self::acquire_physical(root, &self.0.source)?
            } else if self.0.published_generation {
                let generation = self
                    .0
                    .generation
                    .as_ref()
                    .ok_or_else(|| io::Error::other("published generation is missing"))?;
                Self::acquire_published_generation(
                    root,
                    &self.0.source,
                    &self.0.dependencies,
                    &generation.binding,
                    &self.0.manifest_identity,
                )?
            } else {
                Self::acquire(root, &self.0.source)?
            };
            let other = worker
                .0
                .database
                .lock()
                .map_err(|_| io::Error::other("worker scope lock poisoned"))?;
            if other.snapshot != database.snapshot
                || worker.0.manifest_identity != self.0.manifest_identity
            {
                return Err(io::Error::other(SourceInvalidated));
            }
            drop(other);
            worker
        };
        let owned = Arc::get_mut(&mut worker.0)
            .ok_or_else(|| io::Error::other("worker scope was shared during creation"))?;
        owned.physical = self.0.physical.clone();
        owned.fingerprint = self.0.fingerprint.clone();
        worker.validate_full()?;
        self.validate_full()?;
        Ok(worker)
    }
}

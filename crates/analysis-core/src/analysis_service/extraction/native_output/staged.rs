use std::{path::PathBuf, sync::RwLockWriteGuard};

use persistence_source::store::{SourceBuildLayout, SourceStore};

use super::{metadata::MetadataPublication, AnalysisServiceError};

pub struct StagedGeneration {
    store: SourceStore,
    pending: PendingGeneration,
}

pub(super) struct PendingGeneration {
    pub(super) name: String,
    pub(super) path: PathBuf,
    parent_generation: String,
    metadata: MetadataPublication,
    committed: bool,
}

#[must_use = "Keep the publication guard until the control transaction commits"]
pub struct GenerationPublicationGuard<'a> {
    _fence: RwLockWriteGuard<'a, ()>,
}

impl StagedGeneration {
    pub(super) fn new(pending: PendingGeneration, store: SourceStore) -> Self {
        Self { store, pending }
    }

    pub fn name(&self) -> &str {
        &self.pending.name
    }

    pub fn source_store(&self) -> &SourceStore {
        &self.store
    }

    pub fn commit(&mut self) {
        self.pending.committed = true;
    }

    pub fn bind(
        &self,
        connection: &mut persistence_source::SourceWriteTx<'_>,
    ) -> Result<GenerationPublicationGuard<'_>, AnalysisServiceError> {
        let guard = GenerationPublicationGuard {
            _fence: self.pending.metadata.fence()?,
        };
        persistence_source::control::generation::bind_generation_if_current(
            connection,
            &self.pending.parent_generation,
            self.name(),
        )?;
        persistence_source::publication::case_projection::request_in_transaction(
            connection,
            self.name(),
        )?;
        Ok(guard)
    }
}

impl PendingGeneration {
    pub(super) fn create(
        layout: &SourceBuildLayout,
        metadata: MetadataPublication,
    ) -> Result<Self, AnalysisServiceError> {
        let path = layout.build_path();
        let parent = path.parent().ok_or_else(|| {
            AnalysisServiceError::Other("analysis build directory has no parent".into())
        })?;
        std::fs::create_dir_all(parent)?;
        std::fs::create_dir(&path)?;
        Ok(Self {
            name: format!("source.fjall.build.{}", layout.attempt_id()),
            parent_generation: metadata.generation_name()?.to_owned(),
            metadata,
            path,
            committed: false,
        })
    }
}

impl Drop for PendingGeneration {
    fn drop(&mut self) {
        if !self.committed {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }
}

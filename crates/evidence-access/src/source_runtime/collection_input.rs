use std::{
    io,
    path::Path,
    sync::{atomic::AtomicBool, Arc},
};

use evidence_core::{EvidenceReader, SharedReaderFactory};
use serde::Serialize;

use super::content::{ContentError, ContentVerifiedReader, SourceContent};

mod factory;
mod mapped;
mod serialization;
pub use factory::MappedReads;
use factory::READ_RANGE_BYTES;
pub use mapped::{MappedCollectionInput, NativeCollectionMapping};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum CollectionInput {
    PhysicalManifest(SourceContent),
    MappedVersion(Box<MappedCollectionInput>),
}

impl From<SourceContent> for CollectionInput {
    fn from(content: SourceContent) -> Self {
        Self::PhysicalManifest(content)
    }
}

impl CollectionInput {
    pub fn source_path(&self) -> &str {
        match self {
            Self::PhysicalManifest(content) => &content.source_path,
            Self::MappedVersion(input) => &input.source_path,
        }
    }

    pub fn source_kind(&self) -> &domain::DataSourceKind {
        match self {
            Self::PhysicalManifest(content) => &content.source_kind,
            Self::MappedVersion(input) => &input.source_kind,
        }
    }

    pub fn logical_size(&self) -> u64 {
        match self {
            Self::PhysicalManifest(content) => content.logical_size,
            Self::MappedVersion(input) => input.logical_size,
        }
    }

    pub fn physical_manifest(&self) -> Result<&SourceContent, ContentError> {
        match self {
            Self::PhysicalManifest(content) => Ok(content),
            Self::MappedVersion(_) => Err(ContentError::InvalidIdentity),
        }
    }

    pub fn logical_sha256(&self) -> Option<&str> {
        match self {
            Self::PhysicalManifest(content) => Some(&content.logical_sha256),
            Self::MappedVersion(_) => None,
        }
    }

    pub fn validate(&self) -> Result<(), ContentError> {
        match self {
            Self::PhysicalManifest(content) => content.validate(),
            Self::MappedVersion(input) => input.validate(),
        }
    }

    pub fn validate_revision(
        &self,
        connection: &rusqlite::Connection,
        source: &domain::structure::SourceRevisionRef,
    ) -> Result<(), ContentError> {
        match self {
            Self::PhysicalManifest(content) => {
                use persistence_sqlite::repositories::{
                    datasource_repo::DataSourceRepo, source_revision_repo::SourceRevisionRepo,
                };
                content.validate()?;
                let repo = SourceRevisionRepo::new(connection);
                repo.require_current(source).map_err(database_error)?;
                let (_, revision) = repo
                    .current(&source.case_id, &source.source_id)
                    .map_err(database_error)?;
                let id = domain::DataSourceId(source.source_id.clone());
                let sources = DataSourceRepo::new(connection);
                if sources.case_id(&id).map_err(database_error)?.0 != source.case_id
                    || sources.source_kind(&id).map_err(database_error)? != content.source_kind
                    || Path::new(&sources.source_path(&id).map_err(database_error)?)
                        .canonicalize()?
                        != Path::new(&content.source_path)
                    || revision.logical_size != content.logical_size
                    || revision.logical_sha256.as_deref() != Some(content.logical_sha256.as_str())
                    || revision.logical_sha256_status
                        != domain::structure::DigestVerification::Verified
                {
                    return Err(ContentError::Changed);
                }
                Ok(())
            }
            Self::MappedVersion(input) => {
                if input.capture.source != *source {
                    return Err(ContentError::Changed);
                }
                input.validate_stored(connection, input.case_root()?)
            }
        }
    }

    pub fn identity_sha256(&self) -> Result<String, ContentError> {
        self.validate()?;
        match self {
            Self::PhysicalManifest(content) => {
                super::content::physical_manifest_sha256(content).map_err(ContentError::from)
            }
            Self::MappedVersion(_) => {
                domain::structure::canonical_identity_digest("collection-input-v2", self)
                    .map_err(|error| ContentError::Io(io::Error::other(error)))
            }
        }
    }

    pub(crate) fn open_verified(
        &self,
        cancel: &AtomicBool,
        scope: Option<Arc<dyn evidence_core::reader::ReaderAllocationScope>>,
    ) -> Result<Box<dyn EvidenceReader>, ContentError> {
        self.validate()?;
        match self {
            Self::PhysicalManifest(content) => {
                let factory = super::open_factory_with_cancel(
                    Path::new(&content.source_path),
                    &content.source_kind,
                    cancel,
                )?;
                if let Some(scope) = scope {
                    factory.bind_reader_scope(scope);
                }
                Ok(Box::new(ContentVerifiedReader::new(
                    factory.try_open_reader_with_cancel(cancel)?,
                    Arc::new(content.clone()),
                )?))
            }
            Self::MappedVersion(input) => input.open_verified(cancel, scope),
        }
    }

    pub(crate) fn verify_factory_with_workers(
        &self,
        factory: &SharedReaderFactory,
        cancel: &AtomicBool,
        workers: usize,
    ) -> Result<(), ContentError> {
        match self {
            Self::PhysicalManifest(content) => {
                content.verify_factory_with_workers(factory, cancel, workers)
            }
            Self::MappedVersion(_) => {
                let content = super::content::capture_from_factory_with_workers(
                    Path::new(self.source_path()),
                    self.source_kind(),
                    factory,
                    cancel,
                    workers,
                )?;
                content.validate()
            }
        }
    }

    pub fn verify(&self, cancel: &AtomicBool) -> Result<(), ContentError> {
        match self {
            Self::PhysicalManifest(content) => content.verify(cancel),
            Self::MappedVersion(input) => {
                let factory = input.factory(cancel)?;
                self.verify_factory_with_workers(&factory, cancel, super::content::worker_limit()?)
            }
        }
    }
}

fn database_error(error: persistence_sqlite::DbError) -> ContentError {
    ContentError::Io(io::Error::other(error))
}

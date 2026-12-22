use std::{
    io,
    path::Path,
    sync::{atomic::AtomicBool, Arc},
};

use evidence_core::EvidenceReader;
use serde::Serialize;

use super::content::{ContentError, SnapshotReader, SourceContent};

mod factory;
mod mapped;
mod serialization;
pub use factory::MappedReads;
pub(crate) use factory::{MappedFactory, READ_RANGE_BYTES};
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

    pub fn validate(&self) -> Result<(), ContentError> {
        match self {
            Self::PhysicalManifest(content) => content.validate(),
            Self::MappedVersion(input) => input.validate(),
        }
    }

    pub(crate) fn validated_physical_snapshot(
        &self,
    ) -> Result<Option<&super::snapshot::SourceSnapshot>, ContentError> {
        match self {
            Self::PhysicalManifest(content) => {
                content.validate()?;
                content.snapshot.validate()?;
                Ok(Some(&content.snapshot))
            }
            Self::MappedVersion(_) => Ok(None),
        }
    }

    pub fn validate_revision(
        &self,
        connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
        source: &domain::structure::SourceRevisionRef,
    ) -> Result<(), ContentError> {
        match self {
            Self::PhysicalManifest(content) => {
                use persistence_sqlite::repositories::DataSourceRepo;
                use persistence_sqlite::repositories::SourceRevisionRepo;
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
                    || revision.metadata_identity.as_deref()
                        != Some(content.metadata_identity().as_str())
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
        self.open_member(cancel, scope, false)
    }

    pub(crate) fn open_lvm_member(
        &self,
        cancel: &AtomicBool,
        scope: Option<Arc<dyn evidence_core::reader::ReaderAllocationScope>>,
    ) -> Result<Box<dyn EvidenceReader>, ContentError> {
        self.open_member(cancel, scope, true)
    }

    fn open_member(
        &self,
        cancel: &AtomicBool,
        scope: Option<Arc<dyn evidence_core::reader::ReaderAllocationScope>>,
        lvm: bool,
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
                Ok(Box::new(SnapshotReader::open(
                    factory.try_open_reader_with_cancel(cancel)?,
                    Arc::new(content.clone()),
                    lvm,
                )?))
            }
            Self::MappedVersion(input) => input.open_verified(cancel, scope),
        }
    }
}

fn database_error(error: persistence_sqlite::DbError) -> ContentError {
    ContentError::Io(io::Error::other(error))
}

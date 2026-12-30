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
mod virtual_disk;
mod windows;
pub use factory::MappedReads;
pub(crate) use factory::{MappedFactory, READ_RANGE_BYTES};
pub use mapped::{MappedCollectionInput, NativeCollectionMapping};
pub(crate) use virtual_disk::VirtualDisk;
pub(crate) use windows::WindowFactory;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum CollectionInput {
    PhysicalManifest(SourceContent),
    MappedVersion(Box<MappedCollectionInput>),
    Virtual(Box<VirtualDisk>),
    Window {
        input: Box<CollectionInput>,
        windows: Vec<domain::structure::ByteRange>,
    },
}

impl From<SourceContent> for CollectionInput {
    fn from(content: SourceContent) -> Self {
        Self::PhysicalManifest(content)
    }
}

impl CollectionInput {
    pub fn registered_locator(
        connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
        source: &domain::DataSourceId,
    ) -> persistence_sqlite::DbResult<std::path::PathBuf> {
        let registry = persistence_sqlite::repositories::DataSourceRepo::new(connection);
        let path = match registry.source_kind(source)? {
            domain::DataSourceKind::CephRbd | domain::DataSourceKind::NestedRange => {
                let root = connection
                    .case_root()?
                    .ok_or(persistence_sqlite::DbError::SourceRevisionChanged)?;
                persistence_source::control::source_db_path(&root, source)
            }
            _ => registry.source_path(source)?.into(),
        };
        Ok(path.canonicalize()?)
    }

    pub fn permits(&self, range: domain::structure::ByteRange) -> bool {
        if range.end() > self.logical_size() {
            return false;
        }
        let windows = self.windows();
        if windows.is_empty() {
            return true;
        }
        let mut cursor = range.start();
        for window in &windows[windows.partition_point(|w| w.end() <= cursor)..] {
            if window.start() > cursor {
                return false;
            }
            if window.end() >= range.end() {
                return true;
            }
            cursor = window.end();
        }
        false
    }

    pub(crate) fn source_snapshot(&self) -> io::Result<super::snapshot::SourceSnapshot> {
        if let Self::Virtual(view) = self.base() {
            view.backing.validate()?;
            return Ok(view.backing.clone());
        }
        super::snapshot::SourceSnapshot::capture_images(&[
            crate::datasource_service::LvmDiscoverySource::new(
                self.source_path(),
                self.source_kind().clone(),
            ),
        ])
    }

    pub fn base(&self) -> &Self {
        match self {
            Self::Window { input, .. } => input,
            _ => self,
        }
    }

    pub fn windows(&self) -> &[domain::structure::ByteRange] {
        match self {
            Self::Window { windows, .. } => windows,
            _ => &[],
        }
    }

    pub fn source_path(&self) -> &str {
        match self {
            Self::PhysicalManifest(content) => &content.source_path,
            Self::MappedVersion(input) => &input.source_path,
            Self::Virtual(view) => &view.locator,
            Self::Window { input, .. } => input.source_path(),
        }
    }

    pub fn source_kind(&self) -> &domain::DataSourceKind {
        match self {
            Self::PhysicalManifest(content) => &content.source_kind,
            Self::MappedVersion(input) => &input.source_kind,
            Self::Virtual(view) => &view.kind,
            Self::Window { input, .. } => input.source_kind(),
        }
    }

    pub fn logical_size(&self) -> u64 {
        match self {
            Self::PhysicalManifest(content) => content.logical_size,
            Self::MappedVersion(input) => input.logical_size,
            Self::Virtual(view) => view.size,
            Self::Window { input, .. } => input.logical_size(),
        }
    }

    pub fn physical_manifest(&self) -> Result<&SourceContent, ContentError> {
        match self {
            Self::PhysicalManifest(content) => Ok(content),
            _ => Err(ContentError::InvalidIdentity),
        }
    }

    pub fn validate(&self) -> Result<(), ContentError> {
        match self {
            Self::PhysicalManifest(content) => content.validate(),
            Self::MappedVersion(input) => input.validate(),
            Self::Virtual(view) => view.validate(),
            Self::Window { input, windows } => {
                if matches!(**input, Self::Window { .. })
                    || windows.is_empty()
                    || windows.len() > 4096
                    || windows
                        .iter()
                        .any(|r| r.is_empty() || r.end() > input.logical_size())
                    || windows
                        .windows(2)
                        .any(|pair| pair[0].end() > pair[1].start())
                {
                    return Err(ContentError::InvalidIdentity);
                }
                input.validate()
            }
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
            Self::Window { input, .. } => input.validated_physical_snapshot(),
            _ => Ok(None),
        }
    }

    pub fn validate_revision(
        &self,
        connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
        source: &domain::structure::SourceRevisionRef,
    ) -> Result<(), ContentError> {
        match self {
            Self::Virtual(view) => view.validate_revision(connection, source),
            Self::Window { input, .. } => {
                self.validate()?;
                input.validate_revision(connection, source)
            }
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

    pub fn identity_blake3(&self) -> Result<String, ContentError> {
        self.validate()?;
        match self {
            Self::PhysicalManifest(content) => {
                super::content::physical_manifest_blake3(content).map_err(ContentError::from)
            }
            _ => domain::structure::canonical_blake3("collection-input-v2", self)
                .map_err(|error| ContentError::Io(io::Error::other(error))),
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
                let scope = factory.reader_scope();
                Ok(Box::new(SnapshotReader::open(
                    Arc::new(content.clone()),
                    cancel,
                    scope.as_deref(),
                    || factory.try_open_reader_with_cancel(cancel),
                )?))
            }
            Self::MappedVersion(input) => input.open_verified(cancel, scope),
            Self::Virtual(view) => view.open(cancel).map_err(ContentError::from),
            Self::Window { input, windows } => Ok(windows::restrict(
                input.open_verified(cancel, scope)?,
                windows.clone().into(),
            )),
        }
    }
}

fn database_error(error: persistence_sqlite::DbError) -> ContentError {
    ContentError::Io(io::Error::other(error))
}

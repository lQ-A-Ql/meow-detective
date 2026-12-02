use std::{
    io,
    path::Path,
    sync::{atomic::AtomicBool, Arc},
};

use domain::structure::{SourceCaptureRef, SourceRevisionRef, StorageObjectVersion};
use evidence_core::{EvidenceReader, SharedReaderFactory};
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo, source_revision_repo::SourceRevisionRepo,
    storage_object_repo::StorageObjectRepo,
};
use serde::{Deserialize, Serialize};

use super::super::content::ContentError;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "plan", rename_all = "snake_case")]
pub enum NativeCollectionMapping {
    Md(Box<crate::mdraid::MdRaidArrayPlan>),
    Lvm(Box<crate::lvm::LvmVolumePlan>),
}

impl NativeCollectionMapping {
    fn load(path: &Path, kind: &domain::DataSourceKind) -> Result<Self, ContentError> {
        match kind {
            domain::DataSourceKind::MdRaid => crate::mdraid::read_mdraid_descriptor(path)
                .map(Box::new)
                .map(Self::Md)
                .map_err(content_error),
            domain::DataSourceKind::LvmLogicalVolume => crate::lvm::read_lvm_descriptor(path)
                .map(Box::new)
                .map(Self::Lvm)
                .map_err(content_error),
            _ => Err(ContentError::InvalidIdentity),
        }
    }

    fn fingerprint(&self) -> Result<String, ContentError> {
        match self {
            Self::Md(plan) => crate::mdraid::mdraid_array_fingerprint(plan).map_err(content_error),
            Self::Lvm(plan) => crate::lvm::lvm_volume_fingerprint(plan).map_err(content_error),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
enum MappedIdentityKind {
    #[serde(rename = "mapped_version_v1")]
    MappedVersionV1,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MappedCollectionInput {
    identity_kind: MappedIdentityKind,
    pub source_path: String,
    pub source_kind: domain::DataSourceKind,
    pub logical_size: u64,
    pub capture: SourceCaptureRef,
    pub version: StorageObjectVersion,
    pub dependency_revisions: Vec<SourceRevisionRef>,
    pub mapping: NativeCollectionMapping,
}

impl MappedCollectionInput {
    pub fn registered(
        connection: &rusqlite::Connection,
        root: &Path,
        capture: &SourceCaptureRef,
    ) -> Result<Self, ContentError> {
        let repo = DataSourceRepo::new(connection);
        let id = domain::DataSourceId(capture.source.source_id.clone());
        let source_kind = repo.source_kind(&id).map_err(content_error)?;
        let source_path = Path::new(&repo.source_path(&id).map_err(content_error)?)
            .canonicalize()?
            .to_string_lossy()
            .into_owned();
        let (_, revision) = SourceRevisionRepo::new(connection)
            .current(&capture.source.case_id, &capture.source.source_id)
            .map_err(content_error)?;
        let version = StorageObjectRepo::new(connection)
            .version_for_source(&capture.source.case_id, &capture.source.source_id)
            .map_err(content_error)?
            .ok_or(ContentError::InvalidIdentity)?;
        let mapping = NativeCollectionMapping::load(Path::new(&source_path), &source_kind)?;
        let dependency_revisions = SourceRevisionRepo::new(connection)
            .dependency_revisions(&capture.source)
            .map_err(content_error)?;
        let input = Self {
            identity_kind: MappedIdentityKind::MappedVersionV1,
            source_path,
            source_kind,
            logical_size: revision.logical_size,
            capture: capture.clone(),
            version,
            dependency_revisions,
            mapping,
        };
        input.validate_stored(connection, root)?;
        Ok(input)
    }

    pub fn validate(&self) -> Result<(), ContentError> {
        self.capture.validate().map_err(content_error)?;
        self.version.validate().map_err(content_error)?;
        let kind = match &self.mapping {
            NativeCollectionMapping::Md(_) => domain::DataSourceKind::MdRaid,
            NativeCollectionMapping::Lvm(plan) if plan.logical_size == self.logical_size => {
                domain::DataSourceKind::LvmLogicalVolume
            }
            NativeCollectionMapping::Lvm(_) => return Err(ContentError::InvalidIdentity),
        };
        if self.source_kind != kind
            || self.version.derived_source_id != self.capture.source.source_id
            || self.mapping.fingerprint()? != self.version.mapping_sha256
            || !self.dependency_revisions.contains(&self.capture.source)
            || self
                .version
                .parent_source_revisions
                .iter()
                .any(|parent| !self.dependency_revisions.contains(parent))
        {
            return Err(ContentError::InvalidIdentity);
        }
        Ok(())
    }

    pub fn validate_stored(
        &self,
        connection: &rusqlite::Connection,
        root: &Path,
    ) -> Result<(), ContentError> {
        self.validate()?;
        let revisions = SourceRevisionRepo::new(connection);
        revisions
            .require_current(&self.capture.source)
            .map_err(content_error)?;
        let (_, actual) = revisions
            .current(&self.capture.source.case_id, &self.capture.source.source_id)
            .map_err(content_error)?;
        let id = domain::DataSourceId(self.capture.source.source_id.clone());
        let sources = DataSourceRepo::new(connection);
        let version = StorageObjectRepo::new(connection)
            .version_for_source(&self.capture.source.case_id, &self.capture.source.source_id)
            .map_err(content_error)?;
        let dependencies = revisions
            .dependency_revisions(&self.capture.source)
            .map_err(content_error)?;
        if sources.case_id(&id).map_err(content_error)?.0 != self.capture.source.case_id
            || sources.source_kind(&id).map_err(content_error)? != self.source_kind
            || Path::new(&sources.source_path(&id).map_err(content_error)?).canonicalize()?
                != Path::new(&self.source_path)
            || actual.acquisition_id != self.capture.acquisition_id
            || actual.logical_size != self.logical_size
            || actual.metadata_identity.as_deref() != Some(self.version.id.0.as_str())
            || version.as_ref() != Some(&self.version)
            || dependencies != self.dependency_revisions
            || NativeCollectionMapping::load(Path::new(&self.source_path), &self.source_kind)?
                != self.mapping
        {
            return Err(ContentError::Changed);
        }
        match &self.mapping {
            NativeCollectionMapping::Md(_) => {
                crate::mdraid::persisted_inputs::validate(&id, Path::new(&self.source_path))
                    .map_err(content_error)?
            }
            NativeCollectionMapping::Lvm(_) => {
                crate::lvm::persisted_inputs::validate(&id, Path::new(&self.source_path))
                    .map_err(content_error)?
            }
        }
        crate::structure_access::acquire_registered_scope(connection, root, &self.capture.source)
            .map_err(content_error)?
            .validate()?;
        Ok(())
    }

    pub(super) fn case_root(&self) -> Result<&Path, ContentError> {
        let path = Path::new(&self.source_path);
        let directory = path.parent().ok_or(ContentError::InvalidIdentity)?;
        let derived = directory.parent().ok_or(ContentError::InvalidIdentity)?;
        let expected = match self.source_kind {
            domain::DataSourceKind::MdRaid => "mdraid",
            domain::DataSourceKind::LvmLogicalVolume => "lvm",
            _ => return Err(ContentError::InvalidIdentity),
        };
        if directory.file_name().and_then(|name| name.to_str()) != Some(expected)
            || derived.file_name().and_then(|name| name.to_str()) != Some("derived")
        {
            return Err(ContentError::InvalidIdentity);
        }
        derived.parent().ok_or(ContentError::InvalidIdentity)
    }

    pub(crate) fn factory(&self, cancel: &AtomicBool) -> Result<SharedReaderFactory, ContentError> {
        Ok(self.factory_with_reads(cancel)?.0)
    }

    pub(crate) fn factory_with_reads(
        &self,
        cancel: &AtomicBool,
    ) -> Result<
        (
            SharedReaderFactory,
            Arc<super::MappedReads>,
            Arc<source_kernel::resource_budget::ResourcePermit>,
        ),
        ContentError,
    > {
        let bytes = serde_json::to_vec(self).map_err(content_error)?.len() as u64;
        let bytes = bytes
            .checked_mul(2)
            .and_then(|bytes| bytes.checked_add(4096 + super::READ_RANGE_BYTES))
            .ok_or(ContentError::InvalidIdentity)?;
        let identity = Arc::new(
            source_kernel::resource_budget::global_pool()
                .acquire(
                    source_kernel::resource_budget::Resources {
                        bytes,
                        metadata: bytes,
                        ..Default::default()
                    },
                    Some(cancel),
                )
                .map_err(|error| ContentError::Io(error.into_io()))?,
        );
        let root = self.case_root()?;
        let connection = persistence_sqlite::open_existing_case_read_only(&root.join("app.db"))
            .map_err(content_error)?;
        self.validate_stored(&connection, root)?;
        let scope = crate::structure_access::acquire_registered_scope(
            &connection,
            root,
            &self.capture.source,
        )
        .map_err(content_error)?;
        let inner = super::super::open_factory_with_cancel(
            Path::new(&self.source_path),
            &self.source_kind,
            cancel,
        )?;
        let (factory, reads) = super::factory::MappedFactory::wrap(inner, scope, identity.clone());
        Ok((factory, reads, identity))
    }

    pub(crate) fn open_verified(
        &self,
        cancel: &AtomicBool,
        allocation: Option<Arc<dyn evidence_core::reader::ReaderAllocationScope>>,
    ) -> Result<Box<dyn EvidenceReader>, ContentError> {
        let root = self.case_root()?;
        let connection = persistence_sqlite::open_existing_case_read_only(&root.join("app.db"))
            .map_err(content_error)?;
        self.validate_stored(&connection, root)?;
        let scope = crate::structure_access::acquire_registered_scope(
            &connection,
            root,
            &self.capture.source,
        )
        .map_err(content_error)?;
        let factory = super::super::open_factory_with_cancel(
            Path::new(&self.source_path),
            &self.source_kind,
            cancel,
        )?;
        if let Some(allocation) = allocation {
            factory.bind_reader_scope(allocation);
        }
        Ok(scope.wrap(factory.try_open_reader_with_cancel(cancel)?)?)
    }
}

fn content_error(error: impl std::error::Error + Send + Sync + 'static) -> ContentError {
    ContentError::Io(io::Error::other(error))
}

use std::{io, path::Path, sync::atomic::AtomicBool};

use domain::{
    structure::{SourceCaptureRef, SourceRevisionRef},
    CaseId, DataSourceId, DataSourceKind,
};
use evidence_core::{EvidenceReader, EvidenceReaderFactory};
use persistence_sqlite::{
    repositories::{DataSourceRepo, SourceRevisionRepo},
    CaseReadAccess, CaseReadSession,
};
use serde::{Deserialize, Serialize};

use super::super::{content::physical_backing_paths, media, snapshot::SourceSnapshot};
use super::ContentError;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VirtualDisk {
    pub locator: String,
    pub kind: DataSourceKind,
    pub capture: SourceCaptureRef,
    pub size: u64,
    pub dependencies: Vec<SourceRevisionRef>,
    pub backing: SourceSnapshot,
}

impl VirtualDisk {
    pub(crate) fn registered(
        connection: &(impl CaseReadAccess + ?Sized),
        root: &Path,
        capture: &SourceCaptureRef,
    ) -> Result<Self, ContentError> {
        let id = DataSourceId(capture.source.source_id.clone());
        let revisions = SourceRevisionRepo::new(connection);
        let (source, content) = revisions
            .current(&capture.source.case_id, &id.0)
            .map_err(db)?;
        if source != capture.source || content.acquisition_id != capture.acquisition_id {
            return Err(ContentError::Changed);
        }
        let dependencies = revisions.dependency_revisions(&source).map_err(db)?;
        let paths = physical_backing_paths(connection, root, &source).map_err(db)?;
        let locator = persistence_source::control::source_db_path(root, &id).canonicalize()?;
        let view = Self {
            locator: locator.to_string_lossy().into_owned(),
            kind: DataSourceRepo::new(connection)
                .source_kind(&id)
                .map_err(db)?,
            capture: capture.clone(),
            size: content.logical_size,
            dependencies,
            backing: SourceSnapshot::capture(&paths)?,
        };
        view.validate()?;
        Ok(view)
    }

    pub(super) fn validate(&self) -> Result<(), ContentError> {
        if !matches!(
            self.kind,
            DataSourceKind::CephRbd | DataSourceKind::NestedRange
        ) || self.size == 0
            || !self.dependencies.contains(&self.capture.source)
        {
            return Err(ContentError::InvalidIdentity);
        }
        self.capture
            .validate()
            .map_err(|_| ContentError::InvalidIdentity)
    }

    fn root(&self) -> io::Result<&Path> {
        Path::new(&self.locator)
            .ancestors()
            .nth(3)
            .ok_or_else(|| io::Error::other(ContentError::InvalidIdentity))
    }

    pub(crate) fn validate_revision(
        &self,
        connection: &(impl CaseReadAccess + ?Sized),
        source: &SourceRevisionRef,
    ) -> Result<(), ContentError> {
        let root = connection
            .case_root()
            .map_err(db)?
            .ok_or(ContentError::InvalidIdentity)?;
        if *source != self.capture.source
            || Self::registered(connection, &root, &self.capture)? != *self
        {
            return Err(ContentError::Changed);
        }
        Ok(())
    }

    pub(crate) fn open(&self, cancel: &AtomicBool) -> io::Result<Box<dyn EvidenceReader>> {
        evidence_core::reader::check_read_control(cancel, None)?;
        let root = self.root()?;
        let connection = CaseReadSession::open(&root.join("app.db")).map_err(io::Error::other)?;
        let source = &self.capture.source;
        self.validate_revision(&connection, source)
            .map_err(io::Error::other)?;
        let case = CaseId(source.case_id.clone());
        let record = DataSourceRepo::new(&connection)
            .find_by_id(&case, &DataSourceId(source.source_id.clone()))
            .map_err(io::Error::other)?
            .ok_or_else(|| io::Error::other(ContentError::Changed))?;
        let scope = media::catalog_scope(&connection, root, source).map_err(io::Error::other)?;
        let reader = media::open_for_scope(&connection, root, &case, &record, &scope)
            .map_err(io::Error::other)?;
        if reader.info().size != self.size {
            return Err(io::Error::other(ContentError::Changed));
        }
        Ok(reader)
    }
}

fn db(error: persistence_sqlite::DbError) -> ContentError {
    ContentError::Io(io::Error::other(error))
}

impl EvidenceReaderFactory for VirtualDisk {
    fn open_reader(&self) -> io::Result<Box<dyn EvidenceReader>> {
        self.open(&AtomicBool::new(false))
    }

    fn try_open_reader_with_cancel(
        &self,
        cancel: &AtomicBool,
    ) -> io::Result<Box<dyn EvidenceReader>> {
        self.open(cancel)
    }

    fn logical_size(&self) -> u64 {
        self.size
    }

    fn preferred_read_granularity(&self) -> usize {
        512
    }

    fn capabilities(&self) -> evidence_core::ReaderCapabilities {
        evidence_core::ReaderCapabilities::default()
    }

    fn validate_snapshot(&self) -> io::Result<()> {
        self.backing.validate()
    }
}

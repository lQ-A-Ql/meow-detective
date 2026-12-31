//! Bind Ceph providers to an active case and an immutable source revision.

use std::{io, ops::Deref, path::Path};

use ceph_reconstruction::ceph_reconstruction::{
    self as ceph, CephFsFileReadRequest, CephFsSourceResult, DerivedRbdReaderError,
    PreparedCephFsFileReader, RbdReadScope, RevisionGuard, SourceBoundEvidenceOpener,
};
use domain::{structure::SourceRevisionRef, CaseId, DataSourceId};
use evidence_core::{reader::NativeReadLog, EvidenceReader};
use persistence_sqlite::{repositories::SourceRevisionRepo, CaseReadAccess};
use source_kernel::source_runtime::{object_version_for_revision, SourceReadScope};

pub type DerivedRbdRuntime = ceph::DerivedRbdRuntime<CaseScope>;

#[derive(Clone)]
pub struct CaseScope(SourceReadScope);

impl Deref for CaseScope {
    type Target = SourceReadScope;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl RevisionGuard for CaseScope {
    fn source(&self) -> &SourceRevisionRef {
        self.0.source()
    }

    fn validate(&self) -> io::Result<()> {
        self.0.validate_cached()
    }
}

impl RbdReadScope for CaseScope {
    fn image_opener(&self) -> Box<dyn SourceBoundEvidenceOpener + Send> {
        Box::new(CaseImages(self.source().case_id.clone()))
    }

    fn fork(&self) -> io::Result<Self> {
        self.0.fork().map(Self)
    }

    fn dependencies(&self) -> &[SourceRevisionRef] {
        self.0.dependencies()
    }

    fn wrap(&self, reader: Box<dyn EvidenceReader>) -> io::Result<Box<dyn EvidenceReader>> {
        self.0.wrap(reader)
    }
}

struct CaseImages(String);

impl SourceBoundEvidenceOpener for CaseImages {
    fn open(
        &self,
        path: &Path,
        kind: &domain::DataSourceKind,
    ) -> Result<Box<dyn EvidenceReader>, ceph::BoundEvidenceOpenError> {
        if *kind != domain::DataSourceKind::E01 {
            return ceph::FilesystemEvidenceOpener.open(path, kind);
        }
        image_access::e01_reader_cache::open_e01_reader_cached(path, &self.0)
            .map(|reader| Box::new(reader) as Box<dyn EvidenceReader>)
            .map_err(|error| ceph::BoundEvidenceOpenError { kind: error.kind() })
    }
}

fn acquire(
    conn: &(impl CaseReadAccess + ?Sized),
    root: &Path,
    case: &CaseId,
    source: &DataSourceId,
) -> persistence_sqlite::DbResult<SourceReadScope> {
    let (reference, _) = SourceRevisionRepo::new(conn).current(&case.0, &source.0)?;
    Ok(SourceReadScope::acquire(root, &reference)?)
}

pub fn build_derived_rbd_runtime(
    conn: &(impl CaseReadAccess + ?Sized),
    root: &Path,
    case: &CaseId,
    source: &DataSourceId,
) -> Result<DerivedRbdRuntime, DerivedRbdReaderError> {
    let scope = acquire(conn, root, case, source)?;
    build_derived_rbd_runtime_bound(conn, root, scope, None)
}

pub fn build_derived_rbd_runtime_bound(
    conn: &(impl CaseReadAccess + ?Sized),
    root: &Path,
    scope: SourceReadScope,
    observations: Option<NativeReadLog>,
) -> Result<DerivedRbdRuntime, DerivedRbdReaderError> {
    let case = CaseId(scope.source().case_id.clone());
    let version = object_version_for_revision(conn, scope.source())?.ok_or_else(|| {
        DerivedRbdReaderError::Provider("RBD public object version is missing".into())
    })?;
    ceph::build_rbd_runtime(
        conn,
        root,
        CaseScope(scope),
        &version.mapping_digest,
        |id| {
            source_kernel::source_db::open_reconstruction_source_by_id(conn, root, &case, id)
                .map(|source| source.connection)
                .map_err(|err| DerivedRbdReaderError::ParentSourceRoute(Box::new(err)))
        },
        observations,
    )
}

pub(crate) fn open_cephfs_file_reader(
    conn: &(impl CaseReadAccess + ?Sized),
    root: &Path,
    case: &CaseId,
    source: &DataSourceId,
    request: &CephFsFileReadRequest,
) -> CephFsSourceResult<PreparedCephFsFileReader> {
    let scope = acquire(conn, root, case, source)?;
    ceph::open_cephfs_file_reader(conn, root, case, source, request, CaseScope(scope))
}

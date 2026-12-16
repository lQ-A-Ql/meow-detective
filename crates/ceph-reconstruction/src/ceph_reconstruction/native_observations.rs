use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use domain::{
    structure::{ByteRange, NativeObjectReadState, NativeReadObservation, SourceRevisionRef},
    DataSourceId, DataSourceKind,
};
use evidence_core::{reader::NativeReadLog, EvidenceReader};
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::CaseReadAccess;

use super::{
    source_bound_lvm::CaseScopedFilesystemEvidenceOpener, BoundEvidenceOpenError,
    SourceBoundEvidenceOpener,
};

#[derive(Clone)]
pub(super) struct CephReadObservations {
    pub log: NativeReadLog,
    pub sources: BTreeMap<PathBuf, SourceRevisionRef>,
    pub policy_sha256: String,
    pub pool: i64,
}

impl CephReadObservations {
    pub fn new(
        connection: &(impl CaseReadAccess + ?Sized),
        inputs: &[SourceRevisionRef],
        log: NativeReadLog,
        policy_sha256: String,
        pool: i64,
    ) -> Result<Self, super::DerivedRbdReaderError> {
        let repo = DataSourceRepo::new(connection);
        let mut sources = BTreeMap::new();
        for input in inputs {
            if !matches!(
                repo.source_kind(&DataSourceId(input.source_id.clone()))?,
                DataSourceKind::Raw | DataSourceKind::E01 | DataSourceKind::LocalDisk
            ) {
                continue;
            }
            let path = PathBuf::from(repo.source_path(&DataSourceId(input.source_id.clone()))?)
                .canonicalize()
                .map_err(|error| super::DerivedRbdReaderError::Open(error.to_string()))?;
            sources.insert(path, input.clone());
        }
        Ok(Self {
            log,
            sources,
            policy_sha256,
            pool,
        })
    }

    pub fn object(
        &self,
        request: &super::RbdObjectReadRequest,
        state: NativeObjectReadState,
        object_versions: Vec<String>,
    ) -> std::io::Result<()> {
        self.log.record(NativeReadObservation::RbdObject {
            native_identity: format!("rbd:{}:head:{}", self.pool, request.object_identity),
            range: ByteRange::new(request.object_offset, request.length as u64)
                .map_err(std::io::Error::other)?,
            state,
            sources: self.sources.values().cloned().collect(),
            policy_sha256: self.policy_sha256.clone(),
            object_versions,
        })
    }
}

pub(super) struct ObservedEvidenceOpener<'a> {
    pub base: CaseScopedFilesystemEvidenceOpener<'a>,
    pub observations: &'a CephReadObservations,
    pub inventory_id: &'a str,
}

impl SourceBoundEvidenceOpener for ObservedEvidenceOpener<'_> {
    fn open(
        &self,
        path: &Path,
        kind: &DataSourceKind,
    ) -> Result<Box<dyn EvidenceReader>, BoundEvidenceOpenError> {
        let canonical = path
            .canonicalize()
            .map_err(|error| BoundEvidenceOpenError { kind: error.kind() })?;
        let source = self
            .observations
            .sources
            .get(&canonical)
            .ok_or(BoundEvidenceOpenError {
                kind: std::io::ErrorKind::InvalidData,
            })?;
        let reader = self.base.open(path, kind)?;
        Ok(self.observations.log.wrap(
            reader,
            source.clone(),
            format!("ceph-osd:{}", self.inventory_id),
        ))
    }
}

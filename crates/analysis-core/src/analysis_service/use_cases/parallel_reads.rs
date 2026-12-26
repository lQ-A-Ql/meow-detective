use super::runtime::AnalysisSourceReadRuntime;
use crate::analysis_service::{
    candidates::EvidenceCandidate,
    extraction::{AnalysisExtractionExecution, CandidateSource},
    AnalysisServiceError,
};
use domain::{DataSourceId, DataSourceKind};
use evidence_access::file_service::{FileServiceError, RangeContentReader, SourceReadSession};
use evidence_access::storage_pools::LvmPlanError;
use persistence_sqlite::repositories::DataSourceRepo;
use source_kernel::resources::ResourcePermit;
use source_kernel::resources::Resources;
use source_kernel::resources::MIB;
use source_kernel::source_runtime::SourceReadScope;
use std::{
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::Instant,
};

#[derive(Default)]
struct Metrics {
    opens: AtomicU64,
    session_opens: AtomicU64,
    open_micros: AtomicU64,
    active: AtomicU64,
    peak: AtomicU64,
    opening: AtomicU64,
    peak_opening: AtomicU64,
}

#[derive(Clone)]
pub(super) struct ParallelArtifactReads {
    root: PathBuf,
    runtime: AnalysisSourceReadRuntime,
    publication: source_kernel::source_runtime::SourcePublicationLease,
    extraction_pool: source_kernel::resources::ResourcePool,
    scope: SourceReadScope,
    cancel: Arc<AtomicBool>,
    metrics: Arc<Metrics>,
    independent: bool,
    prepared_lvm: Option<Arc<evidence_access::storage_pools::PreparedLvmFilesystem>>,
    prepared_rbd: Option<Arc<ceph_reconstruction::ceph_reconstruction::DerivedRbdRuntime>>,
    sessions: Arc<Mutex<Vec<SourceReadSession>>>,
}

impl ParallelArtifactReads {
    pub(super) fn new(
        conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
        root: &Path,
        runtime: &AnalysisSourceReadRuntime,
        publication: source_kernel::source_runtime::SourcePublicationLease,
        cancel: Arc<AtomicBool>,
        scope: SourceReadScope,
    ) -> Result<Self, AnalysisServiceError> {
        scope.validate_cached()?;
        let source = DataSourceId(scope.source().source_id.clone());
        let sources = DataSourceRepo::new(conn);
        let kind = sources.source_kind(&source)?;
        let prepared_lvm = (kind == DataSourceKind::LvmLogicalVolume)
            .then(|| -> Result<_, AnalysisServiceError> {
                let path = sources.source_path(&source)?;
                evidence_access::storage_pools::PreparedLvmFilesystem::open(
                    Path::new(&path),
                    &cancel,
                )
                .map(Arc::new)
                .map_err(prepared_lvm_error)
            })
            .transpose()?;
        let prepared_rbd = (kind == DataSourceKind::CephRbd)
            .then(|| {
                ceph_reconstruction::ceph_reconstruction::build_derived_rbd_runtime_bound(
                    conn,
                    root,
                    scope.clone(),
                )
                .map(Arc::new)
                .map_err(derived_rbd_error)
            })
            .transpose()?;
        if let Some(runtime) = &prepared_rbd {
            if source_kernel::source_runtime::binding_for_scope(runtime.read_scope())
                != source_kernel::source_runtime::binding_for_scope(&scope)
            {
                return Err(AnalysisServiceError::InvalidInput(
                    "prepared RBD runtime does not match the bound analysis scope".into(),
                ));
            }
        }
        let extraction_pool = publication.resource_pool();
        Ok(Self {
            root: root.into(),
            runtime: runtime.clone(),
            publication,
            extraction_pool,
            scope,
            cancel,
            metrics: Arc::default(),
            independent: kind != DataSourceKind::LocalDisk,
            prepared_lvm,
            prepared_rbd,
            sessions: Arc::default(),
        })
    }

    pub(super) fn with_extraction_pool(
        mut self,
        pool: source_kernel::resources::ResourcePool,
    ) -> Self {
        self.extraction_pool = pool;
        self
    }

    pub(super) fn read_serial(
        &self,
        candidate: &EvidenceCandidate,
        limit: usize,
    ) -> Result<CandidateSource, FileServiceError> {
        self.scope.validate_cached()?;
        self.publication.validate_epoch()?;
        let pool = self.publication.resource_pool();
        let _routing = pool.enter();
        let mut session = self.take_session()?;
        let xfs_scratch = evidence_access::file_service::XfsScratchAllowance::try_acquire_from(
            &self.extraction_pool,
            evidence_access::file_service::DEFAULT_XFS_SCRATCH_BYTES,
        )
        .ok();
        let result = session.with_context(|context| {
            context.set_xfs_scratch(xfs_scratch);
            let result = super::candidate_reader::read(context, candidate, limit);
            drop(context.take_xfs_scratch());
            result
        });
        self.sessions
            .lock()
            .map_err(|_| FileServiceError::other("source read session lock poisoned"))?
            .push(session);
        result
    }

    pub(super) fn flush_derived_filesystem_locators(
        &self,
        source_writer: &(impl persistence_source::SourceWriteAccess + ?Sized),
    ) -> Result<(), FileServiceError> {
        let mut sessions = self
            .sessions
            .lock()
            .map_err(|_| FileServiceError::other("source read session lock poisoned"))?;
        for session in sessions.iter_mut() {
            session
                .with_context(|context| context.flush_derived_filesystem_locators(source_writer))?;
        }
        Ok(())
    }

    pub(super) fn deferred(
        &self,
        candidate: &EvidenceCandidate,
        limit: usize,
    ) -> Option<CandidateSource> {
        if !self.independent
            || evidence_access::bolt_reader_service::is_containerd_metadata_path(
                &crate::analysis_service::candidates::normalize_evidence_path(&candidate.path),
            )
        {
            return None;
        }
        let owner = self.clone();
        let candidate = candidate.clone();
        Some(CandidateSource::Deferred(Box::new(move || {
            owner.open(&candidate, limit)
        })))
    }

    fn open(
        &self,
        candidate: &EvidenceCandidate,
        limit: usize,
    ) -> Result<CandidateSource, FileServiceError> {
        let _activity = OpeningActivity::new(self.metrics.clone());
        self.scope.validate_cached()?;
        self.publication.validate_epoch()?;
        let permit = self
            .extraction_pool
            .acquire_blocking(
                Resources {
                    bytes: 2 * MIB,
                    readers: 1,
                    workers: 1,
                    ..Default::default()
                },
                &self.cancel,
            )
            .map_err(|error| FileServiceError::Io(error.into_io()))?;
        let pool = self.publication.resource_pool();
        let _routing = pool.enter();
        let started = Instant::now();
        let mut session = self.take_session()?;
        let xfs_scratch = evidence_access::file_service::XfsScratchAllowance::try_acquire_from(
            &self.extraction_pool,
            evidence_access::file_service::DEFAULT_XFS_SCRATCH_BYTES,
        )
        .ok();
        let result = session.with_context(|context| {
            context.set_xfs_scratch(xfs_scratch);
            let result = super::candidate_reader::read(context, candidate, limit);
            drop(context.take_xfs_scratch());
            result
        });
        self.sessions
            .lock()
            .map_err(|_| FileServiceError::other("source read session lock poisoned"))?
            .push(session);
        self.metrics.opens.fetch_add(1, Ordering::Relaxed);
        self.metrics.open_micros.fetch_add(
            started.elapsed().as_micros().try_into().unwrap_or(u64::MAX),
            Ordering::Relaxed,
        );
        let reader = match result? {
            CandidateSource::Bytes(bytes) => return Ok(CandidateSource::Bytes(bytes)),
            CandidateSource::Seekable(reader) => RangeContentReader::Seekable(reader),
            CandidateSource::Reader(reader) => RangeContentReader::Streaming(reader),
            CandidateSource::Deferred(_) => unreachable!("worker reader opens source content"),
        };
        self.scope.validate_cached()?;
        let active = self.metrics.active.fetch_add(1, Ordering::AcqRel) + 1;
        self.metrics.peak.fetch_max(active, Ordering::Relaxed);
        let seekable = matches!(reader, RangeContentReader::Seekable(_));
        let reader = WorkerReader {
            reader,
            owner: self.clone(),
            _permit: permit,
        };
        Ok(if seekable {
            CandidateSource::Seekable(Box::new(reader))
        } else {
            CandidateSource::Reader(Box::new(reader))
        })
    }

    pub(super) fn record(
        &self,
        execution: &mut AnalysisExtractionExecution,
    ) -> Result<(), AnalysisServiceError> {
        let count = self.metrics.opens.load(Ordering::Relaxed);
        let micros = self.metrics.open_micros.load(Ordering::Relaxed);
        execution.source_read_count = execution.source_read_count.saturating_add(count);
        execution.source_read_elapsed_ms = execution
            .source_read_elapsed_ms
            .saturating_add(micros / 1000);
        let sessions = self
            .sessions
            .lock()
            .map_err(|_| AnalysisServiceError::Other("source read session lock poisoned".into()))?;
        for session in sessions.iter() {
            execution
                .filesystem_read_metrics
                .merge(session.filesystem_read_metrics());
        }
        if let Some(runtime) = &self.prepared_rbd {
            execution.rados_read_metrics = runtime.read_metrics();
        }
        tracing::info!(
            parallel_source_opens = count,
            peak_parallel_opens = self.metrics.peak_opening.load(Ordering::Relaxed),
            peak_parallel_streams = self.metrics.peak.load(Ordering::Relaxed),
            open_elapsed_micros = micros,
            prepared_rbd_runtimes = usize::from(self.prepared_rbd.is_some()),
            pooled_read_sessions = sessions.len(),
            session_opens = self.metrics.session_opens.load(Ordering::Relaxed),
            "Parallel artifact source reads completed"
        );
        Ok(())
    }

    fn take_session(&self) -> Result<SourceReadSession, FileServiceError> {
        let cached = self
            .sessions
            .lock()
            .map_err(|_| FileServiceError::other("source read session lock poisoned"))?
            .pop();
        match cached {
            Some(session) => Ok(session),
            None => {
                let rbd = self
                    .prepared_rbd
                    .as_ref()
                    .map(|runtime| runtime.for_worker().map(Arc::new))
                    .transpose()?;
                let scope = match &rbd {
                    Some(runtime) => runtime.read_scope().clone(),
                    None => self.scope.fork()?,
                };
                let session =
                    SourceReadSession::open_bound(&self.root, scope)?.configured(|context| {
                        let context = self.runtime.bind(context);
                        if let Some(runtime) = rbd {
                            return context.with_derived_rbd_runtime(runtime);
                        }
                        Ok(match &self.prepared_lvm {
                            Some(filesystem) => context.with_prepared_lvm(filesystem.clone()),
                            None => context,
                        })
                    })?;
                self.metrics.session_opens.fetch_add(1, Ordering::Relaxed);
                Ok(session)
            }
        }
    }
}

fn derived_rbd_error(error: impl std::error::Error + 'static) -> AnalysisServiceError {
    if let Some(resource) = source_kernel::resources::ResourceError::find(&error) {
        return AnalysisServiceError::Io((*resource).into_io());
    }
    AnalysisServiceError::Other(error.to_string())
}

fn prepared_lvm_error(error: LvmPlanError) -> AnalysisServiceError {
    if let Some(resource) = source_kernel::resources::ResourceError::find(&error) {
        return AnalysisServiceError::Io((*resource).into_io());
    }
    match error {
        LvmPlanError::Io(error) => AnalysisServiceError::Io(error),
        LvmPlanError::Cancelled => AnalysisServiceError::Cancelled,
        error => AnalysisServiceError::Other(error.to_string()),
    }
}

struct OpeningActivity(Arc<Metrics>);

impl OpeningActivity {
    fn new(metrics: Arc<Metrics>) -> Self {
        let opening = metrics.opening.fetch_add(1, Ordering::AcqRel) + 1;
        metrics.peak_opening.fetch_max(opening, Ordering::Relaxed);
        Self(metrics)
    }
}

impl Drop for OpeningActivity {
    fn drop(&mut self) {
        self.0.opening.fetch_sub(1, Ordering::AcqRel);
    }
}

struct WorkerReader {
    reader: RangeContentReader,
    owner: ParallelArtifactReads,
    _permit: ResourcePermit,
}

impl WorkerReader {
    fn validate(&self) -> io::Result<()> {
        if self.owner.cancel.load(Ordering::Acquire) {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "artifact stream cancelled",
            ));
        }
        self.owner.publication.validate_epoch()?;
        Ok(())
    }
}

impl Read for WorkerReader {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        self.validate()?;
        let count = match &mut self.reader {
            RangeContentReader::Seekable(reader) => reader.read(bytes)?,
            RangeContentReader::Streaming(reader) => reader.read(bytes)?,
        };
        if let Err(error) = self.validate() {
            bytes[..count].fill(0);
            return Err(error);
        }
        Ok(count)
    }
}

impl Seek for WorkerReader {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        self.validate()?;
        let RangeContentReader::Seekable(reader) = &mut self.reader else {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "artifact reader is streaming",
            ));
        };
        let position = reader.seek(from)?;
        self.validate()?;
        Ok(position)
    }
}

impl Drop for WorkerReader {
    fn drop(&mut self) {
        self.owner.metrics.active.fetch_sub(1, Ordering::AcqRel);
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/analysis_service/parallel_reads.rs"]
mod tests;

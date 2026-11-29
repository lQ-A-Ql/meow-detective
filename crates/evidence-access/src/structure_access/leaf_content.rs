use std::{
    io::{self, Read, Seek, SeekFrom},
    sync::{atomic::AtomicBool, Arc},
};

use domain::structure::{
    canonical_identity_digest, AddressSpace, BackingVersionRef, ByteRange, ReadDemand,
};
use evidence_core::{EvidenceReader, ReaderInfo};
use source_kernel::{
    resource_budget::Resources,
    source_runtime::{
        leaf_admission::global_leaf_admission,
        leaf_cache::{global_leaf_cache, LeafCacheError, VerifiedLeafBuffer},
        leaf_schedule::{
            ConsumerTarget, GoalId, HostIoDomainId, LeafConsumer, LeafReadIdentity, LeafReadKey,
        },
        read_scope::SourceReadScope,
    },
};

use crate::source_runtime::content::{verify_content_chunk, SourceContent, CONTENT_CHUNK_BYTES};

pub(super) struct LeafContentReader {
    inner: Box<dyn EvidenceReader>,
    content: Arc<SourceContent>,
    scope: SourceReadScope,
    backing: BackingVersionRef,
    demand: ReadDemand,
    position: u64,
    buffer: Option<Arc<VerifiedLeafBuffer>>,
    fresh: bool,
    _manifest: source_kernel::resource_budget::ResourcePermit,
}

impl LeafContentReader {
    pub(super) fn new(
        inner: Box<dyn EvidenceReader>,
        content: Arc<SourceContent>,
        scope: SourceReadScope,
        backing: BackingVersionRef,
        demand: ReadDemand,
        manifest: source_kernel::resource_budget::ResourcePermit,
    ) -> io::Result<Self> {
        if backing.capture.source != *scope.source()
            || demand.source_revision != *scope.source()
            || content.logical_size != inner.info().size
        {
            return Err(invalid("leaf content scope differs from its backing"));
        }
        scope.validate()?;
        Ok(Self {
            inner,
            content,
            scope,
            backing,
            demand,
            position: 0,
            buffer: None,
            fresh: false,
            _manifest: manifest,
        })
    }

    fn unit(&self) -> io::Result<(LeafReadKey, ByteRange)> {
        let start = self.position / CONTENT_CHUNK_BYTES as u64 * CONTENT_CHUNK_BYTES as u64;
        let range = ByteRange::new(
            start,
            (self.content.logical_size - start).min(CONTENT_CHUNK_BYTES as u64),
        )
        .map_err(io::Error::other)?;
        let digest = self
            .content
            .chunk_sha256
            .get((start / CONTENT_CHUNK_BYTES as u64) as usize)
            .ok_or_else(|| invalid("leaf content verification unit is absent"))?;
        let key = LeafReadKey::new(LeafReadIdentity {
            case_id: domain::CaseId(self.scope.source().case_id.clone()),
            backing: self.backing.clone(),
            source_revision: self.scope.source().clone(),
            file_version: Some(self.scope.fingerprint().into()),
            space: AddressSpace::LogicalBlock,
            transform_identity: format!("decoded-source/{}/1", self.content.source_kind),
            verification_unit: format!("source-content-sha256/{CONTENT_CHUNK_BYTES}"),
            version_witness_sha256: canonical_identity_digest(
                "registered-leaf-unit-witness-v1",
                &(
                    self.scope.fingerprint(),
                    self.backing.content_manifest_sha256.as_deref(),
                    range,
                    digest,
                ),
            )
            .map_err(io::Error::other)?,
            policy_version: "registered-leaf/1".into(),
        })
        .map_err(io::Error::other)?;
        Ok((key, range))
    }

    fn load_unit(
        &mut self,
        key: &LeafReadKey,
        range: ByteRange,
        cancel: &AtomicBool,
        deadline: Option<u64>,
    ) -> io::Result<Arc<VerifiedLeafBuffer>> {
        if self.fresh {
            global_leaf_cache().invalidate_key(key).map_err(cache_io)?;
            let scope = &self.scope;
            let inner = &mut self.inner;
            let demand = &self.demand;
            let content = &self.content;
            let unit_index = range.start() / CONTENT_CHUNK_BYTES as u64;
            return global_leaf_cache()
                .fetch_fresh(
                    key,
                    range,
                    cancel,
                    deadline,
                    || scope.validate(),
                    |control_cancel| {
                        Self::read_physical(
                            inner.as_mut(),
                            key,
                            range,
                            demand,
                            content,
                            unit_index,
                            control_cancel,
                            deadline,
                            control_cancel,
                            deadline,
                            || evidence_core::reader::check_read_control(control_cancel, deadline),
                        )
                    },
                )
                .map_err(cache_io);
        }
        let scope = &self.scope;
        let inner = &mut self.inner;
        let demand = &self.demand;
        let content = &self.content;
        let unit_index = range.start() / CONTENT_CHUNK_BYTES as u64;
        global_leaf_cache()
            .fetch(
                key,
                range,
                cancel,
                deadline,
                || scope.validate(),
                |control| {
                    let cancel = control.cancel_flag()?;
                    Self::read_physical(
                        inner.as_mut(),
                        key,
                        range,
                        demand,
                        content,
                        unit_index,
                        cancel,
                        None,
                        cancel,
                        None,
                        || control.check_io(),
                    )
                },
            )
            .map_err(cache_io)
    }

    #[allow(clippy::too_many_arguments)]
    fn read_physical(
        inner: &mut dyn EvidenceReader,
        key: &LeafReadKey,
        range: ByteRange,
        demand: &ReadDemand,
        content: &SourceContent,
        unit_index: u64,
        read_cancel: &AtomicBool,
        read_deadline: Option<u64>,
        admission_cancel: &AtomicBool,
        admission_deadline: Option<u64>,
        check: impl Fn() -> io::Result<()>,
    ) -> io::Result<Vec<u8>> {
        check()?;
        let consumer = LeafConsumer {
            target: ConsumerTarget::new(
                GoalId::new(format!("{:?}", demand.intent)).map_err(io::Error::other)?,
                demand
                    .attempt
                    .as_ref()
                    .map_or("registered-read", |attempt| attempt.attempt_id.as_str()),
                &demand.target_fingerprint,
            )
            .map_err(io::Error::other)?,
            priority: demand.priority,
            deadline_unix_ms: demand.deadline_unix_ms,
        };
        let mut permit = global_leaf_admission()
            .acquire(
                key.clone(),
                range,
                consumer,
                HostIoDomainId::unknown(),
                admission_cancel,
                admission_deadline,
                Resources {
                    cpu: 1,
                    ..Default::default()
                },
            )
            .map_err(io::Error::other)?;
        check()?;
        inner.validate_read_scope()?;
        inner.seek(SeekFrom::Start(range.start()))?;
        let mut bytes = vec![0; range.length() as usize];
        let mut completed = 0;
        let stored_before = inner.read_metrics().stored_bytes;
        while completed < bytes.len() {
            check()?;
            permit.check_active().map_err(io::Error::other)?;
            let count =
                inner.read_with_control(&mut bytes[completed..], read_cancel, read_deadline)?;
            if count == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "leaf verification unit ended early",
                ));
            }
            completed += count;
        }
        let stored = inner
            .read_metrics()
            .stored_bytes
            .checked_sub(stored_before)
            .ok_or_else(|| invalid("leaf physical read counters decreased"))?;
        let stored = if stored == 0 { range.length() } else { stored };
        verify_content_chunk(content, unit_index, &bytes)?;
        permit
            .record_service_bytes(stored)
            .map_err(io::Error::other)?;
        inner.validate_read_scope()?;
        check()?;
        permit.finish(stored).map_err(io::Error::other)?;
        Ok(bytes)
    }

    fn read_controlled(
        &mut self,
        output: &mut [u8],
        cancel: &AtomicBool,
        deadline: Option<u64>,
    ) -> io::Result<usize> {
        evidence_core::reader::check_read_control(cancel, deadline)?;
        self.scope.validate()?;
        if output.is_empty() || self.position >= self.content.logical_size {
            return Ok(0);
        }
        let (key, range) = self.unit()?;
        if self
            .buffer
            .as_ref()
            .is_none_or(|buffer| buffer.witness().key != key)
        {
            self.buffer = None;
            self.buffer = Some(self.load_unit(&key, range, cancel, deadline)?);
        }
        let buffer = self
            .buffer
            .as_ref()
            .expect("verified leaf buffer was loaded");
        let start = (self.position - range.start()) as usize;
        let count = output.len().min(buffer.bytes().len() - start);
        output[..count].copy_from_slice(&buffer.bytes()[start..start + count]);
        self.scope.validate()?;
        evidence_core::reader::check_read_control(cancel, deadline)?;
        self.position += count as u64;
        Ok(count)
    }
}

impl Read for LeafContentReader {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        self.read_with_control(output, &AtomicBool::new(false), None)
    }
}

impl Seek for LeafContentReader {
    fn seek(&mut self, target: SeekFrom) -> io::Result<u64> {
        self.scope.validate()?;
        let next = match target {
            SeekFrom::Start(value) => i128::from(value),
            SeekFrom::Current(value) => i128::from(self.position) + i128::from(value),
            SeekFrom::End(value) => i128::from(self.content.logical_size) + i128::from(value),
        };
        self.position = u64::try_from(next).map_err(|_| invalid("leaf seek exceeds u64"))?;
        Ok(self.position)
    }
}

impl EvidenceReader for LeafContentReader {
    fn info(&self) -> &ReaderInfo {
        self.inner.info()
    }
    fn validate_read_scope(&self) -> io::Result<()> {
        self.scope.validate()?;
        self.inner.validate_read_scope()
    }
    fn read_with_control(
        &mut self,
        output: &mut [u8],
        cancel: &AtomicBool,
        deadline: Option<u64>,
    ) -> io::Result<usize> {
        let result = self.read_controlled(output, cancel, deadline);
        if result.is_err() {
            output.fill(0);
            self.buffer = None;
        }
        result
    }
    fn read_metrics(&self) -> evidence_core::reader::EvidenceReadMetrics {
        self.inner.read_metrics()
    }
    fn configure_fresh_read(&mut self) {
        self.fresh = true;
        self.buffer = None;
        self.inner.configure_fresh_read();
    }
    fn reserve_work(
        &self,
        bytes: u64,
    ) -> io::Result<Option<Arc<dyn evidence_core::reader::ReaderResourceHold>>> {
        self.inner.reserve_work(bytes)
    }
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn cache_io(error: LeafCacheError) -> io::Error {
    let kind = match &error {
        LeafCacheError::Cancelled | LeafCacheError::AllConsumersCancelled => {
            io::ErrorKind::Interrupted
        }
        LeafCacheError::DeadlineExceeded => io::ErrorKind::TimedOut,
        LeafCacheError::Io(error) => error.kind(),
        LeafCacheError::Resource(error) => match error.as_ref() {
            source_kernel::resource_budget::ResourceError::Busy => io::ErrorKind::WouldBlock,
            _ => io::ErrorKind::OutOfMemory,
        },
        LeafCacheError::UnitTooLarge { .. } | LeafCacheError::EntryLimit { .. } => {
            io::ErrorKind::OutOfMemory
        }
        _ => io::ErrorKind::InvalidData,
    };
    io::Error::new(kind, error)
}

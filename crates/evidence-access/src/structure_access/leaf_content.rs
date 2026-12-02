use std::{
    io::{self, Read, Seek, SeekFrom},
    sync::{atomic::AtomicBool, Arc},
};

use domain::structure::{
    canonical_identity_digest, AddressSpace, BackingVersionRef, ByteRange, NativeReadService,
    NativeReadServiceKind, ReadDemand, ReadOperationPlan,
};
use evidence_core::{EvidenceReader, ReaderInfo};
use source_kernel::source_runtime::{
    leaf_cache::{LeafCacheError, VerifiedLeafBuffer},
    leaf_schedule::{HostIoDomainId, LeafReadIdentity, LeafReadKey},
    read_scope::SourceReadScope,
};

use crate::source_runtime::content::{SourceContent, CONTENT_CHUNK_BYTES};

mod loading;
mod trace;

pub(super) struct LeafContentReader {
    inner: Box<dyn EvidenceReader>,
    content: Arc<SourceContent>,
    scope: SourceReadScope,
    backing: BackingVersionRef,
    demand: ReadDemand,
    host_domain: HostIoDomainId,
    position: u64,
    buffer: Option<Arc<VerifiedLeafBuffer>>,
    fresh: bool,
    trace: trace::LeafTrace,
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
        selected: Arc<ReadOperationPlan>,
    ) -> io::Result<Self> {
        if backing.capture.source != *scope.source()
            || demand.source_revision != *scope.source()
            || content.logical_size != inner.info().size
        {
            return Err(invalid("leaf content scope differs from its backing"));
        }
        scope.validate()?;
        let host_domain = scope.host_io_domain()?;
        let trace = trace::LeafTrace::new(selected, demand.priority);
        Ok(Self {
            inner,
            content,
            scope,
            backing,
            demand,
            host_domain,
            position: 0,
            buffer: None,
            fresh: false,
            trace,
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
        let selected = ByteRange::new(
            self.position,
            (range.end() - self.position).min(output.len() as u64),
        )
        .map_err(io::Error::other)?;
        let attempt = self.trace.begin(&self.backing, selected, key.id())?;
        let mut service = NativeReadService {
            kind: NativeReadServiceKind::VerifiedCache,
            unit_key: key.id().into(),
            unit_range: range,
            decoded_bytes: 0,
            stored_bytes: 0,
            unit_sha256: None,
        };
        let result = self.read_unit(output, &key, range, cancel, deadline, &mut service);
        self.trace
            .finish(attempt, &result, output, &service, cancel, deadline)?;
        result
    }

    fn read_unit(
        &mut self,
        output: &mut [u8],
        key: &LeafReadKey,
        range: ByteRange,
        cancel: &AtomicBool,
        deadline: Option<u64>,
        service: &mut NativeReadService,
    ) -> io::Result<usize> {
        if self
            .buffer
            .as_ref()
            .is_none_or(|buffer| &buffer.witness().key != key)
        {
            self.buffer = None;
            self.trace.clear_page();
            self.buffer = Some(self.load_unit(key, range, cancel, deadline, service)?);
        }
        let buffer = self
            .buffer
            .as_ref()
            .expect("verified leaf buffer was loaded");
        service.unit_sha256 = Some(buffer.witness().content_sha256.clone());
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
    fn bind_operation_trace(
        &mut self,
        sink: Arc<dyn evidence_core::reader::NativeReadTraceSink>,
    ) -> io::Result<bool> {
        let binding = sink.binding();
        if self.buffer.is_some()
            || binding.target_fingerprint != self.demand.target_fingerprint
            || self
                .demand
                .attempt
                .as_ref()
                .is_some_and(|attempt| attempt != &binding.attempt)
        {
            return Err(invalid(
                "native read trace differs from its demand or existing leaf unit",
            ));
        }
        self.trace
            .bind(sink, &self.scope, self.content.logical_size)
    }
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
            self.trace.clear_page();
        }
        result
    }
    fn read_metrics(&self) -> evidence_core::reader::EvidenceReadMetrics {
        self.inner.read_metrics()
    }
    fn configure_fresh_read(&mut self) {
        self.fresh = true;
        self.buffer = None;
        self.trace.clear_page();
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

use std::{
    io::{self, Read, Seek, SeekFrom},
    sync::{atomic::AtomicBool, Arc},
};

use domain::structure::{
    canonical_identity, canonical_identity_digest, AddressSpace, ByteRange, NativeMappingRef,
    NativeReadTraceAttempt, NativeReadTraceKind, NativeReadTraceSuccess, ReadOperation,
    ReadOperationNode, ReadOperationPlan, SourceCaptureRef, StorageObjectVersion,
    NATIVE_READ_PAGE_BYTES,
};
use evidence_core::{
    reader::{NativeReadLog, NativeReadTraceFailure, NativeReadTraceSink, ReaderResourceHold},
    EvidenceReader, ReaderInfo,
};
use sha2::{Digest, Sha256};

use super::read_scope::SourceReadScope;
use crate::resource_budget::{current_pool, Resources};

pub fn observation_log() -> io::Result<NativeReadLog> {
    let reservation = current_pool()
        .try_acquire(
            Resources {
                bytes: 1024 * 1024,
                metadata: 1024 * 1024,
                ..Default::default()
            },
            None,
        )
        .map_err(crate::resource_budget::ResourceError::into_io)?;
    Ok(NativeReadLog::new(512, Arc::new(reservation)))
}

pub fn plan(
    capture: SourceCaptureRef,
    version: &StorageObjectVersion,
    target: &str,
    range: ByteRange,
) -> io::Result<ReadOperationPlan> {
    let (adapter, adapter_version, view_id) = match version.native_object_id.adapter.as_str() {
        "fs-btrfs" => (
            "fs-btrfs",
            "native-btrfs-file/1",
            canonical_identity(
                "native-btrfs-file-view-v1",
                &(&capture.source, &version.id, target),
            ),
        ),
        "ceph-rbd" => (
            "ceph-rbd",
            "native-rbd-range/1",
            canonical_identity(
                "registered-rbd-view-v1",
                &(&capture.source, &version.id, &version.adapter_version),
            ),
        ),
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "native observation adapter is unsupported",
            ))
        }
    };
    let view_id = view_id.map_err(io::Error::other)?;
    let operation = ReadOperation::NativeRange {
        capture: capture.clone(),
        mapping: NativeMappingRef {
            view_id: view_id.clone(),
            adapter_id: adapter.into(),
            adapter_version: adapter_version.into(),
            mapping_sha256: version.mapping_sha256.clone(),
            version_witness_sha256: canonical_identity_digest(
                "native-observed-version-v1",
                &(&capture, version),
            )
            .map_err(io::Error::other)?,
            object_version: version.id.clone(),
            native_versions: version.native_versions.clone(),
        },
        range,
        page_bytes: NATIVE_READ_PAGE_BYTES,
    };
    let id = canonical_identity("native-read-operation-v1", &(&view_id, range, &operation))
        .map_err(io::Error::other)?;
    let target_id = if adapter == "ceph-rbd" {
        domain::structure::TargetSelector::Block {
            view_id: view_id.clone(),
            range,
        }
        .identity()
        .map_err(io::Error::other)?
    } else {
        target.into()
    };
    let plan = ReadOperationPlan {
        view_id: view_id.clone(),
        target_id,
        root_operation_id: id.clone(),
        operations: vec![ReadOperationNode {
            id,
            view_id,
            output_space: AddressSpace::LogicalBlock,
            output_range: range,
            operation,
        }],
    };
    plan.validate().map_err(io::Error::other)?;
    Ok(plan)
}

pub struct NativeProofReader {
    inner: Box<dyn EvidenceReader>,
    scope: SourceReadScope,
    plan: Arc<ReadOperationPlan>,
    log: NativeReadLog,
    sink: Option<Arc<dyn NativeReadTraceSink>>,
    position: u64,
    sequence: u64,
    _plan_memory: crate::resource_budget::ResourcePermit,
}

impl NativeProofReader {
    pub fn new(
        inner: Box<dyn EvidenceReader>,
        scope: SourceReadScope,
        plan: Arc<ReadOperationPlan>,
        log: NativeReadLog,
    ) -> io::Result<Self> {
        let bytes = serde_json::to_vec(plan.as_ref())
            .map_err(io::Error::other)?
            .len() as u64
            * 2;
        let memory = current_pool()
            .try_acquire(
                Resources {
                    bytes,
                    metadata: bytes,
                    ..Default::default()
                },
                None,
            )
            .map_err(crate::resource_budget::ResourceError::into_io)?;
        Ok(Self {
            inner,
            scope,
            plan,
            log,
            sink: None,
            position: 0,
            sequence: 0,
            _plan_memory: memory,
        })
    }

    fn read_controlled(
        &mut self,
        output: &mut [u8],
        cancel: &AtomicBool,
        deadline: Option<u64>,
    ) -> io::Result<usize> {
        evidence_core::reader::check_read_control(cancel, deadline)?;
        self.scope.validate_cached()?;
        let length = output.len().min(NATIVE_READ_PAGE_BYTES as usize);
        let result = self
            .inner
            .read_with_control(&mut output[..length], cancel, deadline)
            .and_then(|count| {
                self.scope.validate_cached()?;
                Ok(count)
            });
        let reads = self.log.take()?;
        if let Some(sink) = &self.sink {
            let count = result.as_ref().copied().unwrap_or(0);
            if length != 0 && self.position < self.info().size {
                let range = ByteRange::new(
                    self.position,
                    length.min((self.info().size - self.position) as usize) as u64,
                )
                .map_err(io::Error::other)?;
                let attempt = NativeReadTraceAttempt {
                    plan_sha256: sink.binding().selected_plan.sha256.clone(),
                    sequence: self.sequence,
                    parent_sequence: None,
                    operation_id: self.plan.root_operation_id.clone(),
                    range,
                    role: "native-parser".into(),
                    slot: None,
                    algorithm: None,
                    backing: None,
                    kind: NativeReadTraceKind::Operation,
                    native_reads: Some(reads),
                };
                let outcome = match &result {
                    Ok(_) => Ok(NativeReadTraceSuccess {
                        bytes_read: count as u64,
                        output_sha256: hex::encode(Sha256::digest(&output[..count])),
                        cached_from: None,
                        service: None,
                        selection: None,
                    }),
                    Err(error) => Err(NativeReadTraceFailure {
                        bytes_read: 0,
                        error,
                        service: None,
                    }),
                };
                if let Err(error) = sink.complete(attempt, outcome) {
                    output[..length].fill(0);
                    return Err(error);
                }
                self.sequence += 1;
            }
        }
        match result {
            Ok(count) => {
                self.position += count as u64;
                Ok(count)
            }
            Err(error) => {
                output[..length].fill(0);
                Err(error)
            }
        }
    }
}

impl Read for NativeProofReader {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        self.read_controlled(output, &AtomicBool::new(false), None)
    }
}

impl Seek for NativeProofReader {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.scope.validate_cached()?;
        self.position = self.inner.seek(position)?;
        Ok(self.position)
    }
}

impl EvidenceReader for NativeProofReader {
    fn info(&self) -> &ReaderInfo {
        self.inner.info()
    }
    fn bind_operation_trace(&mut self, sink: Arc<dyn NativeReadTraceSink>) -> io::Result<bool> {
        let binding = sink.binding();
        if self.sink.is_some()
            || binding.source_revision != *self.scope.source()
            || binding.scope_fingerprint != self.scope.fingerprint()
            || binding.dependency_revisions != self.scope.dependencies()
            || binding.generation_identity != self.scope.generation_identity()
            || binding.ranges.target_size() != self.info().size
            || binding.selected_plan
                != domain::structure::NativeReadPlanRef::from_plan(&self.plan)
                    .map_err(io::Error::other)?
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "native parser trace binding changed",
            ));
        }
        sink.plan(&binding.selected_plan.sha256, &self.plan)?;
        self.sink = Some(sink);
        Ok(true)
    }
    fn read_with_control(
        &mut self,
        output: &mut [u8],
        cancel: &AtomicBool,
        deadline: Option<u64>,
    ) -> io::Result<usize> {
        self.read_controlled(output, cancel, deadline)
    }
    fn validate_read_scope(&self) -> io::Result<()> {
        self.scope.validate_cached()
    }
    fn configure_fresh_read(&mut self) {
        self.inner.configure_fresh_read();
    }
    fn read_metrics(&self) -> evidence_core::reader::EvidenceReadMetrics {
        self.inner.read_metrics()
    }
    fn reserve_work(&self, bytes: u64) -> io::Result<Option<Arc<dyn ReaderResourceHold>>> {
        self.inner.reserve_work(bytes)
    }
}

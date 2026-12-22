use crate::{
    datasource_service::LvmPhysicalVolumeSource,
    source_runtime::{collection_input::CollectionInput, snapshot::SourceSnapshot},
};
use evidence_core::EvidenceReader;
use sha2::{Digest, Sha256};
use std::{
    io::{self, Read, Seek},
    ops::Deref,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, LazyLock,
    },
    time::Duration,
};

static DISCOVERIES: AtomicU64 = AtomicU64::new(0);
static CACHE: LazyLock<moka::sync::Cache<String, Arc<Mapping>>> = LazyLock::new(|| {
    moka::sync::Cache::builder()
        .max_capacity(128 * 1024 * 1024)
        .weigher(|_: &String, mapping: &Arc<Mapping>| mapping.bytes.min(u32::MAX as u64) as u32)
        .time_to_idle(Duration::from_secs(60))
        .build()
});

pub(crate) struct Mapping {
    metadata: fs_lvm::LvmPoolPlan,
    snapshot: SourceSnapshot,
    inputs: Vec<(u64, String, CollectionInput)>,
    bytes: u64,
    reader_bytes: u64,
    _permit: (
        source_kernel::resources::ResourcePermit,
        source_kernel::resources::ResourcePermit,
    ),
}

impl Deref for Mapping {
    type Target = fs_lvm::LvmPoolPlan;

    fn deref(&self) -> &Self::Target {
        &self.metadata
    }
}

impl Mapping {
    pub(crate) fn validate(&self) -> io::Result<()> {
        self.snapshot.validate()?;
        let mut connections = std::collections::BTreeMap::new();
        for (_, _, input) in &self.inputs {
            if let CollectionInput::MappedVersion(input) = input {
                let root = input.case_root().map_err(io::Error::other)?;
                let connection = match connections.entry(root) {
                    std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                    std::collections::btree_map::Entry::Vacant(entry) => entry.insert(
                        persistence_sqlite::CaseReadSession::open(&root.join("app.db"))
                            .map_err(io::Error::other)?,
                    ),
                };
                input
                    .validate_stored(connection, root)
                    .map_err(io::Error::other)?;
            }
        }
        Ok(())
    }

    pub(crate) fn reopen(
        self: &Arc<Self>,
        cancel: &AtomicBool,
        scope: Option<Arc<dyn evidence_core::reader::ReaderAllocationScope>>,
        verified_opener: Option<&VerifiedInputOpener<'_>>,
    ) -> io::Result<Arc<SharedLvmPool>> {
        check_cancel(cancel)?;
        self.validate()?;
        let permit = reserve(self.reader_bytes, Some(cancel))?;
        let pool = self
            .metadata
            .reopen(
                open_inputs(&self.inputs, cancel, scope, verified_opener)?,
                self.inputs.iter().map(|(offset, ..)| *offset).collect(),
            )
            .map_err(io::Error::other)?;
        self.validate()?;
        Ok(Arc::new(SharedLvmPool {
            pool,
            mapping: self.clone(),
            member_read_scopes: cfg!(windows) || verified_opener.is_some(),
            _permit: permit,
        }))
    }
}

pub struct SharedLvmPool {
    pool: fs_lvm::LvmPool,
    mapping: Arc<Mapping>,
    member_read_scopes: bool,
    _permit: source_kernel::resources::ResourcePermit,
}
impl Deref for SharedLvmPool {
    type Target = fs_lvm::LvmPool;
    fn deref(&self) -> &Self::Target {
        &self.pool
    }
}
impl SharedLvmPool {
    pub(crate) fn from_pool(pool: fs_lvm::LvmPool) -> io::Result<Arc<Self>> {
        let reader_bytes = 1024_u64 * 1024;
        let metadata = pool.metadata_plan();
        let metadata_bytes = metadata.metadata_memory_bound()?;
        let bytes = reader_bytes
            .checked_add(metadata_bytes)
            .ok_or_else(memory_overflow)?;
        let mapping = Arc::new(Mapping {
            metadata,
            snapshot: SourceSnapshot::default(),
            inputs: Vec::new(),
            bytes,
            reader_bytes,
            _permit: (reserve(reader_bytes, None)?, reserve(metadata_bytes, None)?),
        });
        Ok(Arc::new(Self {
            pool,
            mapping,
            member_read_scopes: false,
            _permit: reserve(reader_bytes, None)?,
        }))
    }
    pub fn open_volume(self: &Arc<Self>, index: usize) -> io::Result<Box<dyn EvidenceReader>> {
        self.mapping.snapshot.validate()?;
        Ok(Box::new(HeldVolume {
            inner: self
                .pool
                .open_volume_reader(index)
                .map_err(io::Error::other)?,
            pool: self.clone(),
        }))
    }
}
pub fn mapping_discovery_count() -> u64 {
    DISCOVERIES.load(Ordering::Acquire)
}

pub fn clear_mapping_cache() {
    let keys = CACHE
        .iter()
        .map(|(key, _)| key.as_ref().clone())
        .collect::<Vec<_>>();
    for key in keys {
        let _ = CACHE.remove(&key);
    }
    CACHE.run_pending_tasks();
}

pub(crate) type VerifiedInputOpener<'a> = dyn Fn(
        &CollectionInput,
        Option<Arc<dyn evidence_core::reader::ReaderAllocationScope>>,
    ) -> io::Result<Box<dyn EvidenceReader>>
    + 'a;

pub(crate) struct VerifiedInputs<'a> {
    pub open: &'a VerifiedInputOpener<'a>,
    pub handles: &'a crate::source_runtime::composite_resources::PreparedHandleCount<'a>,
    pub snapshot: SourceSnapshot,
}

pub(crate) fn open(
    sources: &[LvmPhysicalVolumeSource],
    content: impl Fn(&LvmPhysicalVolumeSource) -> io::Result<CollectionInput>,
    cancel: &AtomicBool,
    scope: Option<Arc<dyn evidence_core::reader::ReaderAllocationScope>>,
    verified_inputs: Option<VerifiedInputs<'_>>,
) -> io::Result<Arc<SharedLvmPool>> {
    let mapping = prepare(
        sources,
        content,
        cancel,
        scope.clone(),
        verified_inputs.as_ref(),
    )?;
    mapping.reopen(
        cancel,
        scope,
        verified_inputs.as_ref().map(|prepared| prepared.open),
    )
}

pub(crate) fn metadata(
    sources: &[LvmPhysicalVolumeSource],
    content: impl Fn(&LvmPhysicalVolumeSource) -> io::Result<CollectionInput>,
    cancel: &AtomicBool,
    scope: Option<Arc<dyn evidence_core::reader::ReaderAllocationScope>>,
) -> io::Result<Arc<Mapping>> {
    prepare(sources, content, cancel, scope, None)
}

fn prepare(
    sources: &[LvmPhysicalVolumeSource],
    content: impl Fn(&LvmPhysicalVolumeSource) -> io::Result<CollectionInput>,
    cancel: &AtomicBool,
    scope: Option<Arc<dyn evidence_core::reader::ReaderAllocationScope>>,
    verified_inputs: Option<&VerifiedInputs<'_>>,
) -> io::Result<Arc<Mapping>> {
    let mut inputs = sources
        .iter()
        .map(|source| {
            let content = content(source)?;
            content.validate().map_err(io::Error::other)?;
            Ok((source.offset, source.pv_uuid.clone(), content))
        })
        .collect::<io::Result<Vec<_>>>()?;
    inputs.sort_by(|left, right| {
        (left.2.source_path(), left.0).cmp(&(right.2.source_path(), right.0))
    });
    crate::source_runtime::composite_resources::require_inputs(
        inputs.iter().map(|(_, _, input)| input),
        scope.as_ref(),
        verified_inputs.map(|prepared| prepared.handles),
    )?;
    let snapshot = match verified_inputs {
        Some(prepared) => prepared.snapshot.clone(),
        None => input_snapshot(&inputs)?,
    };
    snapshot.validate()?;
    let verified_opener = verified_inputs.map(|prepared| prepared.open);
    let payload =
        serde_json::to_vec(&(&inputs, &snapshot, "lvm-mapping-v1")).map_err(io::Error::other)?;
    let key = hex::encode(Sha256::digest(&payload));
    let reader_bytes = u64::try_from(payload.len())
        .ok()
        .and_then(|bytes| bytes.checked_mul(2))
        .and_then(|bytes| {
            u64::try_from(inputs.len())
                .ok()
                .and_then(|count| count.checked_mul(1024 * 1024))
                .and_then(|inputs| bytes.checked_add(inputs))
        })
        .and_then(|bytes| bytes.checked_add(1024 * 1024))
        .ok_or_else(memory_overflow)?;
    let reuse_physical = verified_inputs.is_none()
        && inputs
            .iter()
            .all(|(_, _, input)| matches!(input, CollectionInput::PhysicalManifest(_)));
    let mapping = CACHE
        .try_get_with(key, || {
            check_cancel(cancel)?;
            if reuse_physical {
                validate_cold_physical_inputs(&inputs)?;
            }
            let permit = reserve(reader_bytes, Some(cancel))?;
            let readers = open_inputs(&inputs, cancel, scope.clone(), verified_opener)?;
            let pool = fs_lvm::LvmPool::discover(
                readers,
                inputs.iter().map(|(offset, ..)| *offset).collect(),
            )
            .map_err(io::Error::other)?;
            let metadata = pool.metadata_plan();
            let metadata_bytes = metadata.metadata_memory_bound()?;
            let bytes = reader_bytes
                .checked_add(metadata_bytes)
                .ok_or_else(memory_overflow)?;
            // Admission is nonblocking while the descriptor reservation is held.
            let metadata_permit = reserve(metadata_bytes, None)?;
            snapshot.validate()?;
            DISCOVERIES.fetch_add(1, Ordering::AcqRel);
            Ok(Arc::new(Mapping {
                metadata,
                snapshot,
                inputs,
                bytes,
                reader_bytes,
                _permit: (permit, metadata_permit),
            }))
        })
        .map_err(cached_open_error)?;
    check_cancel(cancel)?;
    mapping.validate()?;
    Ok(mapping)
}
fn input_snapshot(inputs: &[(u64, String, CollectionInput)]) -> io::Result<SourceSnapshot> {
    let mut snapshots = Vec::with_capacity(inputs.len());
    for (_, _, input) in inputs {
        match input
            .validated_physical_snapshot()
            .map_err(io::Error::other)?
        {
            Some(snapshot) => snapshots.push(snapshot.clone()),
            None => {
                let discovery = inputs
                    .iter()
                    .map(|(_, _, input)| {
                        crate::datasource_service::LvmDiscoverySource::new(
                            input.source_path(),
                            input.source_kind().clone(),
                        )
                    })
                    .collect::<Vec<_>>();
                return SourceSnapshot::capture_images(&discovery);
            }
        }
    }
    Ok(SourceSnapshot::merged(&snapshots))
}

fn validate_cold_physical_inputs(inputs: &[(u64, String, CollectionInput)]) -> io::Result<()> {
    // A warm entry already admitted the complete backing set. A new cache key
    // must independently bind each claimed snapshot to its actual RAW/E01 members.
    for (_, _, input) in inputs {
        let expected = input
            .validated_physical_snapshot()
            .map_err(io::Error::other)?
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, "physical input is missing")
            })?;
        let actual =
            SourceSnapshot::capture_images(&[crate::datasource_service::LvmDiscoverySource::new(
                input.source_path(),
                input.source_kind().clone(),
            )])?;
        if actual != *expected {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "LVM physical input snapshot differs from its backing files",
            ));
        }
    }
    Ok(())
}

fn cached_open_error(error: Arc<io::Error>) -> io::Error {
    match source_kernel::resources::ResourceError::find(error.as_ref()) {
        Some(resource) => resource.into_io(),
        None => io::Error::new(error.kind(), error),
    }
}
fn reserve(
    bytes: u64,
    cancel: Option<&AtomicBool>,
) -> io::Result<source_kernel::resources::ResourcePermit> {
    source_kernel::resources::global_pool()
        .try_acquire(
            source_kernel::resources::Resources {
                bytes,
                ..Default::default()
            },
            cancel,
        )
        .map_err(source_kernel::resources::ResourceError::into_io)
}
fn memory_overflow() -> io::Error {
    io::Error::new(
        io::ErrorKind::OutOfMemory,
        "LVM mapping memory estimate overflows",
    )
}
fn check_cancel(cancel: &AtomicBool) -> io::Result<()> {
    if cancel.load(Ordering::Acquire) {
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "LVM mapping cancelled",
        ));
    }
    Ok(())
}
fn open_inputs(
    inputs: &[(u64, String, CollectionInput)],
    cancel: &AtomicBool,
    scope: Option<Arc<dyn evidence_core::reader::ReaderAllocationScope>>,
    verified_opener: Option<&VerifiedInputOpener<'_>>,
) -> io::Result<Vec<Box<dyn EvidenceReader>>> {
    inputs
        .iter()
        .map(|(offset, declared_uuid, content)| {
            check_cancel(cancel)?;
            let expected = crate::datasource_service::normalize_lvm_uuid_for_match(declared_uuid);
            if expected.is_empty() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "LVM declared PV UUID is empty",
                ));
            }
            let mut reader =
                match verified_opener {
                    Some(open) => open(content, scope.clone())?,
                    None => content
                        .open_lvm_member(cancel, scope.clone())
                        .map_err(|error| match error {
                            crate::source_runtime::content::ContentError::Io(error) => error,
                            crate::source_runtime::content::ContentError::Cancelled => {
                                io::Error::new(io::ErrorKind::Interrupted, error)
                            }
                            error => io::Error::other(error),
                        })?,
                };
            if offset
                .checked_add(4 * 512)
                .is_none_or(|end| end > reader.info().size)
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "LVM PV label scan exceeds the source range",
                ));
            }
            let label =
                fs_lvm::parse_pv_label(&mut reader, *offset).map_err(|error| match error {
                    fs_lvm::LvmError::Io(error) => error,
                    error => io::Error::new(io::ErrorKind::InvalidData, error),
                })?;
            if crate::datasource_service::normalize_lvm_uuid_for_match(&label.pv_uuid) != expected {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "LVM declared PV UUID differs from its source label",
                ));
            }
            check_cancel(cancel)?;
            Ok(reader)
        })
        .collect()
}
struct HeldVolume {
    inner: Box<dyn EvidenceReader>,
    pool: Arc<SharedLvmPool>,
}
impl Read for HeldVolume {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        let result = (|| {
            if self.pool.member_read_scopes {
                return self.inner.read(bytes);
            }
            self.pool.mapping.snapshot.validate()?;
            let count = self.inner.read(bytes)?;
            self.pool.mapping.snapshot.validate()?;
            Ok(count)
        })();
        if result.is_err() {
            bytes.fill(0);
        }
        result
    }
}
impl Seek for HeldVolume {
    fn seek(&mut self, target: io::SeekFrom) -> io::Result<u64> {
        if self.pool.member_read_scopes {
            return self.inner.seek(target);
        }
        self.validate_read_scope()?;
        let position = self.inner.seek(target)?;
        self.validate_read_scope()?;
        Ok(position)
    }
}
impl EvidenceReader for HeldVolume {
    fn read_metrics(&self) -> evidence_core::reader::EvidenceReadMetrics {
        self.inner.read_metrics()
    }

    fn validate_read_scope(&self) -> io::Result<()> {
        if !self.pool.member_read_scopes {
            self.pool.mapping.snapshot.validate()?;
        }
        self.inner.validate_read_scope()
    }

    fn info(&self) -> &evidence_core::ReaderInfo {
        self.inner.info()
    }
    fn preferred_read_granularity(&self) -> usize {
        self.inner.preferred_read_granularity()
    }
    fn reserve_work(
        &self,
        bytes: u64,
    ) -> io::Result<Option<Arc<dyn evidence_core::reader::ReaderResourceHold>>> {
        self.inner.reserve_work(bytes)
    }
}

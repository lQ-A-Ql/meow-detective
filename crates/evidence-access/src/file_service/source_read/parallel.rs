use std::{
    io::{self, Read, Seek, SeekFrom},
    sync::{atomic::AtomicBool, Arc},
};

use super::SourceReadContext;
use crate::file_service::{
    viewer::{
        exact_partition_candidate, open_ntfs_descriptor_stream, PreviewDescriptor,
        PreviewReadContext,
    },
    FileServiceError,
};
use source_kernel::resources::{
    current_pool, ResourceError, ResourcePool, Resources, Workspace, MIB,
};

const FILESYSTEM_READER_ESTIMATE: u64 = 64 * MIB;
pub const PARALLEL_EXTRACTION_CHUNK_BYTES: usize = 4 * 1024 * 1024;
const CHUNKS_PER_LANE: usize = 2;

type ParallelReader = Box<dyn evidence_core::ReadSeek + Send>;

pub struct ParallelSourceReaders {
    pub readers: Vec<ParallelReader>,
    pub chunk_bytes: usize,
    pub max_in_flight: usize,
    // Also retained by each reader if a consumer moves the public fields apart.
    _allocation: Arc<Workspace>,
}

impl SourceReadContext<'_> {
    pub(super) fn parallel_extraction_readers(
        &mut self,
        descriptor: &PreviewDescriptor,
    ) -> Result<Option<ParallelSourceReaders>, FileServiceError> {
        self.validate_scope()?;
        let parent = current_pool();
        let requested = chunk_lanes(descriptor.entry_size).min(as_usize(parent.available().cpu));
        if requested < 2 || !matches!(descriptor.source_kind.as_str(), "raw" | "e01") {
            return Ok(None);
        }
        let candidate = exact_partition_candidate(descriptor)?;
        if candidate.filesystem_kind != crate::datasource_service::ImageFilesystemKind::Ntfs
            || candidate.lvm_identity.is_some()
            || self.is_bitlocker_candidate(candidate)?
            || !supports_parallel_domain(|| {
                self.read_scope
                    .host_io_domain()
                    .map(|id| id.as_known().is_some())
            })?
        {
            return Ok(None);
        }
        // Domain identity is only an eligibility check. Unknown, device and
        // virtual adapters stay serial; per-chunk CPU and read scope still apply.
        let kind = if descriptor.source_kind == "e01" {
            domain::DataSourceKind::E01
        } else {
            domain::DataSourceKind::Raw
        };
        let owner = Arc::new(
            parent
                .bounded_scope(parent.static_limits(), None)
                .map_err(|error| FileServiceError::Io(error.into_io()))?,
        );
        let path = std::path::Path::new(&descriptor.source_path);
        // E01 still pre-admits its own parsing phase. RAW parsing is now
        // nonblocking and charges each table as its validated size is known.
        let preparation = if kind == domain::DataSourceKind::E01 {
            let parse = Resources {
                bytes: 1024 * MIB,
                metadata: 258 * MIB,
                handles: image_e01::existing_segment_paths(path, 512)?.len() as u64,
                ..Default::default()
            };
            match owner.pool().try_workspace(parse, &AtomicBool::new(false)) {
                Ok(preparation) => Some(preparation),
                Err(ResourceError::Busy | ResourceError::Limit { .. }) => return Ok(None),
                Err(error) => return Err(FileServiceError::Io(error.into_io())),
            }
        } else {
            None
        };
        let factory = match crate::source_runtime::open_factory_in_pool(
            path,
            &kind,
            &AtomicBool::new(false),
            None,
            preparation
                .as_ref()
                .map_or_else(|| owner.pool(), Workspace::pool),
        ) {
            Ok(factory) => factory,
            Err(error) if optional_resource_shortage(&error) => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        // Metadata keeps its actual permit. Retire only the preparation floor;
        // reader admissions below receive a fresh live unit route.
        drop(preparation);
        let caps = factory.capabilities();
        if !caps.independent_cursor || !caps.stable_snapshot || caps.max_concurrent_readers < 2 {
            return Ok(None);
        }
        let workers = requested
            .min(caps.max_concurrent_readers)
            .min(as_usize(owner.pool().available().cpu));
        if workers < 2 {
            return Ok(None);
        }
        self.open_parallel_unit(descriptor, candidate, factory, owner, workers)
    }

    fn open_parallel_unit(
        &mut self,
        descriptor: &PreviewDescriptor,
        candidate: &crate::file_service::viewer::PreviewPartitionCandidate,
        factory: evidence_core::SharedReaderFactory,
        owner: Arc<Workspace>,
        workers: usize,
    ) -> Result<Option<ParallelSourceReaders>, FileServiceError> {
        let Some((workers, unit)) =
            admit_parallel_unit(&owner.pool(), factory.reader_memory_bound(), workers)?
        else {
            return Ok(None);
        };
        let unit = Arc::new(unit);
        let max_in_flight = workers * CHUNKS_PER_LANE;
        factory.bind_reader_scope(Arc::new(source_kernel::source_runtime::WorkspaceAdmission(
            unit.pool(),
        )));
        let Some(readers) = collect_parallel_readers(workers, || {
            let block = factory.try_open_reader_with_cancel(&AtomicBool::new(false))?;
            let block = self.read_scope.wrap_for_bounded_read(block)?;
            let window = evidence_core::PartitionWindowReader::new(
                block,
                candidate.offset,
                candidate.length,
            )?;
            let filesystem = fs_ntfs::NtfsReader::open(Box::new(window), 0)?;
            let Some(reader) = open_ntfs_descriptor_stream(filesystem, descriptor, candidate)?
            else {
                return Ok(None);
            };
            let reader = self.wrap_parallel_reader(Box::new(reader))?;
            Ok(Some(Box::new(AdmittedParallelReader {
                inner: reader,
                _unit: unit.clone(),
                _owner: owner.clone(),
            })
                as Box<dyn evidence_core::ReadSeek + Send>))
        })?
        else {
            return Ok(None);
        };
        Ok(Some(ParallelSourceReaders {
            readers,
            chunk_bytes: PARALLEL_EXTRACTION_CHUNK_BYTES,
            max_in_flight,
            _allocation: unit,
        }))
    }
}

fn admit_parallel_unit(
    pool: &ResourcePool,
    reader_bytes: u64,
    workers: usize,
) -> io::Result<Option<(usize, Workspace)>> {
    let available = pool.available();
    let one = parallel_unit_resources(reader_bytes, 1, CHUNKS_PER_LANE)?;
    let bytes_per_lane = one.bytes - 64 * 1024;
    let affordable = as_usize(available.bytes.saturating_sub(64 * 1024) / bytes_per_lane)
        .min(as_usize(available.handles / one.handles))
        .min(as_usize(available.readers))
        .min(as_usize(available.cpu));
    for lanes in (2..=workers.min(affordable)).rev() {
        let request = parallel_unit_resources(reader_bytes, lanes, lanes * CHUNKS_PER_LANE)?;
        match pool.try_workspace(request, &AtomicBool::new(false)) {
            Ok(unit) => return Ok(Some((lanes, unit))),
            Err(ResourceError::Busy | ResourceError::Limit { .. }) => continue,
            Err(error) => return Err(error.into_io()),
        }
    }
    Ok(None)
}

fn collect_parallel_readers(
    workers: usize,
    mut open: impl FnMut() -> Result<Option<ParallelReader>, FileServiceError>,
) -> Result<Option<Vec<ParallelReader>>, FileServiceError> {
    let mut readers = Vec::with_capacity(workers);
    for _ in 0..workers {
        match open() {
            Ok(Some(reader)) => readers.push(reader),
            Ok(None) => return Ok(None),
            Err(error) if optional_resource_shortage(&error) => return Ok(None),
            Err(error) => return Err(error),
        }
    }
    Ok(Some(readers))
}

fn optional_resource_shortage(error: &(dyn std::error::Error + 'static)) -> bool {
    matches!(
        ResourceError::find(error),
        Some(ResourceError::Busy | ResourceError::Limit { .. })
    )
}

fn supports_parallel_domain(probe: impl FnOnce() -> io::Result<bool>) -> io::Result<bool> {
    match probe() {
        Err(error) if optional_resource_shortage(&error) => Ok(false),
        result => result,
    }
}

fn parallel_unit_resources(
    reader_bytes: u64,
    workers: usize,
    window: usize,
) -> io::Result<Resources> {
    let bytes = reader_bytes
        .checked_add(FILESYSTEM_READER_ESTIMATE)
        .and_then(|bytes| bytes.checked_mul(workers as u64))
        .and_then(|bytes| {
            bytes.checked_add((PARALLEL_EXTRACTION_CHUNK_BYTES as u64).checked_mul(window as u64)?)
        })
        .and_then(|bytes| bytes.checked_add(64 * 1024))
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "parallel extraction allocation overflow",
            )
        })?;
    Ok(Resources {
        bytes,
        readers: workers as u64,
        handles: 512 * workers as u64,
        ..Default::default()
    })
}

struct AdmittedParallelReader {
    inner: Box<dyn evidence_core::ReadSeek + Send>,
    _unit: Arc<Workspace>,
    _owner: Arc<Workspace>,
}
impl Read for AdmittedParallelReader {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        self.inner.read(bytes)
    }
}
impl Seek for AdmittedParallelReader {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.inner.seek(position)
    }
}

fn chunk_lanes(size: u64) -> usize {
    as_usize(size.div_ceil(PARALLEL_EXTRACTION_CHUNK_BYTES as u64) / CHUNKS_PER_LANE as u64)
}

fn as_usize(value: u64) -> usize {
    usize::try_from(value).unwrap_or(usize::MAX)
}

#[cfg(test)]
#[path = "../../../tests/unit/file_service/source_read/parallel.rs"]
mod tests;

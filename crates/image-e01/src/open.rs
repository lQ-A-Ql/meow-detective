use crate::{
    build_segment_path,
    geometry::{find_geometry, E01Geometry},
    open_limits::{OpenBudget, MAX_METADATA_BYTES, MAX_SEGMENTS},
    paged_index::PagedIndex,
    sections::{self, SegmentSections},
    E01Reader,
};
use evidence_core::ReaderInfo;
use std::{fs::File, io, path::Path, sync::atomic::AtomicBool};

/// Memory and handles held by one phase of opening an E01, before publication.
pub struct OpenReservation {
    pub bytes: u64,
    pub metadata: u64,
    pub handles: u64,
}

impl E01Reader {
    pub fn open(path: &Path) -> io::Result<Self> {
        Self::open_with_segment_limit(path, MAX_SEGMENTS)
    }
    /// Reject segment growth before opening more handles than the caller reserved.
    pub fn open_with_segment_limit(path: &Path, max_segments: u32) -> io::Result<Self> {
        Self::open_with_segment_limit_cancellable(path, max_segments, None)
    }
    /// Validate metadata with bounded allocations and a cancellable section/table walk.
    pub fn open_with_segment_limit_cancellable(
        path: &Path,
        max_segments: u32,
        cancel: Option<&AtomicBool>,
    ) -> io::Result<Self> {
        Self::open_reserved(path, max_segments, cancel, |_| Ok(())).map(|(reader, (), ())| reader)
    }

    /// Acquire each phase before allocating. Return the index reservation with
    /// the plan so its owner can retain only the final metadata charge.
    pub fn open_admitted_plan<T>(
        path: &Path,
        max_segments: u32,
        cancel: Option<&AtomicBool>,
        reserve: impl FnMut(OpenReservation) -> io::Result<T>,
    ) -> io::Result<(crate::E01OpenPlan, T)> {
        let (reader, index, _inventory) = Self::open_reserved(path, max_segments, cancel, reserve)?;
        Ok((reader.open_plan()?, index))
    }

    fn open_reserved<T>(
        path: &Path,
        max_segments: u32,
        cancel: Option<&AtomicBool>,
        mut reserve: impl FnMut(OpenReservation) -> io::Result<T>,
    ) -> io::Result<(Self, T, T)> {
        sections::cancelled(cancel)?;
        let max_segments = max_segments.min(MAX_SEGMENTS);
        // SectionSpan storage, amortized Vec capacity and short section names
        // are bounded by the inventory's validated descriptor count.
        let inventory_reservation = reserve(OpenReservation {
            bytes: (crate::open_limits::MAX_SECTIONS
                * (3 * std::mem::size_of::<sections::SectionSpan>() + 96)
                + 1024 * 1024) as u64,
            metadata: 0,
            handles: u64::from(max_segments),
        })?;
        let mut files = open_segment_files(path, max_segments)?;
        let inventory = sections::inventory(&mut files, cancel)?;
        let geometry = {
            let bytes = geometry_bytes(&inventory)?;
            let _geometry_reservation = reserve(OpenReservation {
                bytes,
                metadata: 0,
                handles: 0,
            })?;
            geometry(&mut files, &inventory)?
        };
        let total_bytes = geometry.total_bytes()?;
        let expected = total_bytes.div_ceil(geometry.chunk_bytes()?);
        let index_reservation = reserve(index_reservation(path, &inventory))?;
        let index = paged_index(&mut files, &inventory, expected, cancel)?;
        for (file, segment) in files.iter().zip(&inventory) {
            let metadata = file.metadata()?;
            if (metadata.len(), metadata.modified()?) != (segment.file_len, segment.modified) {
                return Err(sections::invalid("E01 segment changed while planning"));
            }
        }
        Ok((
            Self::from_parts(
                ReaderInfo {
                    path: path.to_path_buf(),
                    size: total_bytes,
                    kind: "e01".into(),
                },
                total_bytes,
                geometry.sectors_per_chunk,
                geometry.bytes_per_sector,
                index,
                files,
            ),
            index_reservation,
            inventory_reservation,
        ))
    }
}

fn geometry_bytes(segments: &[SegmentSections]) -> io::Result<u64> {
    let mut budget = OpenBudget::default();
    let mut sections = 0;
    for segment in segments {
        for section in segment
            .sections
            .iter()
            .filter(|s| s.kind == "volume" || s.kind.starts_with("disk"))
        {
            let (_, size) = section.content_range(segment.file_len)?;
            budget.content(usize::try_from(size).map_err(|_| crate::open_limits::limit())?)?;
            sections += 1;
        }
    }
    Ok((budget.content + sections * (3 * std::mem::size_of::<(String, Vec<u8>)>() + 96)) as u64)
}

fn index_reservation(path: &Path, segments: &[SegmentSections]) -> OpenReservation {
    use crate::paged_index::{TableSpan, CACHE_BYTES, PAGE_BYTES, PAGE_ENTRIES};
    let mut pages = 0u64;
    let mut tables = 0u64;
    for segment in segments {
        for section in segment
            .sections
            .iter()
            .filter(|s| matches!(s.kind.as_str(), "table" | "table2"))
        {
            // A rejected descriptor cannot allocate. Count both table series
            // because validation may try the mirror after the primary fails.
            if let Ok((_, bytes)) = section.content_range(segment.file_len) {
                let entries = (bytes.saturating_sub(28) / 4).min(u64::from(u32::MAX));
                pages += entries.div_ceil(PAGE_ENTRIES);
                tables += 1;
            }
        }
    }
    let cache_pages = pages.min((CACHE_BYTES / PAGE_BYTES) as u64);
    let cache = cache_pages * (PAGE_BYTES as u64 + 128);
    let checksums = (3 * pages + 4 * tables) * 32;
    let table_vecs = 6 * tables * std::mem::size_of::<TableSpan>() as u64;
    let overhead =
        (2 * segments.len() as u64 + 4) * (2 * path.as_os_str().len() as u64 + 256) + 1024 * 1024;
    OpenReservation {
        bytes: cache + checksums + table_vecs + overhead,
        metadata: cache + checksums + table_vecs + overhead,
        handles: 0,
    }
}

fn open_segment_files(path: &Path, max_segments: u32) -> io::Result<Vec<File>> {
    let mut files = Vec::new();
    for segment in 1..=max_segments {
        match File::open(build_segment_path(path, segment)) {
            Ok(file) => files.push(file),
            Err(error) if error.kind() == io::ErrorKind::NotFound => break,
            Err(error) => return Err(error),
        }
    }
    if build_segment_path(path, max_segments + 1).try_exists()? {
        return Err(crate::open_limits::limit());
    }
    if files.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "no E01 segments found",
        ));
    }
    Ok(files)
}

fn geometry(files: &mut [File], segments: &[SegmentSections]) -> io::Result<E01Geometry> {
    let mut views = Vec::new();
    let mut budget = OpenBudget::default();
    for (file, segment) in files.iter_mut().zip(segments) {
        for section in segment
            .sections
            .iter()
            .filter(|s| s.kind == "volume" || s.kind.starts_with("disk"))
        {
            let (_, size) = section.content_range(segment.file_len)?;
            budget.content(usize::try_from(size).map_err(|_| crate::open_limits::limit())?)?;
            views.push((
                section.kind.clone(),
                section.read_content(file, segment.file_len)?,
            ));
        }
    }
    find_geometry(&views)
}

fn paged_index(
    files: &mut [File],
    segments: &[SegmentSections],
    expected: u64,
    cancel: Option<&AtomicBool>,
) -> io::Result<PagedIndex> {
    let mut tables = Vec::new();
    let mut chunks = 0u64;
    let mut metadata = crate::paged_index::CACHE_BYTES;
    for (file, segment) in files.iter_mut().zip(segments) {
        let validated = crate::table_validation::validate_segment(file, segment, chunks, cancel)?;
        for table in &validated {
            chunks = chunks
                .checked_add(table.count)
                .ok_or_else(crate::open_limits::limit)?;
            metadata = metadata.saturating_add(
                std::mem::size_of_val(table) + table.page_checksums.capacity() * 32,
            );
        }
        if metadata > MAX_METADATA_BYTES {
            return Err(crate::open_limits::limit());
        }
        tables.extend(validated);
    }
    PagedIndex::new(tables, expected)
}

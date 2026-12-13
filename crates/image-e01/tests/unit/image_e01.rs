use super::*;
use crate::geometry::{find_geometry, V1_TABLE_HEADER_SIZE};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

#[test]
fn bounded_mutation_smoke_e01_table_geometry_and_open_limits() {
    for seed in 0..256usize {
        let mut disk = vec![0u8; 32];
        disk[8..12].copy_from_slice(&(seed as u32).to_le_bytes());
        disk[12..16].copy_from_slice(&u32::MAX.wrapping_sub(seed as u32).to_le_bytes());
        disk[16..24].copy_from_slice(&u64::MAX.to_le_bytes());
        let _ = find_geometry(&[("disk".into(), disk)]);
    }
    assert!(crate::open_limits::OpenBudget::default()
        .content(usize::MAX)
        .is_err());
}

impl E01Reader {
    fn cached_chunk_indices_for_test(&self) -> Vec<u64> {
        self.chunk_cache_order.iter().copied().collect()
    }

    fn cache_bytes_for_test(&self) -> usize {
        self.chunk_cache_bytes
    }
}

#[test]
fn test_build_segment_path_first() {
    let path = Path::new("/data/image.E01");
    let seg = build_segment_path(path, 1);
    assert_eq!(seg, Path::new("/data/image.E01"));
}

#[test]
fn test_build_segment_path_second() {
    let path = Path::new("/data/image.E01");
    let seg = build_segment_path(path, 2);
    assert_eq!(seg, Path::new("/data/image.E02"));
}

#[test]
fn test_build_segment_path_third() {
    let path = Path::new("/data/image.E01");
    let seg = build_segment_path(path, 3);
    assert_eq!(seg, Path::new("/data/image.E03"));
}

#[test]
fn test_build_segment_path_lowercase() {
    let path = Path::new("/data/image.e01");
    let seg = build_segment_path(path, 2);
    assert_eq!(seg, Path::new("/data/image.E02"));
}

#[test]
fn existing_segment_paths_stop_at_the_first_missing_segment() {
    let directory = tempfile::tempdir().unwrap();
    let first = directory.path().join("image.E01");
    let second = directory.path().join("image.E02");
    std::fs::File::create(&first).unwrap();
    std::fs::File::create(&second).unwrap();

    assert_eq!(
        existing_segment_paths(&first, 8).unwrap(),
        vec![first, second]
    );
}

#[test]
fn existing_segment_paths_reject_missing_first_and_excess_segments() {
    let directory = tempfile::tempdir().unwrap();
    let first = directory.path().join("image.E01");
    assert_eq!(
        existing_segment_paths(&first, 8).unwrap_err().kind(),
        io::ErrorKind::NotFound
    );
    for index in 1..=3 {
        std::fs::File::create(crate::segment_path(&first, index)).unwrap();
    }
    assert_eq!(
        existing_segment_paths(&first, 2).unwrap_err().kind(),
        io::ErrorKind::InvalidData
    );
}

#[test]
fn test_section_descriptor_size() {
    assert_eq!(SECTION_DESCRIPTOR_SIZE, 76);
}

#[test]
fn test_v1_table_header_size() {
    assert_eq!(crate::geometry::V1_TABLE_HEADER_SIZE, 24);
}

#[test]
fn large_compressed_disk_geometry_is_not_rejected_by_segment_size_ratio() {
    let mut disk = vec![0u8; 32];
    disk[8..12].copy_from_slice(&64u32.to_le_bytes());
    disk[12..16].copy_from_slice(&512u32.to_le_bytes());
    disk[16..24].copy_from_slice(&268_435_456u64.to_le_bytes());
    let sections = vec![("disk".to_string(), disk)];

    let geometry = find_geometry(&sections).unwrap();

    assert_eq!(geometry.sector_count, 268_435_456);
    assert_eq!(geometry.sectors_per_chunk, 64);
    assert_eq!(geometry.bytes_per_sector, 512);
    assert_eq!(geometry.total_bytes().unwrap(), 137_438_953_472);
}

#[test]
fn encase_volume_geometry_uses_chunk_sectors_at_offset_eight() {
    let mut volume = vec![0u8; 32];
    volume[8..12].copy_from_slice(&64u32.to_le_bytes());
    volume[12..16].copy_from_slice(&512u32.to_le_bytes());
    volume[16..24].copy_from_slice(&419_430_400u64.to_le_bytes());

    let geometry = find_geometry(&[("volume".to_string(), volume)]).unwrap();

    assert_eq!(geometry.sectors_per_chunk, 64);
    assert_eq!(geometry.bytes_per_sector, 512);
    assert_eq!(geometry.chunk_bytes().unwrap(), 32 * 1024);
    assert_eq!(geometry.total_bytes().unwrap(), 200 * 1024 * 1024 * 1024);
}

#[test]
fn non_enumerated_sector_size_is_accepted_when_bounded() {
    let mut volume = vec![0u8; 32];
    volume[8..12].copy_from_slice(&64u32.to_le_bytes());
    volume[12..16].copy_from_slice(&520u32.to_le_bytes());
    volume[16..24].copy_from_slice(&1024u64.to_le_bytes());

    let geometry = find_geometry(&[("volume".to_string(), volume)]).unwrap();

    assert_eq!(geometry.bytes_per_sector, 520);
    assert_eq!(geometry.chunk_bytes().unwrap(), 64 * 520);
}

#[test]
fn zero_sector_size_is_rejected_instead_of_guessed() {
    let mut volume = vec![0u8; 32];
    volume[8..12].copy_from_slice(&64u32.to_le_bytes());
    volume[16..24].copy_from_slice(&1024u64.to_le_bytes());

    let error = find_geometry(&[("volume".to_string(), volume)]).unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    assert!(error.to_string().contains("invalid sector size 0"));
}

#[test]
fn oversized_chunk_geometry_is_rejected() {
    let mut volume = vec![0u8; 32];
    volume[8..12].copy_from_slice(&32_769u32.to_le_bytes());
    volume[12..16].copy_from_slice(&4096u32.to_le_bytes());
    volume[16..24].copy_from_slice(&32_769u64.to_le_bytes());

    let error = find_geometry(&[("volume".to_string(), volume)]).unwrap_err();

    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    assert!(error.to_string().contains("above the 134217728 byte limit"));
}

#[test]
fn sequential_reads_populate_bounded_neighbor_cache() {
    let dir = std::env::temp_dir().join("e01_cache_prefetch");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("cache.E01");
    write_multichunk_e01(&path, 6).unwrap();

    let mut reader = E01Reader::open(&path).unwrap();
    let chunk_bytes = reader.chunk_size_bytes() as usize;
    let mut buf = vec![0u8; chunk_bytes + 1];
    reader.read_exact(&mut buf).unwrap();

    let cached = reader.cached_chunk_indices_for_test();
    assert!(cached.contains(&0));
    assert!(cached.contains(&1));
    assert!(cached.contains(&2));
    assert!(cached.contains(&3));
    assert!(reader.cache_bytes_for_test() <= crate::reader::SEQUENTIAL_CACHE_MAX_BYTES);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn absolute_reads_keep_sequential_prefetch_when_offsets_are_contiguous() {
    let dir = std::env::temp_dir().join("e01_cache_absolute_reads");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("cache.E01");
    write_multichunk_e01(&path, 6).unwrap();

    let mut reader = E01Reader::open(&path).unwrap();
    let chunk_bytes = reader.chunk_size_bytes() as usize;
    let mut first = vec![0u8; chunk_bytes];
    let mut second = vec![0u8; chunk_bytes];
    reader.read_exact_at(0, &mut first).unwrap();
    reader
        .read_exact_at(chunk_bytes as u64, &mut second)
        .unwrap();

    let cached = reader.cached_chunk_indices_for_test();
    assert!(cached.contains(&0));
    assert!(cached.contains(&1));
    assert!(cached.contains(&2));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn seek_resets_sequential_prefetch_hint() {
    let dir = std::env::temp_dir().join("e01_cache_seek_reset");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("cache.E01");
    write_multichunk_e01(&path, 6).unwrap();

    let mut reader = E01Reader::open(&path).unwrap();
    let chunk_bytes = reader.chunk_size_bytes();
    let mut byte = [0u8; 1];
    reader.read_exact(&mut byte).unwrap();
    reader.seek(SeekFrom::Start(chunk_bytes * 4)).unwrap();
    reader.read_exact(&mut byte).unwrap();

    let cached = reader.cached_chunk_indices_for_test();
    assert!(cached.contains(&0));
    assert!(cached.contains(&4));
    assert!(!cached.contains(&5));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn sequential_cache_evicts_fifo_and_retains_independent_borrowed_bytes() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("bounded.E01");
    write_multichunk_e01(&path, 4100).unwrap();
    let mut reader = E01Reader::open(&path).unwrap();
    let mut first = [0; 4];
    reader.read_exact(&mut first).unwrap();
    let borrowed = reader.chunk_cache.get(&0).unwrap().clone();
    let mut block = vec![0; 4096];
    for index in 1..4100u32 {
        reader
            .read_exact_at(u64::from(index) * 4096, &mut block)
            .unwrap();
        assert_eq!(&block[..4], &index.to_le_bytes());
    }
    assert!(!reader.chunk_cache.contains_key(&0));
    assert_eq!(&borrowed[..4], &0u32.to_le_bytes());
    assert_eq!(reader.chunk_cache.len(), reader.chunk_cache_order.len());
    assert!(reader.chunk_cache_bytes <= crate::reader::SEQUENTIAL_CACHE_MAX_BYTES);
    let mut cloned = reader.try_clone().unwrap();
    assert!(cloned.chunk_cache.is_empty());
    cloned.read_exact(&mut first).unwrap();
    assert_eq!(first, 0u32.to_le_bytes());
}

#[test]
fn cloned_reader_reads_same_data() {
    let dir = std::env::temp_dir().join("e01_clone");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("clone.E01");
    write_multichunk_e01(&path, 6).unwrap();

    let mut reader = E01Reader::open(&path).unwrap();
    let mut clone = reader.try_clone().unwrap();

    // Both should read the same data from the start.
    let chunk_bytes = reader.chunk_size_bytes() as usize;
    let mut buf1 = vec![0u8; chunk_bytes];
    let mut buf2 = vec![0u8; chunk_bytes];
    reader.read_exact(&mut buf1).unwrap();
    clone.read_exact(&mut buf2).unwrap();
    assert_eq!(buf1, buf2);

    // Seek the clone independently — should not affect the original.
    reader.seek(SeekFrom::Start(0)).unwrap();
    clone.seek(SeekFrom::Start(chunk_bytes as u64)).unwrap();
    let mut byte1 = [0u8; 1];
    let mut byte2 = [0u8; 1];
    reader.read_exact(&mut byte1).unwrap();
    clone.read_exact(&mut byte2).unwrap();
    assert_ne!(byte1, byte2); // different chunks

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cloned_readers_are_safe_for_concurrent_reads() {
    use std::sync::Arc;
    use std::thread;

    let dir = std::env::temp_dir().join(format!("image-e01-concurrent-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("concurrent.E01");
    write_multichunk_e01(&path, 8).unwrap();
    let reader = Arc::new(E01Reader::open(&path).unwrap());
    let chunk_bytes = reader.chunk_size_bytes();
    let workers = (0..8u64)
        .map(|index| {
            let reader = Arc::clone(&reader);
            thread::spawn(move || {
                let mut clone = reader.try_clone().unwrap();
                let mut buffer = vec![0u8; chunk_bytes as usize];
                clone
                    .read_exact_at(index * chunk_bytes, &mut buffer)
                    .unwrap();
                (index, buffer)
            })
        })
        .collect::<Vec<_>>();

    for worker in workers {
        let (index, buffer) = worker.join().unwrap();
        assert_eq!(&buffer[..4], &(index as u32).to_le_bytes());
        assert!(buffer[4..].iter().all(|byte| *byte == index as u8));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn compressed_chunk_length_error_contains_forensic_context() {
    let path = temporary_chunk_path("short-deflate");
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    encoder.write_all(&[0x41; 32]).unwrap();
    let compressed = encoder.finish().unwrap();
    std::fs::write(&path, &compressed).unwrap();
    let file = std::fs::File::open(&path).unwrap();
    let mut reader = reader_from_test_entries(
        evidence_core::ReaderInfo {
            path: path.clone(),
            size: 512,
            kind: "e01".to_string(),
        },
        512,
        1,
        512,
        vec![(0, 0, true, compressed.len() as u64)],
        vec![file],
    );

    let mut byte = [0u8; 1];
    let error = reader.read_exact(&mut byte).unwrap_err();
    drop(reader);
    std::fs::remove_file(path).unwrap();

    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    let message = error.to_string();
    assert!(message.contains("E01 chunk 0 codec=deflate"));
    assert!(message.contains("segment=0 offset=0"));
    assert!(message.contains("expected_decompressed_length=512"));
    assert!(message.contains("deflate output length was 32"));
}

#[test]
fn compressed_chunks_accept_bounded_alignment_padding_and_validate_the_zlib_checksum() {
    let expected = vec![0; 32768];
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    encoder.write_all(&expected).unwrap();
    let encoded = encoder.finish().unwrap();
    let mut padded = encoded.clone();
    padded.resize(encoded.len().div_ceil(16) * 16, 0xa7);
    let mut context = crate::chunk::ChunkReadContext {
        index: 1,
        segment: 0,
        offset: 0,
        stored_size: padded.len() as u64,
        expected_size: expected.len(),
        codec: "deflate",
    };
    let mut decoder = flate2::Decompress::new(true);
    assert_eq!(
        crate::chunk::decode_compressed_chunk(&mut decoder, &padded, &context).unwrap(),
        expected
    );
    padded.extend_from_slice(&[0; 16]);
    context.stored_size = padded.len() as u64;
    assert!(crate::chunk::decode_compressed_chunk(&mut decoder, &padded, &context).is_err());
    context.stored_size = encoded.len() as u64;
    let mut corrupted = encoded.clone();
    let checksum = corrupted.len() - 1;
    corrupted[checksum] ^= 1;
    assert!(crate::chunk::decode_compressed_chunk(&mut decoder, &corrupted, &context).is_err());
    assert!(
        crate::chunk::decode_compressed_chunk(&mut decoder, &encoded[..checksum], &context)
            .is_err()
    );
}

#[test]
fn uncompressed_chunk_alignment_preserves_the_data_checksum() {
    let path = temporary_chunk_path("aligned-raw");
    let expected = vec![0x41; 512];
    let mut stored = expected.clone();
    stored.extend_from_slice(&crate::checksum::adler32(&expected).to_le_bytes());
    stored.resize(stored.len().div_ceil(16) * 16, 0xa7);
    std::fs::write(&path, &stored).unwrap();
    let context = crate::chunk::ChunkReadContext {
        index: 1,
        segment: 0,
        offset: 0,
        stored_size: stored.len() as u64,
        expected_size: expected.len(),
        codec: "raw",
    };
    assert_eq!(
        crate::chunk::read_uncompressed_chunk(&mut std::fs::File::open(&path).unwrap(), &context)
            .unwrap(),
        expected
    );
    stored[512] ^= 1;
    std::fs::write(&path, &stored).unwrap();
    assert!(crate::chunk::read_uncompressed_chunk(
        &mut std::fs::File::open(&path).unwrap(),
        &context
    )
    .is_err());
    std::fs::remove_file(path).unwrap();
}

#[test]
fn source_chunk_short_read_is_distinct_from_decode_failure() {
    let path = temporary_chunk_path("source-short-read");
    std::fs::write(&path, [0x42; 4]).unwrap();
    let file = std::fs::File::open(&path).unwrap();
    let mut reader = reader_from_test_entries(
        evidence_core::ReaderInfo {
            path: path.clone(),
            size: 512,
            kind: "e01".to_string(),
        },
        512,
        1,
        512,
        vec![(0, 0, false, 512)],
        vec![file],
    );

    let mut byte = [0u8; 1];
    let error = reader.read_exact(&mut byte).unwrap_err();
    drop(reader);
    std::fs::remove_file(path).unwrap();

    assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
    let message = error.to_string();
    assert!(message.contains("E01 chunk 0 codec=raw"));
    assert!(message.contains("stored_length=512"));
    assert!(message.contains("stored range ends at 512, beyond segment length 8"));
}

#[test]
fn final_compressed_chunk_uses_remaining_logical_length() {
    let path = temporary_chunk_path("partial-final-deflate");
    let expected = vec![0x43; 512];
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    encoder.write_all(&expected).unwrap();
    let compressed = encoder.finish().unwrap();
    std::fs::write(&path, &compressed).unwrap();
    let file = std::fs::File::open(&path).unwrap();
    let mut reader = reader_from_test_entries(
        evidence_core::ReaderInfo {
            path: path.clone(),
            size: 512,
            kind: "e01".to_string(),
        },
        512,
        64,
        512,
        vec![(0, 0, true, compressed.len() as u64)],
        vec![file],
    );

    let mut actual = Vec::new();
    reader.read_to_end(&mut actual).unwrap();
    drop(reader);
    std::fs::remove_file(path).unwrap();

    assert_eq!(actual, expected);
}

#[test]
fn invalid_raw_chunk_length_is_reported() {
    let path = temporary_chunk_path("invalid-raw-length");
    std::fs::write(&path, [0x44; 513]).unwrap();
    let file = std::fs::File::open(&path).unwrap();
    let mut reader = reader_from_test_entries(
        evidence_core::ReaderInfo {
            path: path.clone(),
            size: 512,
            kind: "e01".to_string(),
        },
        512,
        1,
        512,
        vec![(0, 0, false, 513)],
        vec![file],
    );

    let mut byte = [0u8; 1];
    let error = reader.read_exact(&mut byte).unwrap_err();
    drop(reader);
    std::fs::remove_file(path).unwrap();

    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    assert!(error
        .to_string()
        .contains("raw stored length must be 512 bytes"));
}

fn temporary_chunk_path(label: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("image-e01-{label}-{}.bin", std::process::id()))
}

fn write_multichunk_e01(path: &Path, chunk_count: u32) -> io::Result<()> {
    let chunk_sectors: u32 = 8;
    let sectors = chunk_count as u64 * chunk_sectors as u64;
    let chunk_bytes = (chunk_sectors * 512) as usize;

    let mut f = std::fs::File::create(path)?;
    f.write_all(b"EVF\t\r\n\x01\x00\x00\x01\x00\x01\x00")?;

    let mut vol = vec![0u8; 36];
    vol[8..12].copy_from_slice(&chunk_sectors.to_le_bytes());
    vol[12..16].copy_from_slice(&512u32.to_le_bytes());
    vol[16..24].copy_from_slice(&sectors.to_le_bytes());

    let volume_desc_offset = 13u64;
    let table_desc_offset = volume_desc_offset + SECTION_DESCRIPTOR_SIZE + vol.len() as u64;
    let table_len = V1_TABLE_HEADER_SIZE + chunk_count as usize * 4 + 4;
    let done_desc_offset = table_desc_offset + SECTION_DESCRIPTOR_SIZE + table_len as u64;
    let chunk0_offset = done_desc_offset + SECTION_DESCRIPTOR_SIZE;

    f.write_all(&test_section_desc(
        "volume",
        table_desc_offset,
        SECTION_DESCRIPTOR_SIZE + vol.len() as u64,
    ))?;
    f.write_all(&vol)?;

    let mut table = vec![0u8; table_len];
    table[0..4].copy_from_slice(&chunk_count.to_le_bytes());
    table[8..16].copy_from_slice(&chunk0_offset.to_le_bytes());
    for idx in 0..chunk_count as usize {
        let rel = (idx * chunk_bytes) as u32;
        let pos = V1_TABLE_HEADER_SIZE + idx * 4;
        table[pos..pos + 4].copy_from_slice(&rel.to_le_bytes());
    }
    f.write_all(&test_section_desc(
        "table",
        done_desc_offset,
        SECTION_DESCRIPTOR_SIZE + table.len() as u64,
    ))?;
    f.write_all(&table)?;

    f.write_all(&test_section_desc("done", 0, 0))?;

    for idx in 0..chunk_count {
        let mut chunk = vec![idx as u8; chunk_bytes];
        chunk[0..4].copy_from_slice(&idx.to_le_bytes());
        f.write_all(&chunk)?;
    }
    f.flush()?;
    drop(f);
    testing::ewf::finalize_synthetic_e01(path)
}

fn test_section_desc(stype: &str, next: u64, size: u64) -> [u8; 76] {
    let mut desc = [0u8; 76];
    let bytes = stype.as_bytes();
    desc[0..bytes.len().min(16)].copy_from_slice(&bytes[..bytes.len().min(16)]);
    desc[16..24].copy_from_slice(&next.to_le_bytes());
    desc[24..32].copy_from_slice(&size.to_le_bytes());
    desc
}

#[test]
fn open_plan_shares_chunk_table_and_reads_across_independent_segment_handles() {
    let directory = temporary_chunk_path("open-plan-segments").with_extension("");
    std::fs::create_dir_all(&directory).unwrap();
    let first_path = directory.join("source.E01");
    let second_path = directory.join("source.E02");
    std::fs::write(&first_path, vec![0x11; 512]).unwrap();
    std::fs::write(&second_path, vec![0x22; 512]).unwrap();
    let reader = reader_from_test_entries(
        evidence_core::ReaderInfo {
            path: first_path.clone(),
            size: 1024,
            kind: "e01".into(),
        },
        1024,
        1,
        512,
        vec![(0, 0, false, 512), (1, 0, false, 512)],
        vec![
            std::fs::File::open(&first_path).unwrap(),
            std::fs::File::open(&second_path).unwrap(),
        ],
    );
    let active = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let plan = reader.open_plan().unwrap().with_resources(
        std::sync::Arc::new(()),
        std::sync::Arc::new(CountingAdmission(active.clone())),
    );
    assert_eq!(plan.segment_count(), 2);
    let first = plan.open_reader().unwrap();
    let second = plan.open_reader().unwrap();
    let third = first.re_open(&first_path).unwrap();
    assert_eq!(active.load(std::sync::atomic::Ordering::Acquire), 3);
    drop(third);
    assert!(std::sync::Arc::ptr_eq(
        &first.chunk_table,
        &second.chunk_table
    ));
    std::thread::scope(|scope| {
        for mut reader in [first, second] {
            scope.spawn(move || {
                for _ in 0..100 {
                    let mut bytes = [0; 24];
                    reader.seek(SeekFrom::Start(500)).unwrap();
                    reader.read_exact(&mut bytes).unwrap();
                    assert_eq!(&bytes[..12], &[0x11; 12]);
                    assert_eq!(&bytes[12..], &[0x22; 12]);
                }
            });
        }
    });
    assert_eq!(active.load(std::sync::atomic::Ordering::Acquire), 0);
    let third_path = directory.join("source.E03");
    std::fs::write(&third_path, [0]).unwrap();
    assert!(plan.open_reader().is_err());
    std::fs::remove_file(&third_path).unwrap();
    std::fs::remove_file(&second_path).unwrap();
    assert!(plan.open_reader().is_err());
    assert_eq!(active.load(std::sync::atomic::Ordering::Acquire), 0);
    std::fs::remove_file(&first_path).unwrap();
    std::fs::remove_dir(&directory).unwrap();
}

struct CountingAdmission(std::sync::Arc<std::sync::atomic::AtomicUsize>);
struct CountingHold(std::sync::Arc<std::sync::atomic::AtomicUsize>);
impl Drop for CountingHold {
    fn drop(&mut self) {
        self.0.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
    }
}
impl evidence_core::reader::ReaderAdmission for CountingAdmission {
    fn acquire(&self) -> io::Result<std::sync::Arc<dyn evidence_core::reader::ReaderResourceHold>> {
        self.0.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        Ok(std::sync::Arc::new(CountingHold(self.0.clone())))
    }
}
#[test]
fn aggregate_section_content_and_count_have_separate_finite_limits() {
    use crate::open_limits::*;
    let mut budget = OpenBudget::default();
    budget.content(MAX_SECTION_BYTES).unwrap();
    assert_eq!(
        budget.content(1).unwrap_err().kind(),
        io::ErrorKind::OutOfMemory
    );
    let mut budget = OpenBudget {
        sections: MAX_SECTIONS,
        content: 0,
    };
    assert_eq!(
        budget.section().unwrap_err().kind(),
        io::ErrorKind::OutOfMemory
    );
}

#[test]
fn bounded_open_refuses_segment_growth_before_parsing_any_segment() {
    let directory = temporary_chunk_path("segment-limit").with_extension("");
    std::fs::create_dir_all(&directory).unwrap();
    let path = directory.join("source.E01");
    std::fs::write(&path, [0; 13]).unwrap();
    std::fs::write(directory.join("source.E02"), [0; 13]).unwrap();
    assert_eq!(
        E01Reader::open_with_segment_limit(&path, 1)
            .err()
            .unwrap()
            .kind(),
        io::ErrorKind::OutOfMemory
    );
    std::fs::remove_file(&path).unwrap();
    std::fs::remove_file(directory.join("source.E02")).unwrap();
    std::fs::remove_dir(directory).unwrap();
}

#[test]
fn mirrored_tables_for_a_256_gib_image_fit_the_metadata_section_budget() {
    let mut budget = crate::open_limits::OpenBudget::default();
    // 8,388,608 chunk offsets per mirrored table, 513 table headers each,
    // and the geometry section: the real format crosses 64 MiB of headers.
    budget.content(33_568_796).unwrap();
    budget.content(33_568_796).unwrap();
    budget.content(1052).unwrap();
    assert!(budget.content > 64 * 1024 * 1024);
}

fn reader_from_test_entries(
    info: evidence_core::ReaderInfo,
    total: u64,
    sectors: u32,
    bps: u32,
    entries: Vec<(usize, u64, bool, u64)>,
    files: Vec<std::fs::File>,
) -> E01Reader {
    use crate::paged_index::{PagedIndex, TableSpan};
    let mut tables = Vec::new();
    for (index, (segment, offset, compressed, size)) in entries.into_iter().enumerate() {
        let path = build_segment_path(&info.path, segment as u32 + 1);
        let mut writer = std::fs::OpenOptions::new().append(true).open(path).unwrap();
        let entries_offset = writer.seek(SeekFrom::End(0)).unwrap();
        let raw = (offset as u32 | if compressed { 0x8000_0000 } else { 0 }).to_le_bytes();
        writer.write_all(&raw).unwrap();
        tables.push(TableSpan {
            first_chunk: index as u64,
            count: 1,
            segment,
            base: 0,
            entries_offset,
            last_end: offset + size,
            max_stored: size,
            mirrored: false,
            page_checksums: vec![crate::checksum::page_digest(&raw)],
        });
    }
    let expected = tables.len() as u64;
    E01Reader::from_parts(
        info,
        total,
        sectors,
        bps,
        PagedIndex::new(tables, expected).unwrap(),
        files,
    )
}

#[test]
fn native_scan_has_no_speculative_reads_and_reuses_decoder_after_checksum_error() {
    use evidence_core::EvidenceReader;
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small/e01/tiny.E01");
    let mut reader = E01Reader::open(&fixture).unwrap();
    reader.configure_content_scan();
    let chunk_size = reader.chunk_size_bytes();
    let mut bytes = vec![0; chunk_size as usize];
    reader.read_exact(&mut bytes).unwrap();
    assert_eq!(reader.read_metrics().stored_reads, 1);
    let mut encoded = Vec::new();
    let mut encoder = flate2::write::ZlibEncoder::new(&mut encoded, flate2::Compression::default());
    encoder.write_all(&bytes).unwrap();
    encoder.finish().unwrap();
    let context = crate::chunk::ChunkReadContext {
        index: 0,
        segment: 0,
        offset: 0,
        stored_size: encoded.len() as u64,
        expected_size: bytes.len(),
        codec: "deflate",
    };
    let mut decoder = flate2::Decompress::new(true);
    let last = encoded.len() - 1;
    encoded[last] ^= 0x80;
    assert!(crate::chunk::decode_compressed_chunk(&mut decoder, &encoded, &context).is_err());
    encoded[last] ^= 0x80;
    assert_eq!(
        crate::chunk::decode_compressed_chunk(&mut decoder, &encoded, &context).unwrap(),
        bytes
    );
}

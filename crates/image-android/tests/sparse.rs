use std::io::{Cursor, Read, Seek, SeekFrom, Write};

use image_android::{
    AndroidSparseReader, SparseImage, SparseImageError, MAX_SPARSE_METADATA_BYTES,
    SPARSE_CRC32_CHUNK, SPARSE_DONT_CARE_CHUNK, SPARSE_FILL_CHUNK, SPARSE_MAGIC, SPARSE_RAW_CHUNK,
};
use tempfile::NamedTempFile;

const BLOCK_SIZE: u32 = 4;

#[test]
fn parses_and_reads_all_data_chunk_kinds() {
    let bytes = sparse_image(
        &[
            raw_chunk(b"ABCD"),
            fill_chunk(2, *b"XYZ!"),
            dont_care_chunk(1),
            crc_chunk(0x1234_5678),
        ],
        4,
    );
    let mut source = Cursor::new(bytes);
    let image =
        SparseImage::parse(&mut source, MAX_SPARSE_METADATA_BYTES).expect("valid sparse image");
    assert_eq!(image.logical_size(), 16);
    assert_eq!(image.chunks().len(), 3);
    assert_eq!(image.checksums()[0].value, 0x1234_5678);

    let file = write_temp(&sparse_image(
        &[
            raw_chunk(b"ABCD"),
            fill_chunk(2, *b"XYZ!"),
            dont_care_chunk(100),
        ],
        103,
    ));
    let mut reader = AndroidSparseReader::open(file.path()).expect("open sparse reader");
    let mut output = [0u8; 16];
    reader.read_exact(&mut output).expect("read logical image");
    assert_eq!(&output[..4], b"ABCD");
    assert_eq!(&output[4..12], b"XYZ!XYZ!");
    assert_eq!(&output[12..], &[0, 0, 0, 0]);
}

#[test]
fn range_reads_cross_chunk_boundaries_without_expanding_source() {
    let file = write_temp(&sparse_image(
        &[
            raw_chunk(b"ABCD"),
            fill_chunk(2, *b"1234"),
            dont_care_chunk(100),
        ],
        103,
    ));
    let source_size = file.as_file().metadata().expect("metadata").len();
    let mut reader = AndroidSparseReader::open(file.path()).expect("open sparse reader");
    let mut output = [0u8; 8];
    reader.read_range(2, &mut output).expect("range read");
    assert_eq!(&output, b"CD123412");
    assert!(source_size < reader.logical_size());
    reader
        .seek(SeekFrom::Start(reader.logical_size() - 2))
        .expect("seek");
    let mut tail = [0u8; 4];
    assert_eq!(reader.read(&mut tail).expect("tail read"), 2);
    assert_eq!(&tail[..2], &[0, 0]);
}

#[test]
fn rejects_bad_magic_and_chunk_length() {
    let mut bad_magic = sparse_image(&[raw_chunk(b"ABCD")], 1);
    bad_magic[0] = 0;
    assert!(matches!(
        SparseImage::parse(&mut Cursor::new(bad_magic), MAX_SPARSE_METADATA_BYTES),
        Err(SparseImageError::InvalidHeader(_))
    ));

    let mut bad_chunk = sparse_image(&[raw_chunk(b"ABCD")], 1);
    bad_chunk[36..40].copy_from_slice(&13u32.to_le_bytes());
    assert!(matches!(
        SparseImage::parse(&mut Cursor::new(bad_chunk), MAX_SPARSE_METADATA_BYTES),
        Err(SparseImageError::InvalidChunk { .. })
    ));
}

#[test]
fn mapping_budget_rejects_chunks_before_allocating_their_mapping() {
    let bytes = sparse_image(&[raw_chunk(b"ABCD")], 1);
    let error = SparseImage::parse(&mut Cursor::new(bytes), 0).expect_err("mapping exceeds budget");
    assert!(matches!(
        error,
        SparseImageError::MetadataLimit {
            required,
            limit: 0,
        } if required > 0
    ));
}

#[test]
fn rejects_chunks_that_exceed_declared_logical_blocks() {
    let bytes = sparse_image(&[raw_chunk(b"ABCD")], 0);
    let error = SparseImage::parse(&mut Cursor::new(bytes), MAX_SPARSE_METADATA_BYTES)
        .expect_err("invalid block count");
    assert!(matches!(error, SparseImageError::InvalidChunk { .. }));
}

#[test]
fn verifies_logical_crc32_and_header_checksum() {
    // zlib CRC-32 of the expanded logical image b"ABCDXYZ!XYZ!" (AOSP sparse_crc32 vector).
    let checksum = 0xa817_8db6;
    let bytes = sparse_image_with_checksum(
        &[raw_chunk(b"ABCD"), fill_chunk(2, *b"XYZ!")],
        3,
        checksum,
        checksum,
    );
    let file = write_temp(&bytes);
    let mut reader = AndroidSparseReader::open(file.path()).expect("open sparse image");
    reader.verify_integrity().expect("integrity check");
}

#[test]
fn crc32_matches_aosp_sparse_crc32_known_vectors() {
    assert_eq!(crc32(0, b""), 0);
    assert_eq!(crc32(0, b"123456789"), 0xcbf4_3926);
    assert_eq!(crc32(crc32(0, b"1234"), b"56789"), 0xcbf4_3926);
}

#[test]
fn rejects_corrupted_logical_crc32() {
    let bytes = sparse_image_with_checksum(&[raw_chunk(b"ABCD")], 1, 0, 0xdead_beef);
    let file = write_temp(&bytes);
    let mut reader = AndroidSparseReader::open(file.path()).expect("open sparse image");
    assert!(matches!(
        reader.verify_integrity(),
        Err(SparseImageError::Crc32Mismatch { .. })
    ));
}

fn raw_chunk(data: &[u8]) -> Vec<u8> {
    assert_eq!(data.len() % BLOCK_SIZE as usize, 0);
    chunk_header(
        SPARSE_RAW_CHUNK,
        (data.len() / BLOCK_SIZE as usize) as u32,
        data.len() as u32,
    )
    .into_iter()
    .chain(data.iter().copied())
    .collect()
}

fn fill_chunk(blocks: u32, pattern: [u8; 4]) -> Vec<u8> {
    chunk_header(SPARSE_FILL_CHUNK, blocks, 4)
        .into_iter()
        .chain(pattern)
        .collect()
}

fn dont_care_chunk(blocks: u32) -> Vec<u8> {
    chunk_header(SPARSE_DONT_CARE_CHUNK, blocks, 0)
}

fn crc_chunk(value: u32) -> Vec<u8> {
    chunk_header(SPARSE_CRC32_CHUNK, 0, 4)
        .into_iter()
        .chain(value.to_le_bytes())
        .collect()
}

fn chunk_header(kind: u16, blocks: u32, payload_size: u32) -> Vec<u8> {
    let total_size = 12 + payload_size;
    kind.to_le_bytes()
        .into_iter()
        .chain(0u16.to_le_bytes())
        .chain(blocks.to_le_bytes())
        .chain(total_size.to_le_bytes())
        .collect()
}

fn sparse_image(chunks: &[Vec<u8>], total_blocks: u32) -> Vec<u8> {
    let mut output = Vec::new();
    output.extend(SPARSE_MAGIC.to_le_bytes());
    output.extend(1u16.to_le_bytes());
    output.extend(0u16.to_le_bytes());
    output.extend(28u16.to_le_bytes());
    output.extend(12u16.to_le_bytes());
    output.extend(BLOCK_SIZE.to_le_bytes());
    output.extend(total_blocks.to_le_bytes());
    output.extend((chunks.len() as u32).to_le_bytes());
    output.extend(0u32.to_le_bytes());
    for chunk in chunks {
        output.extend(chunk);
    }
    output
}

fn sparse_image_with_checksum(
    chunks: &[Vec<u8>],
    total_blocks: u32,
    image_checksum: u32,
    crc_checksum: u32,
) -> Vec<u8> {
    let mut output = Vec::new();
    output.extend(SPARSE_MAGIC.to_le_bytes());
    output.extend(1u16.to_le_bytes());
    output.extend(0u16.to_le_bytes());
    output.extend(28u16.to_le_bytes());
    output.extend(12u16.to_le_bytes());
    output.extend(BLOCK_SIZE.to_le_bytes());
    output.extend(total_blocks.to_le_bytes());
    output.extend((chunks.len() as u32 + 1).to_le_bytes());
    output.extend(image_checksum.to_le_bytes());
    for chunk in chunks {
        output.extend(chunk);
    }
    output.extend(crc_chunk(crc_checksum));
    output
}

// Mirrors AOSP libsparse sparse_crc32 (zlib CRC-32: init crc_in ^ ~0U, finalize ^ ~0U).
fn crc32(checksum: u32, bytes: &[u8]) -> u32 {
    let mut checksum = !checksum;
    for byte in bytes {
        checksum ^= u32::from(*byte);
        for _ in 0..8 {
            checksum = (checksum >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(checksum & 1));
        }
    }
    !checksum
}

fn write_temp(bytes: &[u8]) -> NamedTempFile {
    let workspace =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.codex-tmp/android-sparse");
    std::fs::create_dir_all(&workspace).expect("create fixture directory");
    let mut file = NamedTempFile::new_in(workspace).expect("temp file");
    file.write_all(bytes).expect("write sparse image");
    file.as_file_mut().flush().expect("flush sparse image");
    file
}

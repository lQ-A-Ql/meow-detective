use std::io::{Cursor, Read, Seek, SeekFrom};
use std::path::PathBuf;

use evidence_core::reader::open_fixed_vhd_payload;
use evidence_core::{EvidenceReader, PartitionWindowReader, RawImageReader, ReaderInfo};

struct MemoryEvidence {
    cursor: Cursor<Vec<u8>>,
    info: ReaderInfo,
}

impl MemoryEvidence {
    fn new(bytes: Vec<u8>) -> Self {
        Self {
            info: ReaderInfo {
                path: PathBuf::from("memory.raw"),
                size: bytes.len() as u64,
                kind: "memory".to_string(),
            },
            cursor: Cursor::new(bytes),
        }
    }
}

impl Read for MemoryEvidence {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.cursor.read(buf)
    }
}

impl Seek for MemoryEvidence {
    fn seek(&mut self, position: SeekFrom) -> std::io::Result<u64> {
        self.cursor.seek(position)
    }
}

impl EvidenceReader for MemoryEvidence {
    fn info(&self) -> &ReaderInfo {
        &self.info
    }

    fn preferred_read_granularity(&self) -> usize {
        4096
    }
}

#[test]
fn partition_offsets_are_zero_based_and_reads_stop_at_the_boundary() {
    let source = Box::new(MemoryEvidence::new((0..32u8).collect()));
    let mut window = PartitionWindowReader::new(source, 8, Some(10)).expect("valid window");
    let mut bytes = [0u8; 16];
    let read = window.read(&mut bytes).expect("bounded read");
    assert_eq!(read, 10);
    assert_eq!(&bytes[..read], &(8..18u8).collect::<Vec<_>>());
    assert_eq!(window.read(&mut bytes).expect("EOF"), 0);
}

#[test]
fn seeks_are_relative_to_the_partition_not_the_source() {
    let source = Box::new(MemoryEvidence::new((0..32u8).collect()));
    let mut window = PartitionWindowReader::new(source, 8, Some(10)).expect("valid window");
    window.seek(SeekFrom::End(-2)).expect("seek in window");
    let mut bytes = [0u8; 2];
    window.read_exact(&mut bytes).expect("read tail");
    assert_eq!(bytes, [16, 17]);
    assert_eq!(window.info().size, 10);
    assert_eq!(window.preferred_read_granularity(), 4096);
}

#[test]
fn windows_outside_the_evidence_are_rejected() {
    let source = Box::new(MemoryEvidence::new(vec![0u8; 32]));
    assert!(PartitionWindowReader::new(source, 24, Some(9)).is_err());
}

#[test]
fn controlled_partition_reads_preserve_bounds_cancellation_and_deadlines() {
    use std::sync::atomic::{AtomicBool, Ordering};

    let workspace =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/test-partition-window");
    std::fs::create_dir_all(&workspace).unwrap();
    let directory = tempfile::tempdir_in(workspace).unwrap();
    let path = directory.path().join("controlled.raw");
    let bytes: Vec<u8> = (0..32).collect();
    std::fs::write(&path, &bytes).unwrap();
    let source = Box::new(RawImageReader::open(&path).unwrap());
    let mut window = PartitionWindowReader::new(source, 8, Some(10)).unwrap();
    let cancel = AtomicBool::new(true);
    let mut output = [0xa5; 16];

    let cancelled = window
        .read_with_control(&mut output, &cancel, None)
        .unwrap_err();
    assert_eq!(cancelled.kind(), std::io::ErrorKind::Interrupted);
    assert_eq!(window.stream_position().unwrap(), 0);
    assert_eq!(window.read_metrics().stored_reads, 0);
    cancel.store(false, Ordering::Release);
    let expired = window
        .read_with_control(&mut output, &cancel, Some(0))
        .unwrap_err();
    assert_eq!(expired.kind(), std::io::ErrorKind::TimedOut);
    assert_eq!(window.stream_position().unwrap(), 0);
    assert_eq!(window.read_metrics().stored_reads, 0);

    assert_eq!(
        window
            .read_with_control(&mut output, &cancel, None)
            .unwrap(),
        10
    );
    assert_eq!(&output[..10], &bytes[8..18]);
    assert_eq!(&output[10..], &[0xa5; 6]);
    assert_eq!(window.read_metrics().stored_bytes, 10);
    assert_eq!(
        window
            .read_with_control(&mut output, &cancel, None)
            .unwrap(),
        0
    );
    assert_eq!(window.read_metrics().stored_bytes, 10);
}

fn fixed_vhd() -> Vec<u8> {
    let mut bytes = vec![0x5a; 1024];
    let mut footer = [0u8; 512];
    footer[..8].copy_from_slice(b"conectix");
    footer[12..16].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    footer[16..24].copy_from_slice(&u64::MAX.to_be_bytes());
    footer[40..48].copy_from_slice(&1024u64.to_be_bytes());
    footer[48..56].copy_from_slice(&1024u64.to_be_bytes());
    footer[60..64].copy_from_slice(&2u32.to_be_bytes());
    let sum: u32 = footer.iter().map(|&byte| u32::from(byte)).sum();
    footer[64..68].copy_from_slice(&(!sum).to_be_bytes());
    bytes.extend_from_slice(&footer);
    bytes
}

#[test]
fn fixed_vhd_payload_window_excludes_footer() {
    let source = Box::new(MemoryEvidence::new(fixed_vhd()));
    let mut window = open_fixed_vhd_payload(source).unwrap();
    assert_eq!(window.info().size, 1024);
    assert_eq!(window.seek(SeekFrom::End(-1)).unwrap(), 1023);
    let mut bytes = [0; 8];
    assert_eq!(window.read(&mut bytes).unwrap(), 1);
    assert_eq!(bytes[0], 0x5a);
    assert_eq!(window.read(&mut bytes).unwrap(), 0);
    window.seek(SeekFrom::Start(17)).unwrap();
    window.read_exact(&mut bytes).unwrap();
    assert_eq!(bytes, [0x5a; 8]);
}

#[test]
fn fixed_vhd_payload_rejects_truncation_and_invalid_checksum() {
    let mut bytes = fixed_vhd();
    bytes[1024 + 64] ^= 1;
    assert!(open_fixed_vhd_payload(Box::new(MemoryEvidence::new(bytes))).is_err());
    assert!(open_fixed_vhd_payload(Box::new(MemoryEvidence::new(vec![0; 511]))).is_err());
}

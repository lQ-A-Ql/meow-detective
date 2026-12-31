use super::*;
use crate::partition_probe::probe::detect_image_filesystem_from_tables;
use std::io::{Cursor, Read, Seek, SeekFrom};

struct ReadTrace {
    bytes: Cursor<Vec<u8>>,
    reads: Vec<(u64, usize)>,
}

impl Read for ReadTrace {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.reads.push((self.bytes.position(), buffer.len()));
        self.bytes.read(buffer)
    }
}

impl Seek for ReadTrace {
    fn seek(&mut self, position: SeekFrom) -> std::io::Result<u64> {
        self.bytes.seek(position)
    }
}

fn gpt_image() -> Vec<u8> {
    let mut bytes = vec![0; 256 * 1024];
    bytes[0] = 0xeb;
    bytes[510..512].copy_from_slice(&[0x55, 0xaa]);
    bytes[450] = 0xee;
    bytes[454..458].copy_from_slice(&1u32.to_le_bytes());
    bytes[458..462].copy_from_slice(&511u32.to_le_bytes());
    bytes[512..520].copy_from_slice(b"EFI PART");
    bytes[524..528].copy_from_slice(&92u32.to_le_bytes());
    bytes[568..584].copy_from_slice(&[1; 16]);
    bytes[584..592].copy_from_slice(&8u64.to_le_bytes());
    bytes[592..596].copy_from_slice(&1u32.to_le_bytes());
    bytes[596..600].copy_from_slice(&128u32.to_le_bytes());
    bytes[4096..4112].copy_from_slice(&gpt::BIOS_BOOT_PARTITION_GUID);
    bytes[4128..4136].copy_from_slice(&128u64.to_le_bytes());
    bytes[4136..4144].copy_from_slice(&255u64.to_le_bytes());
    bytes
}

#[test]
fn filesystem_probe_reuses_the_bounded_partition_table() {
    let mut reader = ReadTrace {
        bytes: Cursor::new(gpt_image()),
        reads: Vec::new(),
    };
    let tables = PartitionTables::read(&mut reader).unwrap();
    assert_eq!(tables.boot_firmware(), Some("bios"));
    assert_eq!(
        reader
            .reads
            .iter()
            .filter(|read| **read == (4096, 128))
            .count(),
        1
    );
    let probe = detect_image_filesystem_from_tables(&mut reader, &tables).unwrap();
    assert_eq!(probe.partitions.len(), 1);
    assert_eq!(
        probe.gpt_disk_guid.as_deref(),
        Some("01010101-0101-0101-0101-010101010101")
    );
    assert_eq!(
        reader
            .reads
            .iter()
            .filter(|read| **read == (4096, 128))
            .count(),
        1
    );
}

#[test]
fn partition_tables_reject_excessive_counts_and_out_of_image_ranges() {
    for (offset, value) in [(592, u32::MAX), (596, 127), (4136, 1000)] {
        let mut bytes = gpt_image();
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        assert!(PartitionTables::read(&mut Cursor::new(bytes)).is_err());
    }
}

use super::*;
use crate::reader::{sb_off, XFS_SUPER_MAGIC};
use evidence_core::{EvidenceReader, ReaderInfo};
use std::io::{Read, Seek, SeekFrom};
use std::sync::{Arc, Mutex};

struct MemoryReader {
    data: Vec<u8>,
    pos: u64,
    info: ReaderInfo,
}

impl MemoryReader {
    fn new(data: Vec<u8>) -> Self {
        let size = data.len() as u64;
        Self {
            data,
            pos: 0,
            info: ReaderInfo {
                path: std::path::PathBuf::from("synthetic.xfs"),
                size,
                kind: "memory".into(),
            },
        }
    }
}

impl Read for MemoryReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let start = (self.pos as usize).min(self.data.len());
        let end = (start + buf.len()).min(self.data.len());
        let n = end - start;
        buf[..n].copy_from_slice(&self.data[start..end]);
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for MemoryReader {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.pos = match pos {
            SeekFrom::Start(p) => p,
            SeekFrom::End(p) => (self.data.len() as i64 + p).max(0) as u64,
            SeekFrom::Current(p) => (self.pos as i64 + p).max(0) as u64,
        };
        Ok(self.pos)
    }
}

impl EvidenceReader for MemoryReader {
    fn info(&self) -> &ReaderInfo {
        &self.info
    }
}

fn minimal_xfs(block_size: u32, dirblklog: u8) -> Vec<u8> {
    let mut sb = vec![0u8; block_size as usize];
    sb[sb_off::MAGIC..sb_off::MAGIC + 4].copy_from_slice(&XFS_SUPER_MAGIC.to_be_bytes());
    sb[sb_off::BLOCKSIZE..sb_off::BLOCKSIZE + 4].copy_from_slice(&block_size.to_be_bytes());
    sb[sb_off::DBLOCKS..sb_off::DBLOCKS + 8].copy_from_slice(&64u64.to_be_bytes());
    sb[sb_off::AGBLOCKS..sb_off::AGBLOCKS + 4].copy_from_slice(&64u32.to_be_bytes());
    sb[sb_off::AGCOUNT..sb_off::AGCOUNT + 4].copy_from_slice(&1u32.to_be_bytes());
    sb[sb_off::ROOTINO..sb_off::ROOTINO + 8].copy_from_slice(&128u64.to_be_bytes());
    sb[sb_off::INODESIZE..sb_off::INODESIZE + 2].copy_from_slice(&512u16.to_be_bytes());
    sb[sb_off::INOPBLOCK..sb_off::INOPBLOCK + 2]
        .copy_from_slice(&((block_size / 512) as u16).to_be_bytes());
    sb[sb_off::AGBLKLOG] = 6;
    sb[sb_off::INOPBLOG] = 3;
    sb[sb_off::DIRBLKLOG] = dirblklog;
    sb[sb_off::VERSIONNUM..sb_off::VERSIONNUM + 2].copy_from_slice(&4u16.to_be_bytes());
    sb
}

#[test]
fn directory_block_scratch_bound_matches_dirblklog_geometry_and_emits_purpose_tags() {
    let xfs = XfsReader::open(Box::new(MemoryReader::new(minimal_xfs(4096, 2))), 0).unwrap();
    let expected = XfsReader::directory_block_scratch_bytes(4096 << 2);
    assert_eq!(xfs.directory_block_scratch_bound().unwrap(), expected);

    let seen = Arc::new(Mutex::new(Vec::new()));
    let captured = seen.clone();
    let xfs = xfs.with_catalog_reservation(move |purpose, bytes| {
        captured.lock().unwrap().push((purpose, bytes));
        Err(io::Error::new(io::ErrorKind::WouldBlock, "busy"))
    });
    assert!(xfs
        .reserve_catalog_memory(XfsMemoryPurpose::DirBlockScratch, expected)
        .is_err());
    assert!(xfs
        .reserve_catalog_memory(XfsMemoryPurpose::DirEntriesGrow, 128)
        .is_err());
    assert!(xfs
        .reserve_catalog_memory(XfsMemoryPurpose::InodeCache, 512)
        .is_err());
    assert!(xfs
        .reserve_catalog_memory(XfsMemoryPurpose::LocatorCache, 64)
        .is_err());
    let recorded = seen.lock().unwrap();
    assert_eq!(
        *recorded,
        vec![
            (XfsMemoryPurpose::DirBlockScratch, expected),
            (XfsMemoryPurpose::DirEntriesGrow, 128),
            (XfsMemoryPurpose::InodeCache, 512),
            (XfsMemoryPurpose::LocatorCache, 64),
        ]
    );
}

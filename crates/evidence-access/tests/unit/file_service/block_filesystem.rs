use super::*;
use evidence_core::ReaderInfo;
use std::io::{Read, Seek, SeekFrom};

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
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let start = (self.pos as usize).min(self.data.len());
        let end = (start + buf.len()).min(self.data.len());
        let n = end - start;
        buf[..n].copy_from_slice(&self.data[start..end]);
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for MemoryReader {
    fn seek(&mut self, pos: SeekFrom) -> std::io::Result<u64> {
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
    sb[0x00..0x04].copy_from_slice(&0x5846_5342u32.to_be_bytes());
    sb[0x04..0x08].copy_from_slice(&block_size.to_be_bytes());
    sb[0x08..0x10].copy_from_slice(&64u64.to_be_bytes());
    sb[0x54..0x58].copy_from_slice(&64u32.to_be_bytes());
    sb[0x58..0x5C].copy_from_slice(&1u32.to_be_bytes());
    sb[0x38..0x40].copy_from_slice(&128u64.to_be_bytes());
    sb[0x68..0x6A].copy_from_slice(&512u16.to_be_bytes());
    sb[0x6A..0x6C].copy_from_slice(&((block_size / 512) as u16).to_be_bytes());
    sb[0x7C] = 6;
    sb[0x7B] = 3;
    sb[0xC0] = dirblklog;
    sb[0x64..0x66].copy_from_slice(&4u16.to_be_bytes());
    sb
}

#[test]
fn xfs_scratch_allowance_shrinks_to_geometry_and_releases_on_drop() {
    let pool = ResourcePool::new(Resources {
        bytes: DEFAULT_XFS_SCRATCH_BYTES as u64,
        ..Resources::default()
    });
    let _scope = pool.enter();
    let raw = minimal_xfs(4096, 2);
    let expected = fs_xfs::XfsReader::open(Box::new(MemoryReader::new(raw.clone())), 0)
        .unwrap()
        .directory_block_scratch_bound()
        .unwrap() as u64;
    assert!(expected < DEFAULT_XFS_SCRATCH_BYTES as u64);

    let allowance =
        XfsScratchAllowance::try_acquire_from(&pool, DEFAULT_XFS_SCRATCH_BYTES).unwrap();
    assert_eq!(pool.snapshot().0.bytes, DEFAULT_XFS_SCRATCH_BYTES as u64);

    let filesystem = open_block_filesystem_with_scratch(
        ImageFilesystemKind::Xfs,
        Box::new(MemoryReader::new(raw)),
        0,
        None,
        Some(allowance),
    )
    .unwrap();
    assert_eq!(pool.snapshot().0.bytes, expected);

    // Exhaust the rest of the pool; the shrunk scratch permit remains owned by the reader.
    let rest = pool.available().bytes;
    let _drain = pool
        .try_acquire(
            Resources {
                bytes: rest,
                ..Resources::default()
            },
            None,
        )
        .unwrap();
    assert!(matches!(
        pool.try_acquire(
            Resources {
                bytes: 1,
                ..Resources::default()
            },
            None,
        ),
        Err(ResourceError::Busy)
    ));

    drop(filesystem);
    assert_eq!(pool.snapshot().0.bytes, rest);
}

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

#[test]
fn map_derived_rbd_error_preserves_resource_error_and_stringifies_other() {
    let busy = crate::file_service::derived_filesystem::map_derived_rbd_error(
        ResourceError::Busy.into_io(),
    );
    assert!(matches!(
        ResourceError::find(&busy),
        Some(ResourceError::Busy)
    ));
    let other = crate::file_service::derived_filesystem::map_derived_rbd_error(
        std::io::Error::other("boom"),
    );
    assert!(matches!(other, FileServiceError::Other(msg) if msg == "boom"));
}

#[test]
fn linux_range_read_consumes_xfs_scratch_only_after_other_probes_skip() {
    use crate::file_service::viewer::{
        try_read_exfat_image_range_for_descriptor, try_read_fat_image_range_for_descriptor,
        try_read_linux_image_range_for_descriptor, try_read_ntfs_image_range_for_descriptor,
        PreviewDescriptor, PreviewPartitionCandidate, PreviewReadContext,
    };

    struct ScratchRangeContext {
        conn: persistence_source::SourceWriteSession,
        image: Vec<u8>,
        allowance: Option<XfsScratchAllowance>,
    }

    impl PreviewReadContext for ScratchRangeContext {
        fn conn(&self) -> persistence_source::SourceReadView<'_> {
            use persistence_source::SourceReadAccess;
            self.conn.read()
        }

        fn open_candidate_block_reader(
            &mut self,
            _descriptor: &PreviewDescriptor,
            candidate: &PreviewPartitionCandidate,
        ) -> Result<(Box<dyn EvidenceReader>, u64, ImageFilesystemKind), FileServiceError> {
            Ok((
                Box::new(MemoryReader::new(self.image.clone())),
                candidate.offset,
                candidate.filesystem_kind,
            ))
        }

        fn take_xfs_scratch_allowance(&mut self) -> Option<XfsScratchAllowance> {
            self.allowance.take()
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let conn =
        persistence_source::SourceWriteSession::open_at_path(&dir.path().join("source.db"), "ds-1")
            .unwrap();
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
    let allowance =
        XfsScratchAllowance::try_acquire_from(&pool, DEFAULT_XFS_SCRATCH_BYTES).unwrap();
    assert_eq!(pool.available().bytes, 0);

    let candidate = PreviewPartitionCandidate {
        partition_index: 1,
        filesystem_kind: ImageFilesystemKind::Xfs,
        offset: 0,
        length: Some(raw.len() as u64),
        lvm_identity: None,
    };
    let descriptor = PreviewDescriptor {
        case_id: "case-1".into(),
        file_id: "file-1".into(),
        source_kind: "raw".into(),
        source_path: "synthetic.raw".into(),
        partition_index: Some(1),
        filesystem_kind: Some("xfs".into()),
        path: "missing.txt".into(),
        mime: None,
        size: 0,
        data_source_id: "ds-1".into(),
        partition_candidates: vec![candidate],
        entry_size: 0,
        entry_modified_at: None,
        ceph_fs: None,
    };
    let mut context = ScratchRangeContext {
        conn,
        image: raw,
        allowance: Some(allowance),
    };
    let mut reasons = Vec::new();
    assert!(try_read_ntfs_image_range_for_descriptor(
        &mut context,
        &descriptor,
        0,
        16,
        &mut reasons
    )
    .unwrap()
    .is_none());
    assert!(try_read_fat_image_range_for_descriptor(
        &mut context,
        &descriptor,
        0,
        16,
        &mut reasons
    )
    .unwrap()
    .is_none());
    assert!(try_read_exfat_image_range_for_descriptor(
        &mut context,
        &descriptor,
        0,
        16,
        &mut reasons
    )
    .unwrap()
    .is_none());
    assert!(context.allowance.is_some());

    let linux_result =
        try_read_linux_image_range_for_descriptor(&mut context, &descriptor, 0, 16, &mut reasons);
    assert!(context.allowance.is_none());
    // Opening the XFS reader succeeded using the pre-reserved allowance (no Busy).
    assert!(
        linux_result
            .as_ref()
            .err()
            .is_none_or(|error| !matches!(ResourceError::find(error), Some(ResourceError::Busy))),
        "unexpected resource busy: {linux_result:?}"
    );
    // Once the reader drops, the shrunk allowance is released back to the pool.
    assert_eq!(pool.snapshot().0.bytes, 0);
    assert!(expected < DEFAULT_XFS_SCRATCH_BYTES as u64);
}

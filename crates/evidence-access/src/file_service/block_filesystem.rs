use evidence_core::{
    filesystem::{CatalogMemory, CatalogMemoryHold},
    EvidenceReader, FileSystemReader, PartitionWindowReader,
};
use source_kernel::resources::{
    current_pool, MemoryCharge, ResourceError, ResourcePermit, ResourcePool, Resources,
};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

use crate::datasource_service::ImageFilesystemKind;

use super::FileServiceError;

/// Upper bound for a single 64 KiB XFS directory block scratch reservation.
pub const DEFAULT_XFS_SCRATCH_BYTES: usize = 640 * 1024;

/// Pre-approved scratch allowance handed to an opened `XfsReader` and shrunk to its geometry.
pub struct XfsScratchAllowance {
    permit: ResourcePermit,
    capacity: usize,
}

impl XfsScratchAllowance {
    pub fn try_acquire_from(pool: &ResourcePool, bytes: usize) -> Result<Self, ResourceError> {
        let permit = pool.try_acquire(
            Resources {
                bytes: bytes as u64,
                ..Resources::default()
            },
            None,
        )?;
        Ok(Self {
            permit,
            capacity: bytes,
        })
    }

    fn bind_for_xfs(
        self,
        pool: &ResourcePool,
        required: usize,
    ) -> std::io::Result<(ResourcePermit, usize)> {
        if required <= self.capacity {
            return self
                .permit
                .shrink(Resources {
                    bytes: required as u64,
                    ..Resources::default()
                })
                .map(|permit| (permit, required))
                .map_err(ResourceError::into_io);
        }
        drop(self.permit);
        pool.try_acquire(
            Resources {
                bytes: required as u64,
                ..Resources::default()
            },
            None,
        )
        .map(|permit| (permit, required))
        .map_err(ResourceError::into_io)
    }
}

struct ScratchUseGuard(Arc<AtomicBool>);

impl Drop for ScratchUseGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

pub fn open_block_filesystem(
    kind: ImageFilesystemKind,
    reader: Box<dyn EvidenceReader>,
    filesystem_offset: u64,
    filesystem_length: Option<u64>,
) -> Result<Box<dyn FileSystemReader + Send>, FileServiceError> {
    open_block_filesystem_with_scratch(kind, reader, filesystem_offset, filesystem_length, None)
}

pub fn open_block_filesystem_with_scratch(
    kind: ImageFilesystemKind,
    reader: Box<dyn EvidenceReader>,
    filesystem_offset: u64,
    filesystem_length: Option<u64>,
    xfs_scratch: Option<XfsScratchAllowance>,
) -> Result<Box<dyn FileSystemReader + Send>, FileServiceError> {
    let reader: Box<dyn EvidenceReader> = Box::new(PartitionWindowReader::new(
        reader,
        filesystem_offset,
        filesystem_length,
    )?);
    let filesystem = match kind {
        ImageFilesystemKind::Ntfs => fs_ntfs::NtfsReader::open(reader, 0)
            .map(|filesystem| Box::new(filesystem) as Box<dyn FileSystemReader + Send>),
        ImageFilesystemKind::Fat => fs_fat::FatReader::open(reader, 0)
            .map(|filesystem| Box::new(filesystem) as Box<dyn FileSystemReader + Send>),
        ImageFilesystemKind::Exfat => fs_exfat::ExfatReader::open(reader, 0)
            .map(|filesystem| Box::new(filesystem) as Box<dyn FileSystemReader + Send>),
        ImageFilesystemKind::Ext4 => fs_ext4::Ext4Reader::open(reader, 0)
            .map(|filesystem| Box::new(filesystem) as Box<dyn FileSystemReader + Send>),
        ImageFilesystemKind::F2fs => fs_f2fs::F2fsReader::open(reader, 0)
            .map(|filesystem| Box::new(filesystem) as Box<dyn FileSystemReader + Send>)
            .map_err(std::io::Error::other),
        ImageFilesystemKind::Erofs => fs_erofs::ErofsReader::open(reader, 0)
            .map(|filesystem| Box::new(filesystem) as Box<dyn FileSystemReader + Send>)
            .map_err(std::io::Error::other),
        ImageFilesystemKind::Xfs => open_xfs_with_scratch(reader, xfs_scratch),
        ImageFilesystemKind::Btrfs => fs_btrfs::BtrfsReader::open(reader, 0)
            .map(|filesystem| Box::new(filesystem) as Box<dyn FileSystemReader + Send>),
        ImageFilesystemKind::Iso9660 => {
            let name = reader
                .info()
                .path
                .file_name()
                .and_then(|name| name.to_str())
                .map(str::to_owned);
            let pool = current_pool();
            let mut index = MemoryCharge::default();
            let filesystem = evidence_core::Iso9660Reader::from_reader_metered(
                reader,
                name.as_deref(),
                &mut CatalogMemory::new(
                    &mut |bytes| index.grow(&pool, bytes).map_err(ResourceError::into_io),
                    &mut |bytes| {
                        pool.try_acquire(
                            Resources {
                                bytes: bytes as u64,
                                ..Resources::default()
                            },
                            None,
                        )
                        .map(|hold| Some(Box::new(hold) as CatalogMemoryHold))
                        .map_err(ResourceError::into_io)
                    },
                ),
            );
            filesystem
                .map(|filesystem| filesystem.with_index_hold(Box::new(index)))
                .map(|filesystem| Box::new(filesystem) as Box<dyn FileSystemReader + Send>)
        }
        ImageFilesystemKind::BitLocker | ImageFilesystemKind::LvmPool => {
            return Err(FileServiceError::Unsupported(format!(
                "Filesystem '{kind}' requires a prepared volume reader"
            )));
        }
    };
    filesystem.map_err(FileServiceError::Io)
}

fn open_xfs_with_scratch(
    reader: Box<dyn EvidenceReader>,
    xfs_scratch: Option<XfsScratchAllowance>,
) -> std::io::Result<Box<dyn FileSystemReader + Send>> {
    let pool = current_pool();
    let filesystem = fs_xfs::XfsReader::open(reader, 0)?;
    let scratch_bound = filesystem.directory_block_scratch_bound()?;
    let (scratch_permit, scratch_capacity) = match xfs_scratch {
        Some(allowance) => allowance.bind_for_xfs(&pool, scratch_bound)?,
        None => pool
            .try_acquire(
                Resources {
                    bytes: scratch_bound as u64,
                    ..Resources::default()
                },
                None,
            )
            .map(|permit| (permit, scratch_bound))
            .map_err(ResourceError::into_io)?,
    };
    let scratch_in_use = Arc::new(AtomicBool::new(false));
    let filesystem = filesystem.with_catalog_reservation(move |purpose, bytes| {
        let _keep_permit = &scratch_permit;
        if purpose == fs_xfs::XfsMemoryPurpose::DirBlockScratch
            && bytes <= scratch_capacity
            && !scratch_in_use.swap(true, Ordering::AcqRel)
        {
            return Ok(Some(
                Box::new(ScratchUseGuard(Arc::clone(&scratch_in_use))) as CatalogMemoryHold
            ));
        }
        pool.try_acquire(
            Resources {
                bytes: bytes as u64,
                ..Resources::default()
            },
            None,
        )
        .map(|hold| Some(Box::new(hold) as CatalogMemoryHold))
        .map_err(ResourceError::into_io)
    });
    Ok(Box::new(filesystem))
}

#[cfg(test)]
#[path = "../../tests/unit/file_service/block_filesystem.rs"]
mod tests;

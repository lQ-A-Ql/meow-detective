use evidence_core::{EvidenceReader, FileSystemReader, PartitionWindowReader};

use crate::datasource_service::ImageFilesystemKind;

use super::FileServiceError;

pub fn open_block_filesystem(
    kind: ImageFilesystemKind,
    reader: Box<dyn EvidenceReader>,
    filesystem_offset: u64,
    filesystem_length: Option<u64>,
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
        ImageFilesystemKind::Xfs => fs_xfs::XfsReader::open(reader, 0)
            .map(|filesystem| Box::new(filesystem) as Box<dyn FileSystemReader + Send>),
        ImageFilesystemKind::Btrfs => fs_btrfs::BtrfsReader::open(reader, 0)
            .map(|filesystem| Box::new(filesystem) as Box<dyn FileSystemReader + Send>),
        ImageFilesystemKind::Iso9660 => {
            let name = reader
                .info()
                .path
                .file_name()
                .and_then(|name| name.to_str())
                .map(str::to_owned);
            evidence_core::Iso9660Reader::from_reader(reader, name.as_deref())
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

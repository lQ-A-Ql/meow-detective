use evidence_core::FileSystemReader;

use crate::datasource_service::{ImageFilesystemCandidate, ImageFilesystemKind};
use crate::file_service::{viewer::looks_like_exfat_boot_sector, FileServiceError};

pub fn open_filesystem_at_candidate(
    reader: Box<dyn evidence_core::EvidenceReader>,
    candidate: &ImageFilesystemCandidate,
    offset: u64,
) -> Result<Box<dyn FileSystemReader + Send>, FileServiceError> {
    if candidate.kind == ImageFilesystemKind::Iso9660 {
        let name = reader
            .info()
            .path
            .file_name()
            .and_then(|name| name.to_str())
            .map(str::to_owned);
        let window = evidence_core::PartitionWindowReader::new(reader, offset, candidate.length)?;
        return Ok(Box::new(evidence_core::Iso9660Reader::from_reader(
            Box::new(window),
            name.as_deref(),
        )?));
    }
    open_block_filesystem(&format!("{:?}", candidate.kind), reader, offset)
}

pub fn open_block_filesystem(
    kind: &str,
    reader: Box<dyn evidence_core::EvidenceReader>,
    filesystem_offset: u64,
) -> Result<Box<dyn FileSystemReader + Send>, FileServiceError> {
    let filesystem = match kind {
        kind if kind.eq_ignore_ascii_case("NTFS") => {
            fs_ntfs::NtfsReader::open(reader, filesystem_offset)
                .map(|fs| Box::new(fs) as Box<dyn FileSystemReader + Send>)
        }
        kind if kind.eq_ignore_ascii_case("FAT") => {
            let mut reader = reader;
            if looks_like_exfat_boot_sector(reader.as_mut(), filesystem_offset)? {
                fs_exfat::ExfatReader::open(reader, filesystem_offset)
                    .map(|fs| Box::new(fs) as Box<dyn FileSystemReader + Send>)
            } else {
                fs_fat::FatReader::open(reader, filesystem_offset)
                    .map(|fs| Box::new(fs) as Box<dyn FileSystemReader + Send>)
            }
        }
        kind if kind.eq_ignore_ascii_case("EXFAT") => {
            fs_exfat::ExfatReader::open(reader, filesystem_offset)
                .map(|fs| Box::new(fs) as Box<dyn FileSystemReader + Send>)
        }
        kind if kind.eq_ignore_ascii_case("EXT4") => {
            fs_ext4::Ext4Reader::open(reader, filesystem_offset)
                .map(|fs| Box::new(fs) as Box<dyn FileSystemReader + Send>)
        }
        kind if kind.eq_ignore_ascii_case("F2FS") => {
            fs_f2fs::F2fsReader::open(reader, filesystem_offset)
                .map(|fs| Box::new(fs) as Box<dyn FileSystemReader + Send>)
                .map_err(std::io::Error::other)
        }
        kind if kind.eq_ignore_ascii_case("EROFS") => {
            fs_erofs::ErofsReader::open(reader, filesystem_offset)
                .map(|fs| Box::new(fs) as Box<dyn FileSystemReader + Send>)
                .map_err(std::io::Error::other)
        }
        kind if kind.eq_ignore_ascii_case("XFS") => {
            fs_xfs::XfsReader::open(reader, filesystem_offset)
                .map(|fs| Box::new(fs) as Box<dyn FileSystemReader + Send>)
        }
        kind if kind.eq_ignore_ascii_case("BTRFS") => {
            fs_btrfs::BtrfsReader::open(reader, filesystem_offset)
                .map(|fs| Box::new(fs) as Box<dyn FileSystemReader + Send>)
        }
        _ => {
            return Err(FileServiceError::Unsupported(format!(
                "Prepared range reader does not support filesystem '{kind}'"
            )))
        }
    };
    filesystem.map_err(FileServiceError::Io)
}

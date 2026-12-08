use std::io::{Read, SeekFrom};

use crate::file_service::FileServiceError;

use super::RangeContentReader;

pub(super) fn open_member_evidence_reader(
    path: &std::path::Path,
    member: Option<&source_kernel::partition_probe::LvmPhysicalVolumeSource>,
    source_kind: &str,
    case_id: &str,
) -> std::io::Result<Box<dyn evidence_core::EvidenceReader>> {
    let kind = member
        .map(|member| {
            member
                .source_kind
                .as_ref()
                .map(ToString::to_string)
                .ok_or_else(|| {
                    std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        "published LVM member source kind is missing",
                    )
                })
        })
        .transpose()?;
    crate::file_service::open_host_evidence_reader(
        kind.as_deref().unwrap_or(source_kind),
        path,
        case_id,
    )
    .map_err(std::io::Error::other)
}

pub(super) fn open_declared_source_reader<F>(
    path: &std::path::Path,
    member: Option<&source_kernel::partition_probe::LvmPhysicalVolumeSource>,
    source_kind: &str,
    open_reader: &mut F,
) -> std::io::Result<Box<dyn evidence_core::EvidenceReader>>
where
    F: FnMut(&std::path::Path) -> std::io::Result<Box<dyn evidence_core::EvidenceReader>> + ?Sized,
{
    if let Some(member) = member {
        let kind = member.source_kind.as_ref().ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "published LVM member source kind is missing",
            )
        })?;
        if kind.to_string() != source_kind {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "path reader cannot open an LVM member of another source kind",
            ));
        }
    }
    open_reader(path)
}

pub fn skip_reader_bytes(
    reader: &mut dyn Read,
    mut remaining: u64,
) -> Result<(), FileServiceError> {
    if remaining == 0 {
        return Ok(());
    }
    if remaining > 1024 * 1024 {
        tracing::warn!(
            bytes_to_skip = remaining,
            "Sequential byte skip for large offset; consider using a seekable reader"
        );
    }

    let mut buffer = vec![0u8; 1024 * 1024];
    while remaining > 0 {
        let chunk_len = remaining.min(buffer.len() as u64) as usize;
        let read = reader.read(&mut buffer[..chunk_len])?;
        if read == 0 {
            return Err(FileServiceError::other("Read offset exceeds file size"));
        }
        remaining -= read as u64;
    }
    Ok(())
}

pub(crate) fn read_seekable_range(
    reader: &mut dyn evidence_core::ReadSeek,
    offset: u64,
    length: usize,
) -> Result<Vec<u8>, FileServiceError> {
    reader.seek(SeekFrom::Start(offset))?;
    read_bounded(reader, length)
}

pub(crate) fn read_bounded(
    reader: &mut dyn Read,
    length: usize,
) -> Result<Vec<u8>, FileServiceError> {
    let mut bytes = Vec::with_capacity(length);
    reader.take(length as u64).read_to_end(&mut bytes)?;
    Ok(bytes)
}

pub(crate) fn open_first_image_path(
    fs: &dyn evidence_core::FileSystemReader,
    path_candidates: &[String],
) -> std::io::Result<Box<dyn Read>> {
    let mut last_error = None;
    for path in path_candidates {
        match fs.open_file(path) {
            Ok(reader) => return Ok(reader),
            Err(error) => last_error = Some(error),
        }
    }
    Err(no_path_error(last_error))
}

pub(crate) fn open_first_image_path_seekable(
    fs: Box<dyn evidence_core::FileSystemReader + Send>,
    path_candidates: &[String],
    size: u64,
) -> std::io::Result<RangeContentReader> {
    use evidence_core::{FileRangeMode, FileSeekMode};

    let capabilities = fs.read_capabilities();
    let mut last_error = None;
    if capabilities.seek == FileSeekMode::Native {
        for path in path_candidates {
            match fs.open_file_seekable(path) {
                Ok(reader) => return Ok(RangeContentReader::Seekable(reader)),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    last_error = Some(error)
                }
                Err(error) => return Err(error),
            }
        }
    } else if capabilities.range == FileRangeMode::BoundedRandom {
        for path in path_candidates {
            match fs.read_file_range(path, 0, 0) {
                Ok(_) => {
                    return crate::file_service::open_filesystem_range_file(fs, path.clone(), size)
                        .map(RangeContentReader::Seekable)
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    last_error = Some(error)
                }
                Err(error) => return Err(error),
            }
        }
    } else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "filesystem does not provide bounded random file access",
        ));
    }
    Err(no_path_error(last_error))
}

fn no_path_error(last_error: Option<std::io::Error>) -> std::io::Error {
    last_error.unwrap_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::NotFound, "No preview path candidates")
    })
}

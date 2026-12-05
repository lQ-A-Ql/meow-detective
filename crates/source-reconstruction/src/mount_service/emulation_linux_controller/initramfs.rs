use std::io::{Cursor, Read};

use super::{MountServiceError, MAX_INITRAMFS_BYTES};

const MAX_CPIO_ENTRIES: usize = 1_000_000;
const MAX_DECODE_DEPTH: usize = 4;

pub(super) fn inspect_initramfs_driver_names(
    bytes: &[u8],
) -> Result<(bool, bool), MountServiceError> {
    inspect_segments(bytes, 0)
}

fn inspect_segments(mut bytes: &[u8], depth: usize) -> Result<(bool, bool), MountServiceError> {
    let mut ide = false;
    let mut lsi = false;
    let mut found = false;
    while let Some(start) = bytes.iter().position(|byte| *byte != 0) {
        bytes = &bytes[start..];
        if bytes.starts_with(b"070701") || bytes.starts_with(b"070702") {
            let ((archive_ide, archive_lsi), consumed) = inspect_cpio(bytes)?;
            ide |= archive_ide;
            lsi |= archive_lsi;
            found = true;
            bytes = &bytes[consumed..];
        } else {
            if depth >= MAX_DECODE_DEPTH {
                return Err(MountServiceError::Unsupported(
                    "initramfs compression nesting exceeds 4".into(),
                ));
            }
            let decoded = decode_compressed(bytes)?;
            let (nested_ide, nested_lsi) = inspect_segments(&decoded, depth + 1)?;
            return Ok((ide || nested_ide, lsi || nested_lsi));
        }
    }
    if !found {
        return Err(MountServiceError::Reader(
            "initramfs has no CPIO archive".into(),
        ));
    }
    Ok((ide, lsi))
}

fn decode_compressed(bytes: &[u8]) -> Result<Vec<u8>, MountServiceError> {
    let input = Cursor::new(bytes);
    let mut reader: Box<dyn Read + '_> = if bytes.starts_with(&[0x1f, 0x8b]) {
        Box::new(flate2::read::MultiGzDecoder::new(input))
    } else if bytes.starts_with(&[0xfd, 0x37, 0x7a, 0x58, 0x5a, 0x00]) {
        Box::new(xz2::read::XzDecoder::new(input))
    } else if bytes.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]) {
        Box::new(zstd::stream::read::Decoder::new(input)?)
    } else if bytes.starts_with(&[0x04, 0x22, 0x4d, 0x18]) {
        Box::new(lz4_flex::frame::FrameDecoder::new(input))
    } else {
        return Err(MountServiceError::Unsupported(
            "initramfs compression format".into(),
        ));
    };
    let mut decoded = Vec::new();
    reader
        .by_ref()
        .take(MAX_INITRAMFS_BYTES as u64 + 1)
        .read_to_end(&mut decoded)?;
    if decoded.len() > MAX_INITRAMFS_BYTES {
        return Err(MountServiceError::Unsupported(
            "initramfs exceeds 128 MiB".into(),
        ));
    }
    Ok(decoded)
}

fn inspect_cpio(bytes: &[u8]) -> Result<((bool, bool), usize), MountServiceError> {
    let mut input = Cursor::new(bytes);
    let mut ide = false;
    let mut lsi = false;
    for _ in 0..MAX_CPIO_ENTRIES {
        let mut entry = cpio::newc::Reader::new(&mut input)?;
        let trailer = entry.entry().is_trailer();
        let expected_size = entry.entry().file_size() as u64;
        if trailer && expected_size != 0 {
            return Err(MountServiceError::Reader(
                "CPIO trailer contains data".into(),
            ));
        }
        let expected_checksum = entry.entry().checksum();
        let entry_ide = is_kernel_module_entry(entry.entry().name().as_bytes(), b"ata_piix.ko");
        let entry_lsi = is_kernel_module_entry(entry.entry().name().as_bytes(), b"mptspi.ko");
        let mut buffer = [0; 65536];
        let mut size = 0;
        let mut checksum = 0u32;
        loop {
            let count = entry.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            size += count as u64;
            for byte in &buffer[..count] {
                checksum = checksum.wrapping_add(u32::from(*byte));
            }
        }
        if size != expected_size || expected_checksum.is_some_and(|expected| expected != checksum) {
            return Err(MountServiceError::Reader(
                "CPIO entry data is incomplete or corrupt".into(),
            ));
        }
        entry.finish()?;
        if trailer {
            return Ok(((ide, lsi), input.position() as usize));
        }
        ide |= entry_ide;
        lsi |= entry_lsi;
    }
    Err(MountServiceError::Unsupported(
        "CPIO entry count exceeds 1000000".into(),
    ))
}

pub(super) fn is_kernel_module_entry(path: &[u8], module: &[u8]) -> bool {
    let file_name = path.rsplit(|byte| *byte == b'/').next().unwrap_or(path);
    let (stem, suffix) = file_name
        .split_at_checked(module.len())
        .unwrap_or((&[], &[]));
    stem == module
        && (suffix.is_empty()
            || [b".gz".as_slice(), b".xz", b".zst", b".lz4"]
                .iter()
                .any(|expected| suffix == *expected))
}

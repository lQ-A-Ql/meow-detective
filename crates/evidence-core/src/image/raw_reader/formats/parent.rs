use byteorder::{BigEndian, ByteOrder, LittleEndian};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};

use super::{invalid_data, read_vhdx_regions, vhdx_guid, vhdx_item_offset};
use crate::image::raw_reader::OpenAdmission;

pub(in crate::image::raw_reader) fn read_qcow_backing_path(
    path: &Path,
    admission: &mut OpenAdmission<'_>,
) -> io::Result<Option<PathBuf>> {
    let mut file = File::open(path)?;
    let mut header = [0u8; 72];
    let count = file.read(&mut header)?;
    if count < 32 || &header[..4] != b"QFI\xfb" {
        return Ok(None);
    }
    let backing_offset = BigEndian::read_u64(&header[8..]);
    let backing_size = BigEndian::read_u32(&header[16..]);
    if backing_offset == 0 && backing_size == 0 {
        return Ok(None);
    }
    if backing_offset == 0 || backing_size == 0 || backing_size > 1024 * 1024 {
        return Err(invalid_data("QCOW backing file reference is invalid"));
    }
    file.seek(SeekFrom::Start(backing_offset))?;
    let _scratch = admission.scratch(u64::from(backing_size) * 3)?;
    let mut bytes = vec![0u8; backing_size as usize];
    file.read_exact(&mut bytes)?;
    let name = std::str::from_utf8(&bytes)
        .map_err(|_| invalid_data("QCOW backing file reference is not UTF-8"))?
        .trim_end_matches('\0')
        .trim();
    if name.is_empty() {
        return Err(invalid_data("QCOW backing file reference is empty"));
    }
    resolve_image_parent_path(path, name).map(Some)
}

pub(in crate::image::raw_reader) fn read_vhdx_parent_path(
    path: &Path,
    admission: &mut OpenAdmission<'_>,
) -> io::Result<Option<PathBuf>> {
    let mut file = File::open(path)?;
    let mut signature = [0u8; 8];
    if file.read_exact(&mut signature).is_err() || &signature != b"vhdxfile" {
        return Ok(None);
    }
    let _scratch = admission.scratch(4 * 64 * 1024)?;
    let (_, _, metadata_offset) = read_vhdx_regions(&mut file)?;
    let mut table = vec![0u8; 64 * 1024];
    file.seek(SeekFrom::Start(metadata_offset))?;
    file.read_exact(&mut table)?;
    if &table[..8] != b"metadata" {
        return Err(invalid_data("invalid VHDX metadata table"));
    }
    let count = usize::from(LittleEndian::read_u16(&table[10..]));
    let parent_guid = vhdx_guid(
        0xa8d35f2d,
        0xb30b,
        0x454d,
        [0xab, 0xf7, 0xd3, 0xd8, 0x48, 0x34, 0xab, 0x00],
    );
    for entry in table[32..].as_chunks::<32>().0.iter().take(count) {
        if entry[..16] != parent_guid {
            continue;
        }
        let len = LittleEndian::read_u32(&entry[20..]) as usize;
        let mut payload = vec![0u8; len.min(64 * 1024)];
        file.seek(SeekFrom::Start(vhdx_item_offset(metadata_offset, entry)?))?;
        file.read_exact(&mut payload)?;
        if let Some(name) = decode_vhdx_parent_name(&payload) {
            return resolve_image_parent_path(path, &name).map(Some);
        }
        return Err(invalid_data("VHDX parent locator does not contain a path"));
    }
    Ok(None)
}

fn decode_vhdx_parent_name(payload: &[u8]) -> Option<String> {
    let units: Vec<u16> = payload
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .collect();
    String::from_utf16_lossy(&units)
        .split('\0')
        .map(str::trim)
        .find(|value| {
            !value.is_empty()
                && value.len() <= 1024
                && (value.contains('\\')
                    || value.contains('/')
                    || value.to_ascii_lowercase().ends_with(".vhdx")
                    || value.to_ascii_lowercase().ends_with(".vhd"))
        })
        .map(str::to_string)
}

pub(crate) fn read_vhd_parent_name(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    if len < 512 {
        return Err(invalid_data("VHD parent footer is missing"));
    }
    file.seek(SeekFrom::End(-512))?;
    let mut footer = [0u8; 512];
    file.read_exact(&mut footer)?;
    let value: String = footer[64..]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
        .take(224)
        .filter(|unit| *unit != 0)
        .filter_map(|unit| char::from_u32(u32::from(unit)))
        .collect();
    if value.trim().is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "differencing VHD has no parent locator",
        ));
    }
    Ok(value)
}

pub(crate) fn resolve_vhd_parent_path(child: &Path, name: &str) -> io::Result<PathBuf> {
    resolve_image_parent_path(child, name)
}

pub(crate) fn resolve_image_parent_path(child: &Path, name: &str) -> io::Result<PathBuf> {
    let normalized = name.replace('\\', "/");
    let relative = Path::new(&normalized);
    if relative
        .components()
        .any(|part| matches!(part, Component::ParentDir))
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "virtual disk parent path contains traversal",
        ));
    }
    let parent = child
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .canonicalize()?;
    let resolved = if relative.is_absolute() {
        relative.canonicalize()?
    } else {
        let candidate = parent.join(relative).canonicalize()?;
        if !candidate.starts_with(&parent) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "virtual disk parent escapes child directory",
            ));
        }
        candidate
    };
    if !resolved.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "virtual disk parent is not a regular file",
        ));
    }
    Ok(resolved)
}

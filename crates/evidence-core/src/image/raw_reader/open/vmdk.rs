use super::{invalid_data, OpenAdmission, ParseHold};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};

pub(super) const VMDK_SECTOR_SIZE: u64 = 512;
const MAX_DESCRIPTOR_BYTES: u64 = 1024 * 1024;

pub(super) fn read_vmdk_descriptor(
    path: &Path,
    admission: &mut OpenAdmission<'_>,
) -> io::Result<Option<(PathBuf, u64)>> {
    let Some((text, _memory)) = read_descriptor_candidate(path, admission)? else {
        if has_vmdk_extension(path) {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "VMDK descriptor or supported container was not recognized",
            ));
        }
        return Ok(None);
    };
    if !text
        .lines()
        .any(|line| line.trim() == "# Disk DescriptorFile")
    {
        if has_vmdk_extension(path) {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "VMDK descriptor or supported container was not recognized",
            ));
        }
        return Ok(None);
    }
    parse_vmdk_descriptor(path, &text).map(Some)
}

fn has_vmdk_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|value| value.to_str())
        .is_some_and(|value| value.eq_ignore_ascii_case("vmdk"))
}

fn read_descriptor_candidate(
    path: &Path,
    admission: &mut OpenAdmission<'_>,
) -> io::Result<Option<(String, Option<ParseHold>)>> {
    let mut file = File::open(path)?;
    let metadata = file.metadata()?;
    if metadata.is_dir() {
        return Err(invalid_data(format!(
            "cannot open directory as raw image: {}",
            path.display()
        )));
    }
    let mut magic = [0u8; 4];
    let magic_len = file.read(&mut magic)?;
    file.seek(SeekFrom::Start(0))?;
    if magic_len == magic.len() && matches!(&magic, b"KDMV" | b"COWD") {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "sparse and stream-optimized VMDK containers are unsupported",
        ));
    }
    if metadata.len() == 0 || metadata.len() > MAX_DESCRIPTOR_BYTES {
        return Ok(None);
    }
    let memory = admission.scratch(metadata.len().saturating_mul(3))?;
    let mut bytes = vec![0; metadata.len() as usize];
    file.read_exact(&mut bytes)?;
    if file.read(&mut [0; 1])? != 0 {
        return Err(invalid_data("VMDK descriptor changed while reading"));
    }
    let Ok(text) = String::from_utf8(bytes) else {
        return Ok(None);
    };
    Ok(Some((text, memory)))
}

fn parse_vmdk_descriptor(path: &Path, text: &str) -> io::Result<(PathBuf, u64)> {
    let create_type = required_descriptor_value(text, "createType")?;
    if create_type != "\"monolithicFlat\"" {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            format!("unsupported VMDK createType {create_type}"),
        ));
    }
    let parent_cid = required_descriptor_value(text, "parentCID")?;
    if !parent_cid.eq_ignore_ascii_case("ffffffff")
        || descriptor_values(text, "parentFileNameHint")
            .next()
            .is_some()
    {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "VMDK parent and snapshot chains are unsupported",
        ));
    }
    let mut extents = text.lines().filter(|line| is_extent(line));
    let extent_line = extents
        .next()
        .ok_or_else(|| invalid_data("VMDK descriptor is missing an extent"))?;
    if extents.next().is_some() {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "VMDK descriptors with multiple extents are unsupported",
        ));
    }
    if !is_rw_extent(extent_line) {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "VMDK extent access mode must be RW",
        ));
    }
    let (extent_name, sector_count) = parse_flat_extent(extent_line)?;
    let extent = resolve_extent_path(path, extent_name)?;
    Ok((extent, sector_count))
}

fn is_extent(line: &str) -> bool {
    matches!(
        line.split_whitespace().next(),
        Some("RW" | "RDONLY" | "NOACCESS")
    )
}

fn is_rw_extent(line: &str) -> bool {
    line.trim_start()
        .strip_prefix("RW")
        .is_some_and(|rest| rest.starts_with(char::is_whitespace))
}

fn descriptor_values<'a>(text: &'a str, key: &'a str) -> impl Iterator<Item = &'a str> {
    text.lines().filter_map(move |line| {
        let (candidate, value) = line.trim().split_once('=')?;
        (candidate.trim() == key).then(|| value.trim())
    })
}

fn required_descriptor_value<'a>(text: &'a str, key: &'a str) -> io::Result<&'a str> {
    let mut values = descriptor_values(text, key);
    let value = values
        .next()
        .ok_or_else(|| invalid_data(format!("VMDK descriptor is missing {key}")))?;
    if values.next().is_some() {
        return Err(invalid_data(format!(
            "VMDK descriptor contains duplicate {key} fields"
        )));
    }
    Ok(value)
}

fn parse_flat_extent(extent_line: &str) -> io::Result<(&str, u64)> {
    let line = extent_line.trim();
    let rest = line
        .strip_prefix("RW")
        .filter(|rest| rest.starts_with(char::is_whitespace))
        .ok_or_else(|| invalid_data("VMDK extent declaration is invalid"))?
        .trim_start();
    let sector_end = rest
        .find(char::is_whitespace)
        .ok_or_else(|| invalid_data("VMDK extent sector count is missing"))?;
    let sector_text = &rest[..sector_end];
    let extent_spec = rest[sector_end..].trim_start();
    let remainder = extent_spec
        .strip_prefix("FLAT")
        .filter(|rest| rest.starts_with(char::is_whitespace))
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::Unsupported,
                "VMDK descriptor must contain one FLAT extent",
            )
        })?
        .trim_start();
    let quoted = remainder
        .strip_prefix('"')
        .ok_or_else(|| invalid_data("VMDK extent path must be quoted"))?;
    let quote_end = quoted
        .find('"')
        .ok_or_else(|| invalid_data("VMDK extent path must be quoted"))?;
    let extent_name = &quoted[..quote_end];
    if quoted[quote_end + 1..].trim() != "0" {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "VMDK FLAT extents with non-zero offsets are unsupported",
        ));
    }
    let sector_count = sector_text
        .parse::<u64>()
        .map_err(|_| invalid_data("VMDK extent sector count is invalid"))?;
    if extent_name.is_empty() || sector_count == 0 {
        return Err(invalid_data("VMDK extent sector count must be non-zero"));
    }
    Ok((extent_name, sector_count))
}

fn resolve_extent_path(descriptor: &Path, extent_name: &str) -> io::Result<PathBuf> {
    if extent_name.is_empty() || extent_name.contains(['\r', '\n', '"']) {
        return Err(invalid_data("VMDK extent path is invalid"));
    }
    let normalized = extent_name.replace('\\', "/");
    let relative = Path::new(&normalized);
    if relative.is_absolute()
        || relative
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "VMDK extent path must remain relative to the descriptor",
        ));
    }
    let parent = descriptor
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .canonicalize()?;
    let joined = parent.join(relative);
    let canonical_parent = parent;
    let canonical_extent = joined.canonicalize()?;
    if !canonical_extent.starts_with(&canonical_parent) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "VMDK extent resolves outside the descriptor directory",
        ));
    }
    if canonical_extent == descriptor.canonicalize()? {
        return Err(invalid_data(
            "VMDK descriptor cannot also be its own FLAT extent",
        ));
    }
    Ok(canonical_extent)
}

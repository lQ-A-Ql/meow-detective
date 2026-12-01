//! Select a VMware storage controller from Linux initramfs contents.
//!
//! Linux distributions do not ship one uniform initramfs driver set.  The
//! controller rendered by VMware must therefore match the drivers present in
//! the guest's early userspace.  This module performs a bounded, read-only
//! inspection of initramfs cpio member names and never exposes host paths.

use std::io::{Cursor, Read};

use evidence_core::FileSystemReader;
use evidence_emulation::VmdkAdapter;

const MAX_INITRAMFS_BYTES: usize = 128 * 1024 * 1024;
const MAX_CPIO_ENTRIES: usize = 1_000_000;
const CPIO_HEADER_SIZE: usize = 110;
/// Bound on nested compressed segments. Real images nest a single compressed
/// archive after the optional microcode cpio; deeper nesting only appears in
/// crafted inputs and would multiply the decompression work unboundedly.
const MAX_DECODE_DEPTH: usize = 4;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct LinuxControllerEvidence {
    ide: bool,
    lsi: bool,
    found_initramfs: bool,
    decoded_initramfs: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LinuxControllerDecision {
    pub(crate) adapter: VmdkAdapter,
    pub(crate) reason: &'static str,
}

impl LinuxControllerEvidence {
    pub(crate) fn decision_for_media(self, count: usize) -> LinuxControllerDecision {
        if count > 2 && self.lsi {
            LinuxControllerDecision {
                adapter: VmdkAdapter::LsiLogic,
                reason: "initramfs contains mptspi; selected SCSI for multiple media",
            }
        } else {
            self.decision()
        }
    }

    pub(crate) fn has_supported_driver(self) -> bool {
        self.ide || self.lsi
    }

    pub(crate) fn merge(&mut self, other: Self) {
        self.ide |= other.ide;
        self.lsi |= other.lsi;
        self.found_initramfs |= other.found_initramfs;
        self.decoded_initramfs |= other.decoded_initramfs;
    }

    pub(crate) fn ide_is_decisive(self) -> bool {
        self.ide
    }

    pub(crate) fn decision(self) -> LinuxControllerDecision {
        if self.ide {
            return LinuxControllerDecision {
                adapter: VmdkAdapter::Ide,
                reason: "initramfs contains ata_piix; selected IDE",
            };
        }
        if self.lsi {
            return LinuxControllerDecision {
                adapter: VmdkAdapter::LsiLogic,
                reason: "initramfs contains mptspi; selected LsiLogic",
            };
        }
        if !self.found_initramfs {
            LinuxControllerDecision {
                adapter: VmdkAdapter::Ide,
                reason: "no initramfs was found; defaulted to IDE",
            }
        } else if !self.decoded_initramfs {
            LinuxControllerDecision {
                adapter: VmdkAdapter::Ide,
                reason: "initramfs could not be decoded; defaulted to IDE",
            }
        } else {
            LinuxControllerDecision {
                adapter: VmdkAdapter::Ide,
                reason: "no supported initramfs storage driver was found; defaulted to IDE",
            }
        }
    }
}

/// Inspect initramfs files beneath both `/boot` and the filesystem root.
/// A separate boot partition is represented by the latter form.
pub(crate) fn inspect_filesystem(fs: &dyn FileSystemReader) -> LinuxControllerEvidence {
    let mut paths = Vec::new();
    collect_candidates(fs, "boot", &mut paths);
    collect_candidates(fs, "", &mut paths);
    paths.sort_unstable();
    paths.dedup();

    let mut evidence = LinuxControllerEvidence::default();
    for path in paths {
        evidence.found_initramfs = true;
        let (builtin_ide, builtin_lsi) = inspect_builtin_modules(fs, &path);
        evidence.ide |= builtin_ide;
        evidence.lsi |= builtin_lsi;
        if evidence.ide && evidence.lsi {
            break;
        }
        let Ok(bytes) = fs.read_file_range(&path, 0, MAX_INITRAMFS_BYTES.saturating_add(1)) else {
            continue;
        };
        if bytes.len() > MAX_INITRAMFS_BYTES {
            continue;
        }
        let Some((ide, lsi)) = inspect_initramfs_driver_names(&bytes) else {
            continue;
        };
        evidence.decoded_initramfs = true;
        evidence.ide |= ide;
        evidence.lsi |= lsi;
        // IDE is intentionally the deterministic preference when any
        // initramfs in a multi-boot image contains ata_piix.
        if evidence.ide {
            break;
        }
    }
    evidence
}

fn inspect_builtin_modules(fs: &dyn FileSystemReader, initramfs: &str) -> (bool, bool) {
    let name = initramfs.rsplit('/').next().unwrap_or(initramfs);
    let version = name.strip_prefix("initrd.img-").or_else(|| {
        name.strip_prefix("initramfs-")
            .map(|name| name.strip_suffix(".img").unwrap_or(name))
    });
    let Some(version) = version else {
        return (false, false);
    };
    let mut ide = false;
    let mut lsi = false;
    for root in ["lib/modules", "usr/lib/modules"] {
        let path = format!("{root}/{version}/modules.builtin");
        let Ok(bytes) = fs.read_file_range(&path, 0, 1024 * 1024 + 1) else {
            continue;
        };
        if bytes.len() > 1024 * 1024 {
            continue;
        }
        for line in bytes.split(|byte| *byte == b'\n') {
            ide |= is_kernel_module_entry(line, b"ata_piix.ko");
            lsi |= is_kernel_module_entry(line, b"mptspi.ko");
        }
        tracing::info!(
            version,
            ide,
            lsi,
            "Linux builtin storage driver evidence inspected"
        );
        break;
    }
    (ide, lsi)
}

fn collect_candidates(fs: &dyn FileSystemReader, directory: &str, paths: &mut Vec<String>) {
    let Ok(children) = fs.list_children(directory) else {
        return;
    };
    for child in children {
        if child.is_dir || !is_initramfs_name(&child.name) {
            continue;
        }
        let path = if directory.is_empty() {
            child.name
        } else {
            format!("{directory}/{}", child.name)
        };
        paths.push(path);
    }
}

fn is_initramfs_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower == "initramfs"
        || lower.starts_with("initramfs-")
        || lower.starts_with("initrd")
        || lower.contains("-initramfs")
}

fn read_bounded(reader: &mut dyn Read) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    let limit = u64::try_from(MAX_INITRAMFS_BYTES.saturating_add(1)).ok()?;
    reader.take(limit).read_to_end(&mut bytes).ok()?;
    (bytes.len() <= MAX_INITRAMFS_BYTES).then_some(bytes)
}

fn is_compression_magic(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0x1f, 0x8b])
        || bytes.starts_with(&[0xfd, 0x37, 0x7a, 0x58, 0x5a, 0x00])
        || bytes.starts_with(&[0x28, 0xb5, 0x2f, 0xfd])
        || bytes.starts_with(&[0x04, 0x22, 0x4d, 0x18])
}

fn decode_compressed_initramfs(bytes: &[u8]) -> Option<Vec<u8>> {
    let decoded = if bytes.starts_with(&[0x1f, 0x8b]) {
        let mut decoder = flate2::read::MultiGzDecoder::new(Cursor::new(bytes));
        read_bounded(&mut decoder)?
    } else if bytes.starts_with(&[0xfd, 0x37, 0x7a, 0x58, 0x5a, 0x00]) {
        let mut decoder = xz2::read::XzDecoder::new(Cursor::new(bytes));
        read_bounded(&mut decoder)?
    } else if bytes.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]) {
        let mut decoder = zstd::stream::read::Decoder::new(Cursor::new(bytes)).ok()?;
        read_bounded(&mut decoder)?
    } else if bytes.starts_with(&[0x04, 0x22, 0x4d, 0x18]) {
        let mut decoder = lz4_flex::frame::FrameDecoder::new(Cursor::new(bytes));
        read_bounded(&mut decoder)?
    } else {
        return None;
    };
    is_cpio_magic(&decoded).then_some(decoded)
}

/// Linux initramfs images may prepend an uncompressed microcode cpio before
/// the compressed main archive. Walk each segment so that an early trailer
/// cannot hide the storage modules in the main archive. A corrupt segment is
/// skipped rather than discarding the evidence collected from earlier ones.
fn inspect_initramfs_driver_names(bytes: &[u8]) -> Option<(bool, bool)> {
    inspect_segments(bytes, 0)
}

fn inspect_segments(bytes: &[u8], depth: usize) -> Option<(bool, bool)> {
    let mut offset = 0usize;
    let mut found_archive = false;
    let mut ide = false;
    let mut lsi = false;
    while offset < bytes.len() {
        while offset < bytes.len() && bytes[offset] == 0 {
            offset += 1;
        }
        if offset == bytes.len() {
            break;
        }
        if is_cpio_magic(&bytes[offset..]) {
            let Some(((archive_ide, archive_lsi), consumed)) = parse_cpio_archive(&bytes[offset..])
            else {
                let Some(next) = find_next_segment(bytes, offset + 1) else {
                    break;
                };
                offset = next;
                continue;
            };
            ide |= archive_ide;
            lsi |= archive_lsi;
            found_archive = true;
            let Some(next) = offset.checked_add(consumed) else {
                break;
            };
            offset = next;
            continue;
        }
        let nested = if depth < MAX_DECODE_DEPTH {
            decode_compressed_initramfs(&bytes[offset..])
                .and_then(|decoded| inspect_segments(&decoded, depth + 1))
        } else {
            None
        };
        if let Some((archive_ide, archive_lsi)) = nested {
            ide |= archive_ide;
            lsi |= archive_lsi;
            found_archive = true;
        }
        // A compressed stream spans the rest of the buffer, so no successor
        // segment boundary can be located after it.
        break;
    }
    found_archive.then_some((ide, lsi))
}

/// Resynchronize after a corrupt segment. Candidate magics are still fully
/// validated by the parsers, so a false positive costs one bounded parse.
fn find_next_segment(bytes: &[u8], from: usize) -> Option<usize> {
    (from..bytes.len()).find(|&index| {
        let rest = &bytes[index..];
        is_cpio_magic(rest) || is_compression_magic(rest)
    })
}

fn is_cpio_magic(bytes: &[u8]) -> bool {
    bytes.len() >= 6 && (&bytes[..6] == b"070701" || &bytes[..6] == b"070702")
}

/// Decode newc entries until the trailer, the buffer end, or the first
/// corrupt entry, whichever comes first. Like the kernel unpacker, the
/// entries decoded so far are kept; `None` means not a single entry could be
/// decoded. The returned offset is where decoding stopped.
fn parse_cpio_archive(bytes: &[u8]) -> Option<((bool, bool), usize)> {
    let mut offset = 0usize;
    let mut ide = false;
    let mut lsi = false;
    for _ in 0..MAX_CPIO_ENTRIES {
        let Some(end) = offset.checked_add(CPIO_HEADER_SIZE) else {
            break;
        };
        if end > bytes.len() || !is_cpio_magic(&bytes[offset..]) {
            break;
        }
        let (Some(namesize), Some(filesize)) = (
            parse_hex_field(&bytes[offset + 94..offset + 102]),
            parse_hex_field(&bytes[offset + 54..offset + 62]),
        ) else {
            break;
        };
        let name_start = end;
        let Some(name_end) = name_start.checked_add(namesize) else {
            break;
        };
        if namesize == 0 || name_end > bytes.len() || bytes[name_end - 1] != 0 {
            break;
        }
        let name = &bytes[name_start..name_end.saturating_sub(1)];
        if name == b"TRAILER!!!" {
            if filesize != 0 {
                break;
            }
            // Padding after the trailer may be cut off with the stream.
            let Some(consumed) = align4(name_end) else {
                break;
            };
            return Some(((ide, lsi), consumed.min(bytes.len())));
        }
        if is_kernel_module_entry(name, b"ata_piix.ko") {
            ide = true;
        }
        // VMware's LSI Logic Parallel adapter needs the mptspi transport.
        // mptbase/mptscsih are dependencies, while vmw_pvscsi belongs to a
        // different virtual controller and is not evidence for lsilogic.
        if is_kernel_module_entry(name, b"mptspi.ko") {
            lsi = true;
        }
        let Some(data_end) = align4(name_end).and_then(|start| start.checked_add(filesize)) else {
            break;
        };
        let Some(next) = align4(data_end) else {
            break;
        };
        if next > bytes.len() {
            break;
        }
        offset = next;
    }
    (offset > 0).then_some(((ide, lsi), offset))
}

fn is_kernel_module_entry(path: &[u8], module: &[u8]) -> bool {
    let file_name = path.rsplit(|byte| *byte == b'/').next().unwrap_or(path);
    let (stem, suffix) = file_name
        .split_at_checked(module.len())
        .unwrap_or((&[], &[]));
    stem.eq_ignore_ascii_case(module)
        && (suffix.is_empty()
            || [b".gz".as_slice(), b".xz", b".zst", b".lz4"]
                .iter()
                .any(|expected| suffix.eq_ignore_ascii_case(expected)))
}

fn parse_hex_field(field: &[u8]) -> Option<usize> {
    if field.is_empty() {
        return None;
    }
    let mut value = 0usize;
    for byte in field {
        let digit = match byte {
            b'0'..=b'9' => byte - b'0',
            b'a'..=b'f' => byte - b'a' + 10,
            b'A'..=b'F' => byte - b'A' + 10,
            _ => return None,
        } as usize;
        value = value.checked_mul(16)?.checked_add(digit)?;
    }
    Some(value)
}

fn align4(value: usize) -> Option<usize> {
    value.checked_add(3).map(|aligned| aligned & !3)
}

#[cfg(test)]
#[path = "../../tests/unit/mount_service/emulation_linux_controller.rs"]
mod tests;

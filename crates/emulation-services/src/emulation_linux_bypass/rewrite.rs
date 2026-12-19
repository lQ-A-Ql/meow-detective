use evidence_access::structure_access as inspection;
use std::sync::Arc;

use evidence_emulation::CowDisk;

use super::common::SHADOW_PATH;
use super::volume::{map_xfs_rewrite_error, LinuxFilesystem, LinuxPartition, WriteMapping};
use crate::emulation_bypass::EmulationBypassError;

pub(crate) struct VolumePatch {
    pub(crate) volume_offset: u64,
    pub(crate) bytes: Vec<u8>,
}

pub(crate) fn plan_file_rewrite(
    partition: &LinuxPartition,
    path: &str,
    content: &[u8],
) -> Result<Vec<VolumePatch>, EmulationBypassError> {
    let pairs = match &partition.fs {
        LinuxFilesystem::Ext4(fs) => {
            require_clean_journal(fs)?;
            let old_len = fs
                .file_size_by_path(path)
                .map_err(|error| EmulationBypassError::EvidenceRead(error.to_string()))?;
            if old_len != content.len() as u64 {
                return Err(EmulationBypassError::Unsupported(
                    "network profile rewrite must preserve file size".to_string(),
                ));
            }
            let extents = fs
                .file_extent_map(path)
                .map_err(|error| EmulationBypassError::Unsupported(error.to_string()))?;
            extent_range_patches(&extents, 0, content.len() as u64, Some(content))?
        }
        LinuxFilesystem::Xfs(fs) => fs
            .plan_in_place_file_rewrite(path, content)
            .map_err(map_xfs_rewrite_error)?
            .patches
            .into_iter()
            .map(|patch| (patch.volume_offset, patch.bytes))
            .collect(),
    };
    Ok(pairs
        .into_iter()
        .map(|(volume_offset, bytes)| VolumePatch {
            volume_offset,
            bytes,
        })
        .collect())
}

/// Ext4 shadow edits are deliberately size-preserving: changing the inode
/// size would require an additional metadata transaction and block-allocation
/// update.  A shorter replacement is padded with blank lines, which the
/// shadow grammar ignores.  Growing content remains unsupported.
pub(crate) fn fit_shadow_content(
    partition: &LinuxPartition,
    content: String,
) -> Result<String, EmulationBypassError> {
    let LinuxFilesystem::Ext4(fs) = &partition.fs else {
        return Ok(content);
    };
    let old_len = fs
        .file_size_by_path(SHADOW_PATH)
        .map_err(|error| EmulationBypassError::EvidenceRead(error.to_string()))?;
    let new_len = content.len() as u64;
    if new_len > old_len {
        return Err(EmulationBypassError::Unsupported(format!(
            "the ext4 shadow rewrite must preserve its size to avoid unjournaled inode metadata edits (old={old_len}, new={new_len})"
        )));
    }
    let padding = usize::try_from(old_len - new_len).map_err(|_| {
        EmulationBypassError::Unsupported("ext4 shadow padding is too large".into())
    })?;
    if padding == 0 {
        return Ok(content);
    }
    let mut fitted = String::with_capacity(content.len() + padding);
    fitted.push_str(&content);
    fitted.extend(std::iter::repeat_n('\n', padding));
    Ok(fitted)
}

pub(crate) fn plan_ext4_rewrite(
    fs: &inspection::Ext4Reader,
    content: &[u8],
) -> Result<Vec<(u64, Vec<u8>)>, EmulationBypassError> {
    require_clean_journal(fs)?;
    let old_len = fs
        .file_size_by_path(SHADOW_PATH)
        .map_err(|error| EmulationBypassError::EvidenceRead(error.to_string()))?;
    if content.len() as u64 != old_len {
        return Err(EmulationBypassError::Unsupported(
            format!(
                "the ext4 shadow rewrite must preserve its size to avoid unjournaled inode metadata edits (old={old_len}, new={})",
                content.len()
            ),
        ));
    }
    let extents = fs
        .file_extent_map(SHADOW_PATH)
        .map_err(|error| EmulationBypassError::Unsupported(error.to_string()))?;
    extent_range_patches(&extents, 0, content.len() as u64, Some(content))
}

// The guest kernel replays a dirty jbd2 journal on mount and can restore the
// original shadow content behind the overlay's back, so a journal that is not
// provably clean fails closed. Unlike XFS there is no ext4 log-clearing
// repair path to offer instead.
fn require_clean_journal(fs: &inspection::Ext4Reader) -> Result<(), EmulationBypassError> {
    match fs.journal_replay_required() {
        Ok(false) => Ok(()),
        Ok(true) => Err(EmulationBypassError::Unsupported(
            "the ext4 journal holds transactions the guest kernel would replay, which can restore the original /etc/shadow".to_string(),
        )),
        Err(error) => Err(map_journal_assessment_error(error)),
    }
}

fn map_journal_assessment_error(error: inspection::JournalError) -> EmulationBypassError {
    match error {
        inspection::JournalError::Io(io) => EmulationBypassError::EvidenceRead(io.to_string()),
        other => EmulationBypassError::Unsupported(format!(
            "cannot prove the ext4 journal is clean: {other}"
        )),
    }
}

fn extent_range_patches(
    extents: &[inspection::Ext4FileExtent],
    range_start: u64,
    range_end: u64,
    source: Option<&[u8]>,
) -> Result<Vec<(u64, Vec<u8>)>, EmulationBypassError> {
    let mut patches = Vec::new();
    for extent in extents {
        let extent_end = extent
            .logical_offset
            .checked_add(extent.length)
            .ok_or_else(|| EmulationBypassError::Edit("extent range overflows".into()))?;
        let start = extent.logical_offset.max(range_start);
        let end = extent_end.min(range_end);
        if start >= end {
            continue;
        }
        let volume_offset = extent
            .volume_offset
            .checked_add(start - extent.logical_offset)
            .ok_or_else(|| EmulationBypassError::Edit("extent address overflows".into()))?;
        let bytes = match source {
            Some(bytes) => bytes[start as usize..end as usize].to_vec(),
            None => vec![0; (end - start) as usize],
        };
        patches.push((volume_offset, bytes));
    }
    Ok(patches)
}

pub(crate) fn validate_rewrite_plan(
    disk: &Arc<CowDisk>,
    mapping: &WriteMapping,
    patches: &[VolumePatch],
) -> Result<(), EmulationBypassError> {
    for patch in patches {
        let mut mapped = 0usize;
        while mapped < patch.bytes.len() {
            let position = patch
                .volume_offset
                .checked_add(mapped as u64)
                .ok_or_else(|| EmulationBypassError::Edit("rewrite address overflows".into()))?;
            let (_, run) = mapping.translate_run(disk, position, patch.bytes.len() - mapped)?;
            let chunk = usize::try_from(run)
                .unwrap_or(usize::MAX)
                .min(patch.bytes.len() - mapped);
            if chunk == 0 {
                return Err(EmulationBypassError::Edit(
                    "rewrite patch maps to a zero-length gap".to_string(),
                ));
            }
            mapped += chunk;
        }
    }
    Ok(())
}

pub(crate) fn apply_rewrite_plan(
    disk: &Arc<CowDisk>,
    mapping: &WriteMapping,
    patches: &[VolumePatch],
) -> Result<(), EmulationBypassError> {
    for patch in patches {
        write_patch(disk, mapping, patch)?;
    }
    disk.flush()
        .map_err(|error| EmulationBypassError::OverlayWrite(error.to_string()))
}

fn write_patch(
    disk: &Arc<CowDisk>,
    mapping: &WriteMapping,
    patch: &VolumePatch,
) -> Result<(), EmulationBypassError> {
    let mut written = 0usize;
    while written < patch.bytes.len() {
        let position = patch
            .volume_offset
            .checked_add(written as u64)
            .ok_or_else(|| EmulationBypassError::Edit("rewrite address overflows".into()))?;
        let (absolute, run) = mapping.translate_run(disk, position, patch.bytes.len() - written)?;
        let chunk = usize::try_from(run)
            .unwrap_or(usize::MAX)
            .min(patch.bytes.len() - written);
        disk.write_all_at(absolute, &patch.bytes[written..written + chunk])
            .map_err(|error| EmulationBypassError::OverlayWrite(error.to_string()))?;
        written += chunk;
    }
    Ok(())
}

pub(crate) fn verify_patch_bytes(
    disk: &Arc<CowDisk>,
    mapping: &WriteMapping,
    patches: &[VolumePatch],
) -> Result<(), EmulationBypassError> {
    for patch in patches {
        verify_patch(disk, mapping, patch)?;
    }
    Ok(())
}

fn verify_patch(
    disk: &Arc<CowDisk>,
    mapping: &WriteMapping,
    patch: &VolumePatch,
) -> Result<(), EmulationBypassError> {
    let mut verified = 0usize;
    while verified < patch.bytes.len() {
        let position = patch
            .volume_offset
            .checked_add(verified as u64)
            .ok_or_else(|| EmulationBypassError::Edit("rewrite address overflows".into()))?;
        let (absolute, run) =
            mapping.translate_run(disk, position, patch.bytes.len() - verified)?;
        let chunk = usize::try_from(run)
            .unwrap_or(usize::MAX)
            .min(patch.bytes.len() - verified);
        let mut actual = vec![0; chunk];
        disk.read_exact_at(absolute, &mut actual)
            .map_err(|error| EmulationBypassError::OverlayWrite(error.to_string()))?;
        if actual != patch.bytes[verified..verified + chunk] {
            return Err(EmulationBypassError::OverlayWrite(
                "overlay rewrite patch failed byte-for-byte verification".to_string(),
            ));
        }
        verified += chunk;
    }
    Ok(())
}

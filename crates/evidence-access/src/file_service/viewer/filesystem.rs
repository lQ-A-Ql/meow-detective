use persistence_source::repositories::file_repo::FileRepo;
use source_kernel::partition_probe::ImageFilesystemKind;

use crate::file_service::FileServiceError;

pub(crate) fn mft_file_locator_from_entry_id(entry_id: &str) -> Option<(usize, u64)> {
    let mut parts = entry_id.split(':');
    match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some("mft"), Some(partition), Some(record), None) => {
            Some((partition.parse().ok()?, record.parse().ok()?))
        }
        _ => None,
    }
}

pub(crate) fn resolve_partition_index_for_entry(
    repo: &FileRepo<'_, impl persistence_source::SourceAccessMode>,
    entry: &domain::FileEntry,
) -> Result<Option<usize>, FileServiceError> {
    Ok(repo.find_partition_index_by_id(&entry.id)?)
}

pub(crate) fn format_image_range_error(
    path: &str,
    reasons: &[String],
    fallback_error: Option<&str>,
) -> String {
    const MAX_REASONS: usize = 8;
    const MAX_REASON_LEN: usize = 120;
    const MAX_PATH_LEN: usize = 80;
    let display_path = bounded_text(path, MAX_PATH_LEN);
    let mut summary = reasons
        .iter()
        .take(MAX_REASONS)
        .map(|reason| bounded_text(reason, MAX_REASON_LEN))
        .collect::<Vec<_>>()
        .join("; ");
    if reasons.len() > MAX_REASONS {
        summary.push_str(&format!("; and {} more", reasons.len() - MAX_REASONS));
    }
    match fallback_error {
        Some(fallback) => format!(
            "Cannot open image-backed file '{}' from any partition. Attempts: {}. Fallback error: {}",
            display_path, summary, fallback
        ),
        None => format!(
            "Cannot open image-backed file '{}' from any partition. Attempts: {}",
            display_path, summary
        ),
    }
}

fn bounded_text(value: &str, max_len: usize) -> String {
    if value.len() > max_len {
        format!("{}...", &value[..max_len])
    } else {
        value.to_string()
    }
}

pub(crate) fn is_linux_filesystem_kind(kind: ImageFilesystemKind) -> bool {
    matches!(
        kind,
        ImageFilesystemKind::Ext4
            | ImageFilesystemKind::F2fs
            | ImageFilesystemKind::Erofs
            | ImageFilesystemKind::Xfs
            | ImageFilesystemKind::Btrfs
    )
}

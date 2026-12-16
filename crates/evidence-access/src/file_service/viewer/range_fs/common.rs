use std::path::Path;

use persistence_source::repositories::file_repo::FileRepo;
use persistence_source::SourceReadAccess;
use source_kernel::partition_probe::LvmPhysicalVolumeSource;

use crate::file_service::{
    viewer::{
        descriptor_image_path_candidates, entry_image_path_candidates, exact_partition_candidate,
        published_partition_candidates, resolve_partition_index_for_entry, PreviewDescriptor,
        PreviewPartitionCandidate,
    },
    FileServiceError,
};

pub(super) type ReaderFactory<'a> = dyn FnMut(
        &Path,
        Option<&LvmPhysicalVolumeSource>,
    ) -> std::io::Result<Box<dyn evidence_core::EvidenceReader>>
    + 'a;

pub(super) type CandidateRangeReader = fn(
    &Path,
    &[PreviewPartitionCandidate],
    &[String],
    u64,
    usize,
    &mut ReaderFactory<'_>,
    &mut Vec<String>,
) -> Result<Option<Vec<u8>>, FileServiceError>;

pub(super) fn read_descriptor_range(
    descriptor: &PreviewDescriptor,
    offset: u64,
    length: usize,
    reasons: &mut Vec<String>,
    read_candidates: CandidateRangeReader,
) -> Result<Option<Vec<u8>>, FileServiceError> {
    if !matches!(
        descriptor.source_kind.as_str(),
        "e01" | "raw" | "local_disk"
    ) || descriptor.partition_candidates.is_empty()
    {
        return Ok(None);
    }
    let candidate = exact_partition_candidate(descriptor)?;
    let mut open_reader = |path: &Path, member: Option<&LvmPhysicalVolumeSource>| {
        crate::file_service::viewer::io::open_member_evidence_reader(
            path,
            member,
            &descriptor.source_kind,
            &descriptor.case_id,
        )
    };
    read_candidates(
        Path::new(&descriptor.source_path),
        std::slice::from_ref(candidate),
        &descriptor_image_path_candidates(descriptor),
        offset,
        length,
        &mut open_reader,
        reasons,
    )
}

pub(super) fn read_entry_range(
    conn: &(impl SourceReadAccess + ?Sized),
    repo: &FileRepo<'_, impl persistence_source::SourceAccessMode>,
    entry: &domain::FileEntry,
    offset: u64,
    length: usize,
    read_candidates: CandidateRangeReader,
) -> Result<Option<Vec<u8>>, FileServiceError> {
    let (source_kind, source_path) = repo
        .find_data_source_location(&entry.data_source_id)?
        .ok_or_else(|| FileServiceError::not_found("Data source not found"))?;
    if !matches!(source_kind.as_str(), "e01" | "raw" | "local_disk") {
        return Ok(None);
    }
    let partition_index = resolve_partition_index_for_entry(repo, entry)?;
    let candidates = published_partition_candidates(conn, entry, partition_index)?;
    let mut open_reader = |path: &Path, member: Option<&LvmPhysicalVolumeSource>| {
        crate::file_service::viewer::io::open_member_evidence_reader(path, member, &source_kind, "")
    };
    read_candidates(
        Path::new(&source_path),
        &candidates,
        &entry_image_path_candidates(entry),
        offset,
        length,
        &mut open_reader,
        &mut Vec::new(),
    )
}

pub(super) fn record_failure(reasons: &mut Vec<String>, reason: String, context: &'static str) {
    tracing::warn!(%reason, context);
    reasons.push(reason);
}

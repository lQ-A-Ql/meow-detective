use crate::file_service::{
    viewer::{
        descriptor_image_path_candidates, exact_partition_candidate, PreviewDescriptor,
        PreviewPartitionCandidate, PreviewReadContext,
    },
    FileServiceError,
};

pub(super) type ReaderFactory<'a> = dyn FnMut(
        &PreviewPartitionCandidate,
    ) -> Result<
        (
            Box<dyn evidence_core::EvidenceReader>,
            u64,
            Option<crate::file_service::XfsScratchAllowance>,
        ),
        FileServiceError,
    > + 'a;

pub(super) type CandidateRangeReader = fn(
    &[PreviewPartitionCandidate],
    &[String],
    u64,
    usize,
    &mut ReaderFactory<'_>,
    &mut Vec<String>,
) -> Result<Option<Vec<u8>>, FileServiceError>;

pub(super) fn read_descriptor_range(
    context: &mut impl PreviewReadContext,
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
    let mut open_reader = |candidate: &PreviewPartitionCandidate| {
        let (reader, offset, kind) = context.open_candidate_block_reader(descriptor, candidate)?;
        if kind != candidate.filesystem_kind {
            return Err(FileServiceError::Unsupported(format!(
                "Published filesystem '{}' differs from opened filesystem '{kind}'",
                candidate.filesystem_kind,
            )));
        }
        let xfs_scratch = (kind == crate::datasource_service::ImageFilesystemKind::Xfs)
            .then(|| context.take_xfs_scratch_allowance())
            .flatten();
        Ok((reader, offset, xfs_scratch))
    };
    read_candidates(
        std::slice::from_ref(candidate),
        &descriptor_image_path_candidates(descriptor),
        offset,
        length,
        &mut open_reader,
        reasons,
    )
}

pub(super) fn record_failure(reasons: &mut Vec<String>, reason: String, context: &'static str) {
    tracing::warn!(%reason, context);
    reasons.push(reason);
}

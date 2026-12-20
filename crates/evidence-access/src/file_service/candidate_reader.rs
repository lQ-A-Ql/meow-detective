use crate::datasource_service::{self, ImageFilesystemCandidate};
use domain::DataSourceKind;
use evidence_core::EvidenceReader;
use source_kernel::partition_probe::LvmPhysicalVolumeSource;
use std::path::Path;

pub fn open_image_candidate(
    path: &Path,
    kind: &DataSourceKind,
    candidate: &ImageFilesystemCandidate,
) -> std::io::Result<(Box<dyn EvidenceReader>, u64)> {
    if candidate.lvm_identity.is_none() {
        return datasource_service::open_evidence_reader(path, kind)
            .map(|reader| (reader, candidate.offset));
    }
    let preview = super::filesystem_locators::preview_candidate_for_locator(candidate)
        .map_err(std::io::Error::other)?;
    super::open_candidate_block_reader_with_lvm_cache(
        path,
        &preview,
        &mut |path, source| {
            let kind = match source {
                Some(source) => source.source_kind.as_ref().ok_or_else(|| {
                    std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        "LVM member has no source kind",
                    )
                })?,
                None => kind,
            };
            datasource_service::open_evidence_reader(path, kind)
        },
        &mut crate::lvm::LvmPoolRequestCache::new(),
    )
}

#[cfg(test)]
pub fn open_candidate_block_reader<F>(
    source_path: &Path,
    candidate: &super::viewer::PreviewPartitionCandidate,
    open_reader: &mut F,
) -> std::io::Result<(Box<dyn EvidenceReader>, u64)>
where
    F: FnMut(&Path, Option<&LvmPhysicalVolumeSource>) -> std::io::Result<Box<dyn EvidenceReader>>
        + ?Sized,
{
    open_candidate_block_reader_with_lvm_cache(
        source_path,
        candidate,
        open_reader,
        &mut crate::lvm::LvmPoolRequestCache::new(),
    )
}

pub fn open_candidate_block_reader_with_lvm_cache<F>(
    source_path: &Path,
    candidate: &super::viewer::PreviewPartitionCandidate,
    open_reader: &mut F,
    lvm_cache: &mut crate::lvm::LvmPoolRequestCache,
) -> std::io::Result<(Box<dyn EvidenceReader>, u64)>
where
    F: FnMut(&Path, Option<&LvmPhysicalVolumeSource>) -> std::io::Result<Box<dyn EvidenceReader>>
        + ?Sized,
{
    match &candidate.lvm_identity {
        Some(identity) => lvm_cache
            .open_volume_with_source_reader(source_path, identity, open_reader)
            .map(|reader| (reader, 0)),
        None => open_reader(source_path, None).map(|reader| (reader, candidate.offset)),
    }
}

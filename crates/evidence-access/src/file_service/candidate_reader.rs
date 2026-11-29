use crate::datasource_service::{self, ImageFilesystemCandidate};
use domain::DataSourceKind;
use evidence_core::EvidenceReader;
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
        &mut |path| datasource_service::open_evidence_reader(path, kind),
        &mut super::LvmPoolRequestCache::new(),
    )
}

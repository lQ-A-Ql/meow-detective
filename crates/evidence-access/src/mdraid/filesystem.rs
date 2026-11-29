use std::path::Path;

use evidence_core::FileSystemReader;

use crate::datasource_service::{self, ImageFilesystemProbe};
use crate::file_service::FileServiceError;

pub(super) fn probe_reader<R: std::io::Read + std::io::Seek>(
    reader: &mut R,
    path: &Path,
) -> Result<ImageFilesystemProbe, super::MdRaidPlanError> {
    let mut probe = datasource_service::detect_image_filesystem(reader)?;
    datasource_service::expand_lvm_pool_candidates(
        &mut probe,
        path,
        &domain::DataSourceKind::MdRaid,
    );
    let indices = datasource_service::assign_effective_partition_indices(&probe.candidates);
    for (position, candidate) in probe.candidates.iter_mut().enumerate() {
        candidate.partition_index = Some(datasource_service::effective_partition_index(
            candidate, position, &indices,
        ));
    }
    Ok(probe)
}

pub(crate) fn open_mdraid_partition(
    source_id: &str,
    path: &Path,
    partition_index: Option<usize>,
) -> Result<Box<dyn FileSystemReader + Send>, FileServiceError> {
    super::persisted_inputs::validate(&domain::DataSourceId(source_id.to_owned()), path)
        .map_err(|error| FileServiceError::other(error.to_string()))?;
    crate::file_service::registered_partition::open_registered_partition(
        source_id,
        path,
        partition_index,
    )
}

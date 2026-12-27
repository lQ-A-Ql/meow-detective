use evidence_core::FileSystemReader;

use ::ceph_reconstruction::ceph_reconstruction::DerivedRbdRuntime;

use crate::file_service::{
    viewer::PreviewPartitionCandidate, FileServiceError, XfsScratchAllowance,
};

pub(super) fn map_derived_rbd_error(error: impl std::error::Error + 'static) -> FileServiceError {
    if let Some(resource) = source_kernel::resources::ResourceError::find(&error) {
        return FileServiceError::Io((*resource).into_io());
    }
    FileServiceError::other(error.to_string())
}

pub(super) fn open_derived_filesystem(
    runtime: &DerivedRbdRuntime,
    candidate: &PreviewPartitionCandidate,
    xfs_scratch: Option<XfsScratchAllowance>,
) -> Result<Box<dyn FileSystemReader + Send>, FileServiceError> {
    let reader = runtime.open_reader().map_err(map_derived_rbd_error)?;
    super::native_filesystem::open_preview_filesystem(reader, candidate, xfs_scratch)
}

use evidence_core::FileSystemReader;

use ::ceph_reconstruction::ceph_reconstruction::DerivedRbdRuntime;

use crate::file_service::{
    viewer::PreviewPartitionCandidate, FileServiceError, XfsScratchAllowance,
};

pub(super) fn open_derived_filesystem(
    runtime: &DerivedRbdRuntime,
    candidate: &PreviewPartitionCandidate,
) -> Result<Box<dyn FileSystemReader + Send>, FileServiceError> {
    open_derived_filesystem_with_scratch(runtime, candidate, None)
}

pub(super) fn open_derived_filesystem_with_scratch(
    runtime: &DerivedRbdRuntime,
    candidate: &PreviewPartitionCandidate,
    xfs_scratch: Option<XfsScratchAllowance>,
) -> Result<Box<dyn FileSystemReader + Send>, FileServiceError> {
    let reader = runtime.open_reader().map_err(|error| {
        if let Some(resource) = source_kernel::resources::ResourceError::find(&error) {
            return FileServiceError::Io((*resource).into_io());
        }
        FileServiceError::other(error.to_string())
    })?;
    super::native_filesystem::open_preview_filesystem_with_scratch(reader, candidate, xfs_scratch)
}

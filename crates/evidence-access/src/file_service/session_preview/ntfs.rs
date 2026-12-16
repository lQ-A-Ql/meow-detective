use std::sync::Arc;

use domain::{evidence_io::BoundFilePreview, CaseId};
use fs_ntfs::NtfsTechnicalFile;

use crate::{
    bitlocker_runtime::BitLockerUnlockRegistry,
    file_service::{FileServiceError, PreviewRuntimeRegistry},
};

pub fn ntfs_for_session(
    registry: &PreviewRuntimeRegistry,
    bitlocker: &Arc<BitLockerUnlockRegistry>,
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &std::path::Path,
    case_id: &CaseId,
    handle_id: &str,
) -> Result<BoundFilePreview<NtfsTechnicalFile>, FileServiceError> {
    super::context::with_session_file(
        registry,
        bitlocker,
        connection,
        root,
        case_id,
        handle_id,
        |context, global| {
            crate::file_service::metadata::source_routing::inspect_ntfs_for_context(
                context,
                &global.local_id.0,
            )
        },
    )
}

use std::sync::Arc;

use domain::{evidence_io::BoundFilePreview, CaseId};
use transport::dto::NtfsTechnicalFileDto;

use crate::{
    bitlocker_runtime::BitLockerUnlockRegistry,
    file_service::{FileServiceError, PreviewRuntimeRegistry},
};

pub fn ntfs_for_session(
    registry: &PreviewRuntimeRegistry,
    bitlocker: &Arc<BitLockerUnlockRegistry>,
    connection: &rusqlite::Connection,
    root: &std::path::Path,
    case_id: &CaseId,
    handle_id: &str,
) -> Result<BoundFilePreview<NtfsTechnicalFileDto>, FileServiceError> {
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

use std::sync::Arc;

use domain::registry_browser::RegistryBrowserKey;
use domain::{evidence_io::BoundFilePreview, CaseId};

use crate::{
    bitlocker_runtime::BitLockerUnlockRegistry,
    file_service::{FileServiceError, PreviewRuntimeRegistry},
};

pub fn registry_for_session(
    registry: &PreviewRuntimeRegistry,
    bitlocker: &Arc<BitLockerUnlockRegistry>,
    connection: &rusqlite::Connection,
    root: &std::path::Path,
    case_id: &CaseId,
    handle_id: &str,
    key_path: &str,
) -> Result<BoundFilePreview<RegistryBrowserKey>, FileServiceError> {
    super::context::with_session_file(
        registry,
        bitlocker,
        connection,
        root,
        case_id,
        handle_id,
        |mut context, global| {
            crate::file_service::metadata::source_routing::browse_registry_for_context(
                &mut context,
                &global.local_id.0,
                key_path,
            )
        },
    )
}

use std::{path::Path, sync::Arc};

use domain::{evidence_io::BoundFilePreview, CaseId};
use rusqlite::Connection;

use crate::{
    bitlocker_runtime::BitLockerUnlockRegistry,
    file_service::{FileServiceError, PreviewRuntimeRegistry, SourceReadContext},
    source_db::GlobalFileId,
};

pub(crate) fn with_session_file<T>(
    registry: &PreviewRuntimeRegistry,
    bitlocker: &Arc<BitLockerUnlockRegistry>,
    connection: &Connection,
    root: &Path,
    case_id: &CaseId,
    handle_id: &str,
    read: impl FnOnce(SourceReadContext<'_>, &GlobalFileId) -> Result<T, FileServiceError>,
) -> Result<BoundFilePreview<T>, FileServiceError> {
    let session = registry.get_session(&case_id.0, handle_id)?;
    let scope = session.read_scope()?;
    scope.validate_cached()?;
    let global = GlobalFileId::parse(&domain::FileEntryId(session.global_file_id().to_owned()))?;
    let source = crate::source_db::SourceConnectionManager::new(root.to_owned())
        .open_ready_read_only(connection, case_id, &global.data_source_id)?;
    let context =
        SourceReadContext::new(&source, connection, root, case_id, &global.data_source_id)
            .with_read_scope(scope)?
            .with_bitlocker_runtime(bitlocker.clone())
            .for_bounded_read();
    let value = read(context, &global)?;
    session.validate_read_scope()?;
    Ok(BoundFilePreview {
        value,
        binding: session.binding(None)?,
    })
}

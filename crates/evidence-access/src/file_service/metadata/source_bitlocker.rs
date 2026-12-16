use std::{path::Path, sync::Arc};

use domain::evidence_io::{FileRange, FileRangeRequest};
use domain::{CaseId, DataSourceId};

use crate::{
    bitlocker_runtime::BitLockerUnlockRegistry,
    file_service::{read_file_range_for_case, FileServiceError, SourceReadContext},
};

use super::source_routing::open_source_for_file_id;

fn context<'a>(
    source_conn: &'a (impl persistence_source::SourceReadAccess + ?Sized),
    case_conn: &'a (impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_root: &'a Path,
    case_id: &'a CaseId,
    data_source_id: &'a DataSourceId,
    bitlocker_runtime: &Arc<BitLockerUnlockRegistry>,
) -> Result<SourceReadContext<'a>, FileServiceError> {
    let scope =
        super::source_routing::catalog_scope(case_conn, case_root, case_id, data_source_id)?;
    Ok(
        SourceReadContext::new_bound(source_conn, case_conn, case_root, scope)?
            .with_bitlocker_runtime(bitlocker_runtime.clone()),
    )
}

pub fn read_file_range_for_source_case_with_bitlocker(
    bitlocker_runtime: &Arc<BitLockerUnlockRegistry>,
    case_conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    request: &FileRangeRequest,
) -> Result<FileRange, FileServiceError> {
    let file_id = crate::file_service::viewer::file_id_from_handle(&request.handle_id)?;
    let (global_id, source_conn) = open_source_for_file_id(case_conn, case_root, case_id, file_id)?;
    let mut local_request = request.clone();
    local_request.handle_id = format!("file:{}", global_id.local_id.0);
    read_file_range_for_case(
        context(
            &source_conn,
            case_conn,
            case_root,
            case_id,
            &global_id.data_source_id,
            bitlocker_runtime,
        )?,
        &local_request,
    )
}

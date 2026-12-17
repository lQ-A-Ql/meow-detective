use std::path::Path;

use domain::file_catalog::{FileDirectoryRowsRequest, FileRowsPage, FileRowsRequest};
use domain::{CaseId, DataSourceId, EntryType, FileEntryId};
use persistence_source::repositories::FileRepo;
use persistence_sqlite::CaseReadAccess;
use source_kernel::source_runtime::SourceReadScope;

use super::shared::{catalog_scope, resolve_catalog_file_reference};
use crate::file_service::{get_file_rows_for_request, FileServiceError};
use persistence_source::control::GlobalFileId;

pub fn list_file_entries_page_for_case(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    source_id: &DataSourceId,
    parent_id: Option<&str>,
    offset: u64,
    limit: u32,
) -> Result<FileRowsPage, FileServiceError> {
    get_file_rows_for_source_case(
        case_conn,
        case_root,
        case_id,
        source_id,
        &FileRowsRequest {
            parent_id: parent_id.map(str::to_owned),
            offset,
            limit,
            show_hidden: true,
            ..Default::default()
        },
    )
}

/// Lists an explicit source's root or one of its directories with the caller's options.
pub fn get_file_rows_for_source_case(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    source_id: &DataSourceId,
    request: &FileRowsRequest,
) -> Result<FileRowsPage, FileServiceError> {
    let parent = request
        .parent_id
        .as_ref()
        .map(|id| GlobalFileId::parse(&FileEntryId(id.clone())))
        .transpose()?;
    if let Some(parent) = &parent {
        if parent.data_source_id != *source_id {
            return Err(FileServiceError::security(
                "Directory source does not match",
            ));
        }
    }
    source_kernel::source_db::resolve_ready_source_platform(case_conn, case_id, source_id)?;
    let scope = catalog_scope(case_conn, case_root, case_id, source_id)?;
    rows_from_scope(case_conn, case_root, case_id, scope, parent, request)
}

/// Lists a directory only from the catalog generation carried by its evidence reference.
pub fn get_file_rows_for_directory_ref(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    request: &FileDirectoryRowsRequest,
) -> Result<FileRowsPage, FileServiceError> {
    let (directory, scope) =
        resolve_catalog_file_reference(case_conn, case_root, case_id, &request.directory_ref)?;
    rows_from_scope(
        case_conn,
        case_root,
        case_id,
        scope,
        Some(directory),
        &request.options,
    )
}

fn rows_from_scope(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    scope: SourceReadScope,
    parent: Option<GlobalFileId>,
    request: &FileRowsRequest,
) -> Result<FileRowsPage, FileServiceError> {
    if request.limit == 0 || request.limit > 500 || request.offset > i64::MAX as u64 {
        return Err(FileServiceError::invalid_input("Invalid file page range"));
    }
    let source_id = DataSourceId(scope.source().source_id.clone());
    let mut local = request.clone();
    local.parent_id = parent.as_ref().map(|parent| parent.local_id.0.clone());
    let generation = scope.generation_ref()?;
    // The scope reader already owns a SQLite snapshot and the original generation pin.
    let source = scope.open_control_reader()?;
    if let Some(parent) = &parent {
        let entry = FileRepo::new(&source)
            .find_by_id(&parent.local_id)?
            .ok_or_else(|| {
                FileServiceError::not_found(
                    "Directory no longer exists; refresh the directory and select it again",
                )
            })?;
        if entry.data_source_id != source_id {
            return Err(FileServiceError::security(
                "Directory source does not match",
            ));
        }
        if entry.entry_type != EntryType::Directory {
            return Err(FileServiceError::invalid_input("Parent is not a directory"));
        }
    }
    let mut page = get_file_rows_for_request(&source, &local, &generation)?;
    for row in &mut page.rows {
        super::browse::wrap_row_id(row, &source_id);
    }
    super::digests::apply_file_sha256(case_conn, case_root, case_id, &source_id, &mut page.rows)?;
    scope.validate_full()?;
    Ok(page)
}

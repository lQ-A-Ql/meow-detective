use std::path::Path;

use domain::evidence_lineage::{EvidenceKind, EvidenceRef};
use domain::{CaseId, DataSourceId, FileEntryId};
use persistence_sqlite::CaseReadAccess;

use crate::{
    file_service::{FileServiceError, SourceReadContext},
    source_db::SourceConnectionManager,
};
use persistence_source::control::GlobalFileId;

pub(super) fn source_manager(case_root: &Path) -> SourceConnectionManager {
    SourceConnectionManager::new(case_root.to_path_buf())
}

pub(in crate::file_service::metadata) fn open_source_for_data_source(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    data_source_id: &DataSourceId,
) -> Result<persistence_source::SourceReadSession, FileServiceError> {
    Ok(source_manager(case_root).open_ready_read_only(case_conn, case_id, data_source_id)?)
}

pub fn open_source_for_file_id(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    file_id: &str,
) -> Result<(GlobalFileId, persistence_source::SourceReadSession), FileServiceError> {
    Ok(
        source_manager(case_root).open_ready_for_global_file_id_read_only(
            case_conn,
            case_id,
            &FileEntryId(file_id.to_string()),
        )?,
    )
}

pub fn resolve_catalog_file_reference(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    reference: &EvidenceRef,
) -> Result<
    (
        GlobalFileId,
        source_kernel::source_runtime::read_scope::SourceReadScope,
    ),
    FileServiceError,
> {
    use source_kernel::source_runtime::read_scope::{require_generation, BindingError};
    if reference.kind() != EvidenceKind::File {
        return Err(FileServiceError::invalid_input(
            "evidence reference must identify a file",
        ));
    }
    if reference.case_id() != case_id.0 {
        return Err(FileServiceError::security(
            "file evidence belongs to another case",
        ));
    }
    let generation = reference
        .generation()
        .ok_or_else(|| FileServiceError::invalid_input("file generation is missing"))?;
    let source = generation.source_revision();
    crate::source_db::resolve_ready_source_platform(
        case_conn,
        case_id,
        &DataSourceId(source.source_id.clone()),
    )?;
    let current =
        persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(case_conn)
            .current(&case_id.0, &source.source_id)?
            .0;
    if current != *source {
        return Err(BindingError::Changed.into());
    }
    let scope =
        crate::source_runtime::content::acquire_catalog_scope(case_conn, case_root, source)?;
    require_generation(&scope, generation)?;
    let local = reference
        .local_id()
        .ok_or_else(|| FileServiceError::invalid_input("file entry is missing"))?;
    Ok((
        GlobalFileId::new(
            DataSourceId(source.source_id.clone()),
            FileEntryId(local.to_owned()),
        ),
        scope,
    ))
}

pub(crate) fn catalog_scope(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    source: &DataSourceId,
) -> Result<source_kernel::source_runtime::read_scope::SourceReadScope, FileServiceError> {
    let reference =
        persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(case_conn)
            .current(&case_id.0, &source.0)?
            .0;
    Ok(crate::source_runtime::content::acquire_catalog_scope(
        case_conn, case_root, &reference,
    )?)
}

pub(crate) fn bind_catalog_file_scope(
    scope: source_kernel::source_runtime::read_scope::SourceReadScope,
    source_conn: &(impl persistence_source::SourceReadAccess + ?Sized),
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    global: &GlobalFileId,
    descriptor: &crate::file_service::viewer::PreviewDescriptor,
) -> Result<source_kernel::source_runtime::read_scope::SourceReadScope, FileServiceError> {
    let path = match descriptor.source_kind.as_str() {
        "logical_directory" => {
            let context =
                SourceReadContext::new_bound(source_conn, case_conn, case_root, scope.clone())?;
            Some(crate::file_service::get_file_path_for_entry(
                context,
                &global.local_id.0,
            )?)
        }
        "logical_archive" => Some(std::path::PathBuf::from(&descriptor.source_path)),
        _ => None,
    };
    match path {
        Some(path) => scope.with_backing_files(&[path]).map_err(Into::into),
        None => Ok(scope),
    }
}

pub(super) fn scoped_context<'a>(
    source_conn: &'a (impl persistence_source::SourceReadAccess + ?Sized),
    case_conn: &'a (impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_root: &'a Path,
    scope: source_kernel::source_runtime::read_scope::SourceReadScope,
) -> Result<SourceReadContext<'a>, FileServiceError> {
    SourceReadContext::new_bound(source_conn, case_conn, case_root, scope)
}

use std::{
    path::{Component, Path, PathBuf},
    sync::Arc,
};

use domain::CaseId;
use domain::{evidence_lineage::EvidenceRef, file_catalog::FileExtractionResult};
use persistence_source::repositories::file_repo::FileRepo;
use persistence_sqlite::CaseReadAccess;

use crate::file_service::{FileServiceError, SourceReadContext};

use super::source_routing::{
    bind_catalog_file_scope, open_source_for_data_source, open_source_for_file_id,
    resolve_catalog_file_reference,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FileExtractionDestinationScope {
    External,
    CaseManaged,
}

pub struct CaseFileExtractionRequest<
    'a,
    C: CaseReadAccess + ?Sized = persistence_sqlite::CaseWriteSession,
> {
    pub case_conn: &'a C,
    pub case_root: &'a Path,
    pub case_id: &'a CaseId,
    pub file_ref: &'a EvidenceRef,
    pub destination_path: &'a Path,
    pub overwrite: bool,
    pub destination_scope: FileExtractionDestinationScope,
}

pub fn resolve_managed_export_destination(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    file_ref: &EvidenceRef,
    export_namespace: &str,
    relative_path: Option<&str>,
) -> Result<PathBuf, FileServiceError> {
    if export_namespace.is_empty()
        || Path::new(export_namespace)
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
    {
        return Err(FileServiceError::invalid_input(
            "export namespace must be a relative directory segment",
        ));
    }
    let (global, scope) = resolve_catalog_file_reference(case_conn, case_root, case_id, file_ref)?;
    let source_conn =
        open_source_for_data_source(case_conn, case_root, case_id, &global.data_source_id)?;
    let entry = FileRepo::new(&source_conn)
        .find_by_id(&global.local_id)?
        .ok_or_else(|| FileServiceError::not_found("File entry does not exist"))?;
    let relative = relative_path.unwrap_or(&entry.name);
    if relative.is_empty() || relative.len() > 32_767 || relative.contains('\0') {
        return Err(FileServiceError::invalid_input("relativePath is invalid"));
    }
    let relative_path = Path::new(relative);
    if relative_path.is_absolute()
        || relative_path.components().any(|component| {
            matches!(
                component,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return Err(FileServiceError::invalid_input(
            "relativePath must stay inside the managed exports directory",
        ));
    }
    #[cfg(windows)]
    if relative.contains(':') {
        return Err(FileServiceError::invalid_input(
            "relativePath must not specify a drive or stream",
        ));
    }
    let root = case_root
        .join("exports")
        .join(export_namespace)
        .join(&global.data_source_id.0);
    scope.validate_cached()?;
    let destination = crate::file_service::extraction::prepare_case_managed_export_destination(
        case_conn,
        case_root,
        case_id,
        &root.join(relative_path),
    )?;
    let canonical_root = std::fs::canonicalize(&root)?;
    let parent = destination
        .parent()
        .ok_or_else(|| FileServiceError::invalid_input("export destination has no parent"))?;
    let canonical_parent = std::fs::canonicalize(parent)?;
    if !canonical_parent.starts_with(&canonical_root) {
        return Err(FileServiceError::security(
            "export destination must remain inside the managed exports root",
        ));
    }
    Ok(destination)
}

pub fn extract_file_to_destination_for_case(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    file_ref: &EvidenceRef,
    destination_path: &Path,
    overwrite: bool,
) -> Result<FileExtractionResult, FileServiceError> {
    extract_routed_file(ExtractionRouteRequest {
        bitlocker_runtime: None,
        case_conn,
        case_root,
        case_id,
        file_ref,
        destination_path,
        overwrite,
        case_managed: false,
        progress: None,
    })
}

pub fn extract_file_to_destination_for_case_with_bitlocker(
    bitlocker_runtime: &Arc<crate::bitlocker_runtime::BitLockerUnlockRegistry>,
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    file_ref: &EvidenceRef,
    destination_path: &Path,
    overwrite: bool,
) -> Result<FileExtractionResult, FileServiceError> {
    extract_routed_file(ExtractionRouteRequest {
        bitlocker_runtime: Some(bitlocker_runtime),
        case_conn,
        case_root,
        case_id,
        file_ref,
        destination_path,
        overwrite,
        case_managed: false,
        progress: None,
    })
}

pub fn extract_file_to_destination_for_case_with_bitlocker_and_progress<
    C: CaseReadAccess + ?Sized,
>(
    bitlocker_runtime: &Arc<crate::bitlocker_runtime::BitLockerUnlockRegistry>,
    request: CaseFileExtractionRequest<'_, C>,
    progress: crate::file_service::FileExtractionProgressCallback<'_>,
) -> Result<FileExtractionResult, FileServiceError> {
    extract_routed_file(ExtractionRouteRequest {
        bitlocker_runtime: Some(bitlocker_runtime),
        case_conn: request.case_conn,
        case_root: request.case_root,
        case_id: request.case_id,
        file_ref: request.file_ref,
        destination_path: request.destination_path,
        overwrite: request.overwrite,
        case_managed: request.destination_scope == FileExtractionDestinationScope::CaseManaged,
        progress: Some(progress),
    })
}

struct ExtractionRouteRequest<'a, C: CaseReadAccess + ?Sized> {
    bitlocker_runtime: Option<&'a Arc<crate::bitlocker_runtime::BitLockerUnlockRegistry>>,
    case_conn: &'a C,
    case_root: &'a Path,
    case_id: &'a CaseId,
    file_ref: &'a EvidenceRef,
    destination_path: &'a Path,
    overwrite: bool,
    case_managed: bool,
    progress: Option<crate::file_service::FileExtractionProgressCallback<'a>>,
}

fn extract_routed_file<C: CaseReadAccess + ?Sized>(
    request: ExtractionRouteRequest<'_, C>,
) -> Result<FileExtractionResult, FileServiceError> {
    let (global_id, scope) = resolve_catalog_file_reference(
        request.case_conn,
        request.case_root,
        request.case_id,
        request.file_ref,
    )?;
    let global_file_id = global_id.encode().0;
    let (_, source_conn) = open_source_for_file_id(
        request.case_conn,
        request.case_root,
        request.case_id,
        &global_file_id,
    )?;
    let descriptor = crate::file_service::viewer::preview_descriptor_for_case(
        &source_conn,
        &request.case_id.0,
        &global_id.local_id,
    )?;
    let scope = bind_catalog_file_scope(
        scope,
        &source_conn,
        request.case_conn,
        request.case_root,
        &global_id,
        &descriptor,
    )?;
    let mut context =
        SourceReadContext::new_bound(&source_conn, request.case_conn, request.case_root, scope)?;
    if let Some(runtime) = request.bitlocker_runtime {
        context = context.with_bitlocker_runtime(runtime.clone());
    }
    let destination_scope = if request.case_managed {
        crate::file_service::extraction::policy::DestinationScope::CaseManaged {
            case_conn: request.case_conn.read(),
            case_root: request.case_root,
            case_id: request.case_id,
        }
    } else {
        crate::file_service::extraction::policy::DestinationScope::ExternalCase {
            case_conn: request.case_conn.read(),
            case_root: request.case_root,
            case_id: request.case_id,
        }
    };
    crate::file_service::extraction::extract_source_file(
        &mut context,
        crate::file_service::extraction::SourceExtractionRequest {
            file_ref: request.file_ref,
            local_file_id: &global_id.local_id,
            destination_path: request.destination_path,
            overwrite: request.overwrite,
            destination_scope,
            progress: request.progress,
        },
    )
}

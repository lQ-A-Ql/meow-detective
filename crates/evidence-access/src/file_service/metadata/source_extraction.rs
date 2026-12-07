use std::{path::Path, sync::Arc};

use domain::CaseId;
use domain::{evidence_lineage::EvidenceRef, file_catalog::FileExtractionResult};
use rusqlite::Connection;

use crate::file_service::{FileServiceError, SourceReadContext};

use super::source_routing::{
    bind_catalog_file_scope, open_source_for_file_id, resolve_catalog_file_reference,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FileExtractionDestinationScope {
    External,
    CaseManaged,
}

pub struct CaseFileExtractionRequest<'a> {
    pub case_conn: &'a Connection,
    pub case_root: &'a Path,
    pub case_id: &'a CaseId,
    pub file_ref: &'a EvidenceRef,
    pub destination_path: &'a Path,
    pub overwrite: bool,
    pub destination_scope: FileExtractionDestinationScope,
}

pub fn extract_file_to_destination_for_case(
    case_conn: &Connection,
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
    case_conn: &Connection,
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

pub fn extract_file_to_destination_for_case_with_bitlocker_and_progress(
    bitlocker_runtime: &Arc<crate::bitlocker_runtime::BitLockerUnlockRegistry>,
    request: CaseFileExtractionRequest<'_>,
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

pub fn extract_file_to_managed_destination_for_case(
    bitlocker_runtime: Option<&Arc<crate::bitlocker_runtime::BitLockerUnlockRegistry>>,
    case_conn: &Connection,
    case_root: &Path,
    case_id: &CaseId,
    file_ref: &EvidenceRef,
    destination_path: &Path,
    overwrite: bool,
) -> Result<FileExtractionResult, FileServiceError> {
    extract_routed_file(ExtractionRouteRequest {
        bitlocker_runtime,
        case_conn,
        case_root,
        case_id,
        file_ref,
        destination_path,
        overwrite,
        case_managed: true,
        progress: None,
    })
}

struct ExtractionRouteRequest<'a> {
    bitlocker_runtime: Option<&'a Arc<crate::bitlocker_runtime::BitLockerUnlockRegistry>>,
    case_conn: &'a Connection,
    case_root: &'a Path,
    case_id: &'a CaseId,
    file_ref: &'a EvidenceRef,
    destination_path: &'a Path,
    overwrite: bool,
    case_managed: bool,
    progress: Option<crate::file_service::FileExtractionProgressCallback<'a>>,
}

fn extract_routed_file(
    request: ExtractionRouteRequest<'_>,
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
        request.case_id,
        &global_id,
        &descriptor,
    )?;
    let mut context = SourceReadContext::new(
        &source_conn,
        request.case_conn,
        request.case_root,
        request.case_id,
        &global_id.data_source_id,
    )
    .with_read_scope(scope)?;
    if let Some(runtime) = request.bitlocker_runtime {
        context = context.with_bitlocker_runtime(runtime.clone());
    }
    let destination_scope = if request.case_managed {
        crate::file_service::extraction::policy::DestinationScope::CaseManaged {
            case_conn: request.case_conn,
            case_root: request.case_root,
            case_id: request.case_id,
        }
    } else {
        crate::file_service::extraction::policy::DestinationScope::ExternalCase {
            case_conn: request.case_conn,
            case_root: request.case_root,
            case_id: request.case_id,
        }
    };
    crate::file_service::extraction::extract_source_file(
        &mut context,
        crate::file_service::extraction::SourceExtractionRequest {
            global_file_id: &global_file_id,
            local_file_id: &global_id.local_id,
            destination_path: request.destination_path,
            overwrite: request.overwrite,
            destination_scope,
            progress: request.progress,
        },
    )
}

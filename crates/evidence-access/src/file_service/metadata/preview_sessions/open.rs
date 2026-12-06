use std::{path::Path, sync::Arc};

use domain::evidence_io::FileHandleInfo;
use domain::CaseId;

use ::ceph_reconstruction::ceph_reconstruction::open_cephfs_file_reader;

use crate::{
    file_service::{
        metadata::source_routing::open_source_for_file_id,
        preview_runtime::{PreparedFile, PreparedSourceFile, PreviewScopeToken, PreviewSession},
        viewer::{
            detect_preview_for_file, exact_partition_candidate, mft_file_locator_from_entry_id,
            open_filesystem_reader, preview_descriptor_for_case, DetectedPreview,
            PreviewDescriptor, PreviewReadContext,
        },
        FileServiceError, PreviewRuntimeRegistry, SourceReadContext,
    },
    source_db::GlobalFileId,
};

pub fn open_preview_session_for_case(
    registry: &PreviewRuntimeRegistry,
    case_conn: &rusqlite::Connection,
    case_root: &Path,
    case_id: &CaseId,
    file_id: &str,
) -> Result<FileHandleInfo, FileServiceError> {
    open_preview_session_internal(registry, case_conn, case_root, case_id, file_id, None)
}

pub fn open_preview_session_for_case_with_bitlocker(
    bitlocker_runtime: &Arc<crate::bitlocker_runtime::BitLockerUnlockRegistry>,
    registry: &PreviewRuntimeRegistry,
    case_conn: &rusqlite::Connection,
    case_root: &Path,
    case_id: &CaseId,
    file_id: &str,
) -> Result<FileHandleInfo, FileServiceError> {
    open_preview_session_internal(
        registry,
        case_conn,
        case_root,
        case_id,
        file_id,
        Some(bitlocker_runtime),
    )
}

struct OpenedPreview {
    global_id: GlobalFileId,
    descriptor: PreviewDescriptor,
    detected: Option<DetectedPreview>,
    effective_mime: Option<String>,
    global_file_id: String,
    read_scope: source_kernel::source_runtime::read_scope::SourceReadScope,
}

fn open_preview_session_internal(
    registry: &PreviewRuntimeRegistry,
    case_conn: &rusqlite::Connection,
    case_root: &Path,
    case_id: &CaseId,
    file_id: &str,
    bitlocker_runtime: Option<&Arc<crate::bitlocker_runtime::BitLockerUnlockRegistry>>,
) -> Result<FileHandleInfo, FileServiceError> {
    let parsed = GlobalFileId::parse(&domain::FileEntryId(file_id.into()))?;
    let reference =
        persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(case_conn)
            .current(&case_id.0, &parsed.data_source_id.0)?
            .0;
    let read_scope =
        crate::source_runtime::content::acquire_catalog_scope(case_conn, case_root, &reference)?;
    let (global_id, source_conn) = open_source_for_file_id(case_conn, case_root, case_id, file_id)?;
    let scope = registry.begin_session(case_id, &global_id.data_source_id)?;
    let opened = resolve_opened_preview(
        &source_conn,
        case_conn,
        case_root,
        case_id,
        global_id,
        bitlocker_runtime,
        read_scope,
    )?;
    let prepared_file = build_prepared_file(
        bitlocker_runtime,
        &source_conn,
        case_conn,
        case_root,
        case_id,
        &opened,
    )?;
    let session = build_preview_session(
        SessionBuildContext {
            registry,
            scope: &scope,
            source_conn: &source_conn,
            case_conn,
            case_root,
            case_id,
            opened: &opened,
            bitlocker_runtime,
        },
        prepared_file,
    )?;
    opened.read_scope.validate_full()?;
    let session = session.with_read_scope(opened.read_scope.clone());
    let handle_id = registry.insert_session(&scope, session)?;
    Ok(FileHandleInfo {
        handle_id,
        size: opened.descriptor.size,
        mime: opened.effective_mime,
        preview_kind: opened.detected.as_ref().map(|value| value.kind),
    })
}

fn resolve_opened_preview(
    source_conn: &rusqlite::Connection,
    case_conn: &rusqlite::Connection,
    case_root: &Path,
    case_id: &CaseId,
    global_id: GlobalFileId,
    bitlocker_runtime: Option<&Arc<crate::bitlocker_runtime::BitLockerUnlockRegistry>>,
    read_scope: source_kernel::source_runtime::read_scope::SourceReadScope,
) -> Result<OpenedPreview, FileServiceError> {
    let descriptor = preview_descriptor_for_case(source_conn, &case_id.0, &global_id.local_id)?;
    let logical_path = match descriptor.source_kind.as_str() {
        "logical_directory" => {
            let context = SourceReadContext::new(
                source_conn,
                case_conn,
                case_root,
                case_id,
                &global_id.data_source_id,
            )
            .with_read_scope(read_scope.clone())?;
            Some(crate::file_service::get_file_path_for_entry(
                context,
                &global_id.local_id.0,
            )?)
        }
        "logical_archive" => Some(std::path::PathBuf::from(&descriptor.source_path)),
        _ => None,
    };
    let read_scope = match logical_path {
        Some(path) => read_scope.with_backing_files(&[path])?,
        None => read_scope,
    };
    let detected = detect_preview(
        source_conn,
        case_conn,
        case_root,
        case_id,
        &global_id,
        bitlocker_runtime,
        &read_scope,
    )?;
    let effective_mime = detected
        .as_ref()
        .map(|value| value.mime.to_string())
        .or_else(|| descriptor.mime.clone());
    let global_file_id =
        GlobalFileId::new(global_id.data_source_id.clone(), global_id.local_id.clone())
            .encode()
            .0;
    Ok(OpenedPreview {
        global_id,
        descriptor,
        detected,
        effective_mime,
        global_file_id,
        read_scope,
    })
}

fn detect_preview(
    source_conn: &rusqlite::Connection,
    case_conn: &rusqlite::Connection,
    case_root: &Path,
    case_id: &CaseId,
    global_id: &GlobalFileId,
    bitlocker_runtime: Option<&Arc<crate::bitlocker_runtime::BitLockerUnlockRegistry>>,
    read_scope: &source_kernel::source_runtime::read_scope::SourceReadScope,
) -> Result<Option<DetectedPreview>, FileServiceError> {
    let context = SourceReadContext::new(
        source_conn,
        case_conn,
        case_root,
        case_id,
        &global_id.data_source_id,
    )
    .with_read_scope(read_scope.clone())?
    .for_bounded_read();
    let mut context = match bitlocker_runtime {
        Some(runtime) => context.with_bitlocker_runtime(runtime.clone()),
        None => context,
    };
    detect_preview_for_file(&mut context, &global_id.local_id.0)
}

fn build_prepared_file(
    bitlocker_runtime: Option<&Arc<crate::bitlocker_runtime::BitLockerUnlockRegistry>>,
    source_conn: &rusqlite::Connection,
    case_conn: &rusqlite::Connection,
    case_root: &Path,
    case_id: &CaseId,
    opened: &OpenedPreview,
) -> Result<Option<PreparedFile>, FileServiceError> {
    if opened.descriptor.size == 0 {
        return Ok(None);
    }
    prepare_local_preview_file(
        bitlocker_runtime,
        source_conn,
        case_conn,
        case_root,
        case_id,
        opened,
    )
}

struct SessionBuildContext<'a, 'registry> {
    registry: &'a PreviewRuntimeRegistry,
    scope: &'a PreviewScopeToken<'registry>,
    source_conn: &'a rusqlite::Connection,
    case_conn: &'a rusqlite::Connection,
    case_root: &'a Path,
    case_id: &'a CaseId,
    opened: &'a OpenedPreview,
    bitlocker_runtime: Option<&'a Arc<crate::bitlocker_runtime::BitLockerUnlockRegistry>>,
}

fn build_preview_session(
    context: SessionBuildContext<'_, '_>,
    prepared_file: Option<PreparedFile>,
) -> Result<PreviewSession, FileServiceError> {
    let SessionBuildContext {
        registry,
        scope,
        source_conn,
        case_conn,
        case_root,
        case_id,
        opened,
        bitlocker_runtime,
    } = context;
    let descriptor = &opened.descriptor;
    if descriptor.size == 0 {
        return Ok(PreviewSession::metadata_only(
            case_id.0.clone(),
            opened.global_id.data_source_id.0.clone(),
            opened.global_file_id.clone(),
            descriptor.size,
            opened.effective_mime.clone(),
        ));
    }
    if let Some(file) = prepared_file {
        return Ok(PreviewSession::prepared_file(
            case_id.0.clone(),
            opened.global_id.data_source_id.0.clone(),
            opened.global_file_id.clone(),
            descriptor.size,
            opened.effective_mime.clone(),
            file,
        ));
    }
    if descriptor.source_kind == "ceph_rbd" {
        return build_ceph_rbd_session(
            registry,
            scope,
            source_conn,
            case_conn,
            case_root,
            case_id,
            opened,
        );
    }
    if descriptor.source_kind == "ceph_fs" {
        return build_ceph_fs_session(case_conn, case_root, case_id, opened);
    }
    let file = PreparedSourceFile::open(
        case_root,
        case_id,
        &opened.global_id.data_source_id,
        opened.global_id.local_id.clone(),
        opened.read_scope.clone(),
        bitlocker_runtime,
    )?;
    Ok(PreviewSession::prepared_source(
        case_id.0.clone(),
        opened.global_id.data_source_id.0.clone(),
        opened.global_file_id.clone(),
        descriptor.size,
        opened.effective_mime.clone(),
        file,
    ))
}

fn build_ceph_rbd_session(
    registry: &PreviewRuntimeRegistry,
    scope: &PreviewScopeToken<'_>,
    source_conn: &rusqlite::Connection,
    case_conn: &rusqlite::Connection,
    case_root: &Path,
    case_id: &CaseId,
    opened: &OpenedPreview,
) -> Result<PreviewSession, FileServiceError> {
    let descriptor = &opened.descriptor;
    let runtime = registry.resolve_derived_runtime(
        case_conn,
        case_root,
        case_id,
        &opened.global_id.data_source_id,
        scope,
    )?;
    let candidate = exact_partition_candidate(descriptor)?;
    let filesystem = registry.resolve_derived_filesystem(
        source_conn,
        &opened.global_id.data_source_id,
        &runtime,
        candidate,
        scope,
    )?;
    PreviewSession::prepared_ceph(
        case_id.0.clone(),
        opened.global_file_id.clone(),
        descriptor.size,
        opened.effective_mime.clone(),
        runtime.lineage_fingerprint().to_string(),
        filesystem,
        descriptor,
    )
}

fn build_ceph_fs_session(
    case_conn: &rusqlite::Connection,
    case_root: &Path,
    case_id: &CaseId,
    opened: &OpenedPreview,
) -> Result<PreviewSession, FileServiceError> {
    let descriptor = &opened.descriptor;
    let reader = open_cephfs_file_reader(
        case_conn,
        case_root,
        case_id,
        &opened.global_id.data_source_id,
        &crate::file_service::cephfs_adapter::file_read_request(descriptor)?,
    )?;
    Ok(PreviewSession::prepared_cephfs(
        case_id.0.clone(),
        opened.global_file_id.clone(),
        descriptor.size,
        opened.effective_mime.clone(),
        descriptor,
        reader,
    ))
}

fn prepare_local_preview_file(
    bitlocker_runtime: Option<&Arc<crate::bitlocker_runtime::BitLockerUnlockRegistry>>,
    source_conn: &rusqlite::Connection,
    case_conn: &rusqlite::Connection,
    case_root: &Path,
    case_id: &CaseId,
    opened: &OpenedPreview,
) -> Result<Option<PreparedFile>, FileServiceError> {
    let prepared_bitlocker = prepare_bitlocker_ntfs_file(
        bitlocker_runtime,
        source_conn,
        case_conn,
        case_root,
        case_id,
        opened,
    )?;
    if prepared_bitlocker.is_some() {
        return Ok(prepared_bitlocker);
    }
    prepare_native_filesystem_file(source_conn, case_conn, case_root, case_id, opened)
}

fn prepare_bitlocker_ntfs_file(
    runtime: Option<&Arc<crate::bitlocker_runtime::BitLockerUnlockRegistry>>,
    source_conn: &rusqlite::Connection,
    case_conn: &rusqlite::Connection,
    case_root: &Path,
    case_id: &CaseId,
    opened: &OpenedPreview,
) -> Result<Option<PreparedFile>, FileServiceError> {
    let data_source_id = &opened.global_id.data_source_id;
    let descriptor = &opened.descriptor;
    let Some(runtime) = runtime else {
        return Ok(None);
    };
    let Some((partition_index, inode)) = mft_file_locator_from_entry_id(&descriptor.file_id) else {
        return Ok(None);
    };
    let candidate = exact_partition_candidate(descriptor)?;
    if partition_index != candidate.partition_index {
        return Err(FileServiceError::security(
            "MFT file identifier does not match the routed partition",
        ));
    }
    let mut context =
        SourceReadContext::new(source_conn, case_conn, case_root, case_id, data_source_id)
            .with_read_scope(opened.read_scope.clone())?
            .with_bitlocker_runtime(runtime.clone());
    if !context.is_bitlocker_candidate(candidate)? {
        return Ok(None);
    }
    let (reader, filesystem_offset, filesystem_kind) =
        context.open_candidate_for_bounded_read(descriptor, candidate)?;
    if !filesystem_kind.eq_ignore_ascii_case("NTFS") {
        return Ok(None);
    }
    PreparedFile::open_ntfs(reader, filesystem_offset, inode).map(Some)
}

fn prepare_native_filesystem_file(
    source_conn: &rusqlite::Connection,
    case_conn: &rusqlite::Connection,
    case_root: &Path,
    case_id: &CaseId,
    opened: &OpenedPreview,
) -> Result<Option<PreparedFile>, FileServiceError> {
    let data_source_id = &opened.global_id.data_source_id;
    let descriptor = &opened.descriptor;
    if !matches!(
        descriptor.source_kind.as_str(),
        "e01" | "raw" | "local_disk"
    ) {
        return Ok(None);
    }
    let candidate = exact_partition_candidate(descriptor)?;
    let mut context =
        SourceReadContext::new(source_conn, case_conn, case_root, case_id, data_source_id)
            .with_read_scope(opened.read_scope.clone())?;
    if context.is_bitlocker_candidate(candidate)? {
        return Ok(None);
    }
    let (reader, filesystem_offset, filesystem_kind) =
        context.open_candidate_for_bounded_read(descriptor, candidate)?;
    if filesystem_kind.eq_ignore_ascii_case("NTFS") {
        if let Some((partition_index, inode)) = mft_file_locator_from_entry_id(&descriptor.file_id)
        {
            if partition_index != candidate.partition_index {
                return Err(FileServiceError::security(
                    "MFT file identifier does not match the routed partition",
                ));
            }
            return PreparedFile::open_ntfs(reader, filesystem_offset, inode).map(Some);
        }
    }
    let filesystem = open_filesystem_reader(candidate, reader, filesystem_offset)?;
    PreparedFile::open_filesystem(filesystem, descriptor).map(Some)
}

#[cfg(test)]
#[path = "../../../../tests/unit/file_service/preview_sessions_open.rs"]
mod tests;

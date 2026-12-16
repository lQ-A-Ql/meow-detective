use std::{path::Path, sync::Arc};

use domain::evidence_io::FileHandleInfo;
use domain::CaseId;

use ::ceph_reconstruction::ceph_reconstruction::open_cephfs_file_reader;

use crate::file_service::{
    metadata::source_routing::{
        bind_catalog_file_scope, open_source_for_file_id, resolve_catalog_file_reference,
    },
    preview_runtime::{PreparedFile, PreparedSourceFile, PreviewScopeToken, PreviewSession},
    viewer::{
        detect_preview_for_file, exact_partition_candidate, mft_file_locator_from_entry_id,
        open_filesystem_reader, preview_descriptor_for_case, DetectedPreview, PreviewDescriptor,
        PreviewReadContext,
    },
    FileServiceError, PreviewRuntimeRegistry, SourceReadContext,
};
use persistence_source::{control::GlobalFileId, SourceReadAccess};

pub fn open_preview_session_for_case(
    registry: &PreviewRuntimeRegistry,
    case_conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    file_ref: &domain::evidence_lineage::EvidenceRef,
) -> Result<FileHandleInfo, FileServiceError> {
    open_preview_session_internal(registry, case_conn, case_root, case_id, file_ref, None)
}

pub fn open_preview_session_for_case_with_bitlocker(
    bitlocker_runtime: &Arc<crate::bitlocker_runtime::BitLockerUnlockRegistry>,
    registry: &PreviewRuntimeRegistry,
    case_conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    file_ref: &domain::evidence_lineage::EvidenceRef,
) -> Result<FileHandleInfo, FileServiceError> {
    open_preview_session_internal(
        registry,
        case_conn,
        case_root,
        case_id,
        file_ref,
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
    case_conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    file_ref: &domain::evidence_lineage::EvidenceRef,
    bitlocker_runtime: Option<&Arc<crate::bitlocker_runtime::BitLockerUnlockRegistry>>,
) -> Result<FileHandleInfo, FileServiceError> {
    let (global_id, read_scope) =
        resolve_catalog_file_reference(case_conn, case_root, case_id, file_ref)?;
    let (_, source_conn) =
        open_source_for_file_id(case_conn, case_root, case_id, &global_id.encode().0)?;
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
        &opened,
    )?;
    let session = build_preview_session(
        SessionBuildContext {
            registry,
            scope: &scope,
            source_conn: source_conn.read(),
            case_conn: case_conn.read(),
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
    source_conn: &(impl persistence_source::SourceReadAccess + ?Sized),
    case_conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    global_id: GlobalFileId,
    bitlocker_runtime: Option<&Arc<crate::bitlocker_runtime::BitLockerUnlockRegistry>>,
    read_scope: source_kernel::source_runtime::read_scope::SourceReadScope,
) -> Result<OpenedPreview, FileServiceError> {
    let descriptor = preview_descriptor_for_case(source_conn, &case_id.0, &global_id.local_id)?;
    let read_scope = bind_catalog_file_scope(
        read_scope,
        source_conn,
        case_conn,
        case_root,
        &global_id,
        &descriptor,
    )?;
    let detected = detect_preview(
        source_conn,
        case_conn,
        case_root,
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
    source_conn: &(impl persistence_source::SourceReadAccess + ?Sized),
    case_conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_root: &Path,
    global_id: &GlobalFileId,
    bitlocker_runtime: Option<&Arc<crate::bitlocker_runtime::BitLockerUnlockRegistry>>,
    read_scope: &source_kernel::source_runtime::read_scope::SourceReadScope,
) -> Result<Option<DetectedPreview>, FileServiceError> {
    let context =
        SourceReadContext::new_bound(source_conn, case_conn, case_root, read_scope.clone())?
            .for_bounded_read();
    let mut context = match bitlocker_runtime {
        Some(runtime) => context.with_bitlocker_runtime(runtime.clone()),
        None => context,
    };
    detect_preview_for_file(&mut context, &global_id.local_id.0)
}

fn build_prepared_file(
    bitlocker_runtime: Option<&Arc<crate::bitlocker_runtime::BitLockerUnlockRegistry>>,
    source_conn: &(impl persistence_source::SourceReadAccess + ?Sized),
    case_conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_root: &Path,
    opened: &OpenedPreview,
) -> Result<Option<PreparedFile>, FileServiceError> {
    if opened.descriptor.size == 0 {
        return Ok(None);
    }
    prepare_local_preview_file(bitlocker_runtime, source_conn, case_conn, case_root, opened)
}

struct SessionBuildContext<'a, 'registry> {
    registry: &'a PreviewRuntimeRegistry,
    scope: &'a PreviewScopeToken<'registry>,
    source_conn: persistence_source::SourceReadView<'a>,
    case_conn: persistence_sqlite::CaseReadView<'a>,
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
            &source_conn,
            &case_conn,
            case_root,
            case_id,
            opened,
        );
    }
    if descriptor.source_kind == "ceph_fs" {
        return build_ceph_fs_session(&case_conn, case_root, case_id, opened);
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
    source_conn: &(impl persistence_source::SourceReadAccess + ?Sized),
    case_conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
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
    case_conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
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
    source_conn: &(impl persistence_source::SourceReadAccess + ?Sized),
    case_conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_root: &Path,
    opened: &OpenedPreview,
) -> Result<Option<PreparedFile>, FileServiceError> {
    let prepared_bitlocker =
        prepare_bitlocker_ntfs_file(bitlocker_runtime, source_conn, case_conn, case_root, opened)?;
    if prepared_bitlocker.is_some() {
        return Ok(prepared_bitlocker);
    }
    prepare_native_filesystem_file(source_conn, case_conn, case_root, opened)
}

fn prepare_bitlocker_ntfs_file(
    runtime: Option<&Arc<crate::bitlocker_runtime::BitLockerUnlockRegistry>>,
    source_conn: &(impl persistence_source::SourceReadAccess + ?Sized),
    case_conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_root: &Path,
    opened: &OpenedPreview,
) -> Result<Option<PreparedFile>, FileServiceError> {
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
        SourceReadContext::new_bound(source_conn, case_conn, case_root, opened.read_scope.clone())?
            .with_bitlocker_runtime(runtime.clone());
    if !context.is_bitlocker_candidate(candidate)? {
        return Ok(None);
    }
    let (reader, filesystem_offset, filesystem_kind) =
        context.open_candidate_for_bounded_read(descriptor, candidate)?;
    if filesystem_kind != crate::datasource_service::ImageFilesystemKind::Ntfs {
        return Ok(None);
    }
    let reader =
        evidence_core::PartitionWindowReader::new(reader, filesystem_offset, candidate.length)?;
    PreparedFile::open_ntfs(Box::new(reader), 0, inode).map(Some)
}

fn prepare_native_filesystem_file(
    source_conn: &(impl persistence_source::SourceReadAccess + ?Sized),
    case_conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_root: &Path,
    opened: &OpenedPreview,
) -> Result<Option<PreparedFile>, FileServiceError> {
    let descriptor = &opened.descriptor;
    if !matches!(
        descriptor.source_kind.as_str(),
        "e01" | "raw" | "local_disk"
    ) {
        return Ok(None);
    }
    let candidate = exact_partition_candidate(descriptor)?;
    let mut context =
        SourceReadContext::new_bound(source_conn, case_conn, case_root, opened.read_scope.clone())?;
    if context.is_bitlocker_candidate(candidate)? {
        return Ok(None);
    }
    let (reader, filesystem_offset, filesystem_kind) =
        context.open_candidate_for_bounded_read(descriptor, candidate)?;
    if filesystem_kind == crate::datasource_service::ImageFilesystemKind::Ntfs {
        if let Some((partition_index, inode)) = mft_file_locator_from_entry_id(&descriptor.file_id)
        {
            if partition_index != candidate.partition_index {
                return Err(FileServiceError::security(
                    "MFT file identifier does not match the routed partition",
                ));
            }
            let reader = evidence_core::PartitionWindowReader::new(
                reader,
                filesystem_offset,
                candidate.length,
            )?;
            return PreparedFile::open_ntfs(Box::new(reader), 0, inode).map(Some);
        }
    }
    let filesystem = open_filesystem_reader(candidate, reader, filesystem_offset)?;
    PreparedFile::open_filesystem(filesystem, descriptor).map(Some)
}

#[cfg(test)]
#[path = "../../../../tests/unit/file_service/preview_sessions_open.rs"]
mod tests;

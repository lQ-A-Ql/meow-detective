use ::ceph_reconstruction::ceph_reconstruction::CephFsFileReadRequest;

use crate::file_service::{FileServiceError, PreviewDescriptor};

pub(super) fn file_read_request(
    descriptor: &PreviewDescriptor,
) -> Result<CephFsFileReadRequest, FileServiceError> {
    if descriptor.source_kind != "ceph_fs" {
        return Err(FileServiceError::other(
            "File descriptor is not bound to a CephFS source",
        ));
    }
    let file = descriptor.ceph_fs.as_ref().ok_or_else(|| {
        FileServiceError::other("CephFS preview descriptor is missing its file locator")
    })?;
    Ok(CephFsFileReadRequest {
        data_source_id: domain::DataSourceId(descriptor.data_source_id.clone()),
        size: descriptor.size,
        filesystem_identity: file.filesystem_identity.clone(),
        filesystem_id: file.filesystem_id,
        fsmap_epoch: file.fsmap_epoch,
        inode: file.inode,
        stripe_unit: file.stripe_unit,
        stripe_count: file.stripe_count,
        object_size: file.object_size,
        pool_id: file.pool_id,
        pool_namespace: file.pool_namespace.clone(),
        inline_data: file.inline_data.clone(),
        sparse_extents: file.sparse_extents.clone(),
        projection_sha256: file.projection_sha256.clone(),
    })
}

pub(crate) fn open_evidence_file(
    case_conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_root: &std::path::Path,
    source: &domain::structure::SourceRevisionRef,
    file_id: &domain::FileEntryId,
) -> Result<Box<dyn evidence_core::EvidenceReader>, FileServiceError> {
    let case_id = domain::CaseId(source.case_id.clone());
    let source_id = domain::DataSourceId(source.source_id.clone());
    let ready = source_kernel::source_db::open_ready_source_read_only_by_id(
        case_conn, case_root, &case_id, &source_id,
    )
    .map_err(|error| FileServiceError::other(error.to_string()))?;
    open_evidence_file_with_control(case_conn, case_root, source, &ready.connection, file_id)
}

pub(crate) fn open_evidence_file_with_control(
    case_conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_root: &std::path::Path,
    source: &domain::structure::SourceRevisionRef,
    control: &(impl persistence_source::SourceReadAccess + ?Sized),
    file_id: &domain::FileEntryId,
) -> Result<Box<dyn evidence_core::EvidenceReader>, FileServiceError> {
    let case_id = domain::CaseId(source.case_id.clone());
    let source_id = domain::DataSourceId(source.source_id.clone());
    if persistence_source::control::identity::source_id(control)?.as_deref()
        != Some(source_id.0.as_str())
    {
        return Err(FileServiceError::security(
            "CephFS source control belongs to another source",
        ));
    }
    let scope =
        crate::source_runtime::content::acquire_catalog_scope(case_conn, case_root, source)?;
    let mut context =
        super::SourceReadContext::new_bound(control, case_conn, case_root, scope.clone())?;
    let descriptor = super::viewer::descriptor_for_file_with_cache(&mut context, file_id)?;
    if descriptor.data_source_id != source.source_id {
        return Err(FileServiceError::security(
            "file target belongs to another source",
        ));
    }
    let request = file_read_request(&descriptor)?;
    let reader = ceph_reconstruction::ceph_reconstruction::open_cephfs_file_reader(
        case_conn, case_root, &case_id, &source_id, &request,
    )?;
    scope
        .wrap(Box::new(
            ceph_reconstruction::ceph_reconstruction::CephFsEvidenceReader::new(
                reader,
                descriptor.size,
            ),
        ))
        .map_err(Into::into)
}

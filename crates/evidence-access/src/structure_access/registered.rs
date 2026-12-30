use std::{
    path::Path,
    sync::{atomic::AtomicBool, Arc},
};

use domain::{
    structure::{ReadDemand, ReadOperationPlan},
    CaseId, DataSourceId, DataSourceKind, FileEntryId,
};
use evidence_core::EvidenceReader;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::repositories::StorageObjectRepo;
use source_kernel::source_runtime::SourceReadScope;
use source_kernel::source_runtime::ValidatedReceipt;
use source_kernel::source_runtime::VerificationBatch;
use source_kernel::source_runtime::VerificationRequest;

use super::{TargetAccessError, TargetAccessPlan};
use crate::source_runtime::content::PreparedContent;

mod rbd;
mod selection;
pub use selection::{
    plan_registered_access_with_plan, verify_registered_access_with_plan,
    verify_registered_access_with_prepared, verify_registered_access_with_scope,
};

pub const CEPHFS_FILE_TARGET_PREFIX: &str = "cephfs-file-v1:";
pub const BTRFS_FILE_TARGET_PREFIX: &str = "btrfs-file-v1:";
pub const REGISTERED_READ_POLICY: &str = "registered-range-v1";

pub struct RegisteredAccessRequest {
    pub demand: ReadDemand,
    pub file_id: Option<FileEntryId>,
}

pub fn plan_registered_access(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    request: RegisteredAccessRequest,
    cancel: &AtomicBool,
) -> Result<TargetAccessPlan, TargetAccessError> {
    selection::plan(conn, root, request, None, cancel)
}

pub(super) fn plan_registered_access_with_content(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    request: RegisteredAccessRequest,
    content: PreparedContent,
    cancel: &AtomicBool,
) -> Result<TargetAccessPlan, TargetAccessError> {
    selection::plan_with_content(conn, root, request, None, Some(content), cancel)
}

#[allow(clippy::too_many_arguments)]
pub fn verify_registered_access(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    request: RegisteredAccessRequest,
    batch: &VerificationBatch,
    adapter_version: &str,
    expected_sha256: Option<&str>,
    fresh: bool,
    cancel: &AtomicBool,
) -> Result<Arc<ValidatedReceipt>, TargetAccessError> {
    selection::verify(
        conn,
        root,
        request,
        None,
        batch,
        adapter_version,
        expected_sha256,
        fresh,
        cancel,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn verify_registered_access_in_scope(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    request: &RegisteredAccessRequest,
    scope: SourceReadScope,
    selected: Option<&ReadOperationPlan>,
    batch: &VerificationBatch,
    adapter_version: &str,
    expected_sha256: Option<&str>,
    fresh: bool,
    cancel: &AtomicBool,
    open: impl FnOnce() -> Result<Box<dyn EvidenceReader>, TargetAccessError>,
) -> Result<Arc<ValidatedReceipt>, TargetAccessError> {
    super::plan::check_cancel(cancel)?;
    source_kernel::source_runtime::check_active(cancel, request.demand.deadline_unix_ms)?;
    validate_target(conn, root, request)?;
    if scope.source() != &request.demand.source_revision {
        return Err(TargetAccessError::UnsupportedTarget);
    }
    if fresh || batch.requires_input_verification() {
        scope.validate_full()?;
        super::deep::verify_inputs(conn, root, &request.demand, batch, cancel)?;
    }
    // VerificationBatch validates the complete scope before looking up a receipt.
    Ok(batch.verify(
        scope,
        VerificationRequest {
            demand: &request.demand,
            adapter_version,
            policy_version: REGISTERED_READ_POLICY,
            expected_sha256,
            fresh,
            selected_plan: selected,
        },
        cancel,
        || open().map_err(std::io::Error::other),
    )?)
}

fn validate_target(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    request: &RegisteredAccessRequest,
) -> Result<(), TargetAccessError> {
    let source = &request.demand.source_revision;
    let revisions = SourceRevisionRepo::new(conn);
    revisions.require_current(source)?;
    request.demand.ranges.validate()?;
    if let Some(file) = &request.file_id {
        let prefix =
            match DataSourceRepo::new(conn).source_kind(&DataSourceId(source.source_id.clone()))? {
                DataSourceKind::CephFs => CEPHFS_FILE_TARGET_PREFIX,
                DataSourceKind::BtrfsPool => BTRFS_FILE_TARGET_PREFIX,
                _ => return Err(TargetAccessError::UnsupportedTarget),
            };
        if request.demand.target_fingerprint != format!("{prefix}{}", file.0) {
            return Err(TargetAccessError::UnsupportedTarget);
        }
        return Ok(());
    }
    let version =
        StorageObjectRepo::new(conn).version_for_source(&source.case_id, &source.source_id)?;
    if version
        .as_ref()
        .is_some_and(|version| version.mapping_digest == request.demand.target_fingerprint)
        || request.demand.target_fingerprint
            == format!("source-revision:{}:{}", source.source_id, source.revision)
    {
        return Ok(());
    }
    let control = persistence_source::SourceReadSession::open_registered(
        conn,
        root,
        &DataSourceId(source.source_id.clone()),
    )?;
    for partition in crate::partition_query_service::PartitionQueryRepo::new(&control)
        .find_by_data_source(&source.source_id)?
    {
        let fingerprint = format!(
            "filesystem-window-v1:{}:{}:{}",
            source.source_id,
            partition.partition_index,
            partition.filesystem.as_deref().unwrap_or_default()
        );
        if fingerprint != request.demand.target_fingerprint {
            continue;
        }
        let end = partition
            .offset
            .checked_add(partition.length)
            .ok_or(TargetAccessError::UnsupportedTarget)?;
        if request
            .demand
            .ranges
            .ranges()
            .iter()
            .all(|range| range.start() >= partition.offset && range.end() <= end)
        {
            return Ok(());
        }
    }
    Err(TargetAccessError::UnsupportedTarget)
}

fn open_reader(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    request: &RegisteredAccessRequest,
    cancel: &AtomicBool,
    scope: &SourceReadScope,
    selected: Option<super::read_operations::selected::PreparedReadPlan>,
) -> Result<Box<dyn EvidenceReader>, TargetAccessError> {
    let reference = &request.demand.source_revision;
    let source_id = DataSourceId(reference.source_id.clone());
    let case_id = CaseId(reference.case_id.clone());
    let repo = DataSourceRepo::new(conn);
    if repo.case_id(&source_id)? != case_id {
        return Err(TargetAccessError::UnsupportedTarget);
    }
    let kind = repo.source_kind(&source_id)?;
    if matches!(kind, DataSourceKind::Raw | DataSourceKind::E01) {
        SourceRevisionRepo::new(conn).require_current(reference)?;
    } else {
        require_publication(conn, root, &case_id, &source_id)?;
    }
    if kind == DataSourceKind::BtrfsPool {
        let file_id = request
            .file_id
            .as_ref()
            .ok_or(TargetAccessError::UnsupportedTarget)?;
        return crate::file_service::btrfs_adapter::open_evidence_file(
            conn,
            root,
            reference,
            file_id,
            selected.map(|prepared| prepared.plan),
            cancel,
        )
        .map_err(|error| TargetAccessError::Io(std::io::Error::other(error)));
    }
    if kind == DataSourceKind::CephFs {
        let file_id = request
            .file_id
            .as_ref()
            .ok_or(TargetAccessError::UnsupportedTarget)?;
        return crate::file_service::cephfs_adapter::open_evidence_file(
            conn, root, reference, file_id,
        )
        .map_err(|error| TargetAccessError::Io(std::io::Error::other(error)));
    }
    if request.file_id.is_some() {
        return Err(TargetAccessError::UnsupportedTarget);
    }
    if matches!(
        kind,
        DataSourceKind::MdRaid | DataSourceKind::LvmLogicalVolume
    ) {
        return Ok(Box::new(
            super::operation_reader::OperationReader::open(
                conn,
                root,
                &request.demand,
                selected.ok_or(TargetAccessError::UnsupportedTarget)?,
            )
            .map_err(|error| TargetAccessError::Io(std::io::Error::other(error)))?,
        ));
    }
    if kind == DataSourceKind::CephRbd {
        return rbd::open(
            conn,
            root,
            scope,
            selected.ok_or(TargetAccessError::UnsupportedTarget)?.plan,
        );
    }
    let path = std::path::PathBuf::from(repo.source_path(&source_id)?);
    match kind {
        DataSourceKind::Raw | DataSourceKind::E01 | DataSourceKind::LocalDisk => {}
        _ => return Err(TargetAccessError::UnsupportedTarget),
    }
    let factory =
        crate::source_runtime::factory::open_factory_for_case(&path, &kind, cancel, &case_id.0)?;
    if matches!(kind, DataSourceKind::Raw | DataSourceKind::E01) {
        let selected = selected.ok_or(TargetAccessError::UnsupportedTarget)?;
        return open_content_reader(
            conn,
            reference,
            kind,
            factory,
            scope,
            &request.demand,
            cancel,
            selected.plan,
            selected
                .content
                .ok_or(TargetAccessError::UnsupportedTarget)?,
        );
    }
    Ok(factory.open_reader_with_cancel(cancel)?)
}

fn require_publication(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    case_id: &CaseId,
    source_id: &DataSourceId,
) -> Result<(), TargetAccessError> {
    if DataSourceRepo::new(conn)
        .find_storage(source_id)?
        .is_some_and(|storage| storage.import_state == "ready_metadata")
    {
        drop(
            source_kernel::source_db::open_reconstruction_source_by_id(
                conn, root, case_id, source_id,
            )
            .map_err(|error| error.into_db_error())?,
        );
    } else {
        drop(
            source_kernel::source_db::open_ready_source_read_only_by_id(
                conn, root, case_id, source_id,
            )
            .map_err(|error| error.into_db_error())?,
        );
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn open_content_reader(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    reference: &domain::structure::SourceRevisionRef,
    kind: DataSourceKind,
    factory: evidence_core::SharedReaderFactory,
    scope: &SourceReadScope,
    demand: &ReadDemand,
    cancel: &AtomicBool,
    selected: Arc<ReadOperationPlan>,
    content: PreparedContent,
) -> Result<Box<dyn EvidenceReader>, TargetAccessError> {
    let (_, revision) =
        SourceRevisionRepo::new(conn).current(&reference.case_id, &reference.source_id)?;
    let binding = super::BoundMappingSource {
        source: reference.clone(),
        source_kind: kind,
        logical_size: content.logical_size,
        acquisition_id: revision.acquisition_id.0,
        content_sha256: revision.logical_sha256,
    };
    let backing =
        super::source_binding::backing_version(&binding, &content.binding.manifest_blake3)
            .map_err(std::io::Error::other)?;
    Ok(Box::new(super::leaf_content::LeafContentReader::new(
        factory.open_reader_with_cancel(cancel)?,
        content,
        scope.clone(),
        backing,
        demand.clone(),
        selected,
    )?))
}

pub fn acquire_registered_scope(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    source: &domain::structure::SourceRevisionRef,
) -> Result<SourceReadScope, TargetAccessError> {
    let paths = crate::source_runtime::content::physical_backing_paths(conn, root, source)?;
    let kind = persistence_sqlite::repositories::DataSourceRepo::new(conn)
        .source_kind(&domain::DataSourceId(source.source_id.clone()))?;
    let scope = if matches!(
        kind,
        domain::DataSourceKind::Raw | domain::DataSourceKind::E01
    ) {
        SourceReadScope::acquire_physical(root, source)?
    } else {
        SourceReadScope::acquire(root, source)?
    };
    Ok(scope.with_backing_files(&paths)?)
}

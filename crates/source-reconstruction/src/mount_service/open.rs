use std::path::Path;
use std::sync::Arc;

use domain::{CaseId, DataSourceId};
use evidence_mount::{MountPlan, MountReadPolicy, MountSession};
use persistence_sqlite::repositories::datasource_repo::DataSourceRepo;

use evidence_access::partition_query_service::PartitionQueryRepo as PartitionRepo;
use source_kernel::source_db::{open_ready_source_read_only_by_id, ReadySourceError};
use source_kernel::source_runtime::read_scope::SourceReadScope;

use super::catalog::CatalogMountFileSystem;
use super::error::MountServiceError;
use super::filesystem_factory::open_partition_filesystem;
use super::source_validation::{validate_source_identity, validate_source_kind};

pub(super) fn prepare_mount_session(
    case_conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    data_source_id: &DataSourceId,
    partition_index: usize,
    policy: MountReadPolicy,
    scope: SourceReadScope,
) -> Result<MountSession, MountServiceError> {
    scope.validate_full()?;
    let source = DataSourceRepo::new(case_conn)
        .find_by_id(case_id, data_source_id)?
        .ok_or_else(|| MountServiceError::NotFound("data source".to_string()))?;
    let fingerprint = scope.fingerprint().to_owned();
    let source_path = source.source_path;
    let source_kind = source.kind;
    validate_source_kind(&source_kind)?;
    validate_source_identity(&source_path, source.provenance.evidence_size)?;
    let ready = open_ready_source_read_only_by_id(case_conn, case_root, case_id, data_source_id)
        .map_err(map_ready_error)?;
    let partition = PartitionRepo::new(&ready.connection)
        .find_by_data_source_and_index(&data_source_id.0, partition_index)?
        .ok_or_else(|| MountServiceError::NotFound(format!("partition {partition_index}")))?;
    validate_partition(&partition.status, partition.filesystem.as_deref())?;
    let filesystem = open_partition_filesystem(
        &scope,
        Path::new(&source_path),
        &source_kind,
        &case_id.0,
        &partition,
    )?;
    let volume_size = if partition.length == 0 && partition.offset == 0 {
        let reader = evidence_access::file_service::open_host_evidence_reader(
            &source_kind.to_string(),
            Path::new(&source_path),
            &case_id.0,
        )
        .map_err(|error| MountServiceError::Reader(error.to_string()))?;
        let mut reader = scope.wrap_for_bounded_read(reader)?;
        evidence_access::datasource_service::direct_ntfs_volume::probe(&mut reader)?
            .map(|geometry| {
                geometry
                    .verified_extent_bytes
                    .unwrap_or(geometry.declared_volume_bytes)
            })
            .unwrap_or(0)
    } else {
        partition.length
    };
    let plan = MountPlan::new(
        data_source_id.clone(),
        partition_index,
        partition
            .filesystem
            .as_deref()
            .unwrap_or(&partition.kind_label),
        fingerprint,
    )
    .map_err(|error| MountServiceError::Catalog(error.to_string()))?
    .with_volume_size(volume_size);
    let catalog = CatalogMountFileSystem::new(
        ready.connection,
        filesystem,
        data_source_id.clone(),
        partition_index,
        scope.clone(),
    );
    let session = MountSession::new(plan, Arc::new(catalog), policy);
    session
        .read_directory(&evidence_mount::MountPath::root(), None, 1)
        .map_err(|error| MountServiceError::Catalog(error.to_string()))?;
    scope.validate_full()?;
    Ok(session)
}

fn validate_partition(status: &str, filesystem: Option<&str>) -> Result<(), MountServiceError> {
    if !matches!(
        status.trim().to_ascii_lowercase().as_str(),
        "supported" | "queued" | "done" | "ready"
    ) {
        return Err(MountServiceError::SourceNotReady(format!(
            "partition status is '{status}'"
        )));
    }
    if filesystem.is_none_or(|kind| kind.trim().is_empty()) {
        return Err(MountServiceError::Unsupported(
            "partition has no filesystem kind".to_string(),
        ));
    }
    Ok(())
}

fn map_ready_error(error: ReadySourceError) -> MountServiceError {
    match error {
        ReadySourceError::Db(error) => MountServiceError::Database(error),
        ReadySourceError::NotFound { .. } => MountServiceError::NotFound("data source".to_string()),
        ReadySourceError::NotReady { state, .. } => MountServiceError::SourceNotReady(state),
        ReadySourceError::UnsupportedPlatform { reason, .. } => {
            MountServiceError::Unsupported(reason)
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/mount_service/open.rs"]
mod tests;

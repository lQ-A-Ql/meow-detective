use std::path::PathBuf;

use domain::mount::MountStatus as MountStatusDto;
use domain::{DataSourceId, DataSourceKind};
use persistence_sqlite::repositories::AuditAction;
use persistence_sqlite::repositories::AuditRepo;
use persistence_sqlite::repositories::DataSourceRepo;

use super::source_validation::{validate_source_identity, validate_source_kind};
use super::MountServiceError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PreparedPhysicalImageKind {
    E01,
    Raw,
    MdRaid,
}

pub(super) fn prepare_physical_mount_source(
    case_conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    data_source_id: &DataSourceId,
) -> Result<PreparedPhysicalImageKind, MountServiceError> {
    let repo = DataSourceRepo::new(case_conn);
    let storage = repo
        .find_storage(data_source_id)?
        .ok_or_else(|| MountServiceError::NotFound("data source".to_string()))?;
    if !storage.import_state.eq_ignore_ascii_case("ready") {
        return Err(MountServiceError::SourceNotReady(storage.import_state));
    }
    let source_path = PathBuf::from(repo.source_path(data_source_id)?);
    let source_kind = repo.source_kind(data_source_id)?;
    validate_source_kind(&source_kind)?;
    if source_kind != DataSourceKind::MdRaid {
        validate_source_identity(&source_path, repo.source_evidence_size(data_source_id)?)?;
    }
    prepared_kind(&source_kind)
}

pub fn record_physical_mount_audit(
    case_conn: &(impl persistence_sqlite::CaseWriteAccess + ?Sized),
    case_id: &domain::CaseId,
    status: &MountStatusDto,
    binding: &domain::structure::SourceBinding,
) -> Result<(), MountServiceError> {
    if binding.capture().source.case_id != case_id.0
        || binding.capture().source.source_id != status.target.data_source_id
    {
        return Err(MountServiceError::SourceNotReady(
            "physical mount binding does not match its audit record".into(),
        ));
    }
    let details = serde_json::json!({
        "status": "mounted",
        "mode": "physicalDisk",
        "mountId": status.target.mount_id,
        "physicalDevicePath": status.target.physical_device_path,
        "targetAddress": status.target.target_address,
        "readOnly": true,
        "sourceBinding": binding,
    });
    AuditRepo::new(case_conn).log(
        Some(&case_id.0),
        "system",
        &AuditAction::ImageMount,
        Some(&status.target.data_source_id),
        &details.to_string(),
    )?;
    Ok(())
}

fn prepared_kind(
    source_kind: &DataSourceKind,
) -> Result<PreparedPhysicalImageKind, MountServiceError> {
    match source_kind {
        DataSourceKind::E01 => Ok(PreparedPhysicalImageKind::E01),
        DataSourceKind::Raw => Ok(PreparedPhysicalImageKind::Raw),
        DataSourceKind::MdRaid => Ok(PreparedPhysicalImageKind::MdRaid),
        other => Err(MountServiceError::Unsupported(format!(
            "data source kind '{other}' cannot be presented as a physical disk"
        ))),
    }
}

#[cfg(test)]
#[path = "../../tests/unit/mount_service/physical.rs"]
mod tests;

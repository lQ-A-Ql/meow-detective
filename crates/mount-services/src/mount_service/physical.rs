use domain::mount::MountStatus as MountStatusDto;
use domain::{DataSource, DataSourceKind};
use persistence_sqlite::repositories::AuditAction;
use persistence_sqlite::repositories::AuditRepo;
use persistence_sqlite::repositories::DataSourceRepo;

use super::source_validation::{validate_source_identity, validate_source_kind};
use super::MountServiceError;

pub(super) fn prepare_physical_mount_source(
    case_conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    source: &DataSource,
) -> Result<(), MountServiceError> {
    let storage = DataSourceRepo::new(case_conn)
        .find_storage(&source.id)?
        .ok_or_else(|| MountServiceError::NotFound("data source".to_string()))?;
    if !storage.import_state.eq_ignore_ascii_case("ready") {
        return Err(MountServiceError::SourceNotReady(storage.import_state));
    }
    validate_physical_kind(&source.kind)?;
    validate_source_identity(&source.source_path, source.provenance.evidence_size)
}

fn validate_physical_kind(kind: &DataSourceKind) -> Result<(), MountServiceError> {
    if *kind == DataSourceKind::MdRaid {
        return Err(MountServiceError::Unsupported(
            "MD RAID logical sources cannot be presented as physical disks".into(),
        ));
    }
    validate_source_kind(kind)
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

#[cfg(test)]
#[path = "../../tests/unit/mount_service/physical.rs"]
mod tests;

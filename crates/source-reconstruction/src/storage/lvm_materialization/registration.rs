use chrono::Utc;
use domain::{
    CaseId, DataSource, DataSourceHashStatus, DataSourceId, DataSourceKind, DataSourceProvenance,
    DataSourceProvenanceStatus,
};
use evidence_access::storage_pools::lvm_volume_fingerprint;
use evidence_access::storage_pools::open_lvm_volume_reader;
use evidence_access::storage_pools::read_lvm_descriptor;
use evidence_access::storage_pools::write_lvm_descriptor;
use evidence_access::storage_pools::LvmPlanError;
use evidence_access::storage_pools::LvmVolumePlan;
use persistence_sqlite::repositories::DataSourceRepo;

pub(super) fn source_id(
    plan: &LvmVolumePlan,
    fingerprint: &str,
    inputs: &[domain::structure::SourceRevisionRef],
) -> DataSourceId {
    DataSourceId(evidence_access::storage_pools::lvm_registered_source_id(
        &plan.vg_uuid,
        &plan.lv_uuid,
        fingerprint,
        inputs,
    ))
}

pub(super) fn register_lvm_volume(
    conn: &mut persistence_sqlite::CaseWriteSession,
    case_root: &std::path::Path,
    case_id: &CaseId,
    plan: &LvmVolumePlan,
    inputs: &[domain::structure::SourceRevisionRef],
) -> Result<DataSource, LvmPlanError> {
    let physical = super::inputs::validate_registered(conn, case_id, plan, inputs)?;
    let cancelled = std::sync::atomic::AtomicBool::new(false);
    let logical_size = open_lvm_volume_reader(plan, &cancelled)?.info().size;
    let fingerprint = lvm_volume_fingerprint(plan)?;
    let id = source_id(plan, &fingerprint, inputs);
    let existing = DataSourceRepo::new(conn).find_by_id(case_id, &id)?;
    let new_storage = existing.is_none().then_some("lvm_logical_volume");
    let source = if let Some(existing) = existing {
        if existing.kind != DataSourceKind::LvmLogicalVolume
            || read_lvm_descriptor(&existing.source_path)? != *plan
        {
            return Err(LvmPlanError::InvalidPublication);
        }
        existing
    } else {
        new_source(id, case_root, plan, logical_size)?
    };
    crate::storage::registration::bind_source(conn, case_id, &source, new_storage, inputs, |tx| {
        super::object_version::bind(tx, case_id, &source, plan, &fingerprint, inputs, &physical)
    })?;
    Ok(source)
}

fn new_source(
    id: DataSourceId,
    case_root: &std::path::Path,
    plan: &LvmVolumePlan,
    logical_size: u64,
) -> Result<DataSource, LvmPlanError> {
    let descriptor_path = write_lvm_descriptor(case_root, plan)?;
    Ok(DataSource {
        id,
        name: format!("LVM {}/{}", plan.vg_name, plan.lv_name),
        kind: DataSourceKind::LvmLogicalVolume,
        source_path: descriptor_path.clone(),
        imported_at: Utc::now(),
        provenance: DataSourceProvenance {
            source_hash_sha256: None,
            hash_status: DataSourceHashStatus::Unavailable,
            canonical_source_path: Some(std::fs::canonicalize(&descriptor_path)?),
            evidence_size: Some(logical_size),
            reader_kind: Some("lvm_logical_volume".to_string()),
            provenance_status: DataSourceProvenanceStatus::Recorded,
            warnings: Vec::new(),
        },
    })
}

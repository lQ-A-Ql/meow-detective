use std::sync::atomic::AtomicBool;

use chrono::Utc;
use domain::{
    CaseId, DataSource, DataSourceHashStatus, DataSourceId, DataSourceKind, DataSourceProvenance,
    DataSourceProvenanceStatus,
};
use evidence_access::storage_pools::mdraid_array_fingerprint;
use evidence_access::storage_pools::open_mdraid_reader;
use evidence_access::storage_pools::read_mdraid_descriptor;
use evidence_access::storage_pools::write_mdraid_descriptor;
use evidence_access::storage_pools::MdRaidArrayPlan;
use evidence_access::storage_pools::MdRaidPlanError;
use persistence_sqlite::repositories::DataSourceRepo;

pub(super) fn source_id(
    plan: &MdRaidArrayPlan,
    fingerprint: &str,
    inputs: &[domain::structure::SourceRevisionRef],
) -> DataSourceId {
    DataSourceId(evidence_access::storage_pools::mdraid_registered_source_id(
        &plan.array_uuid,
        fingerprint,
        inputs,
    ))
}

pub(super) fn register_mdraid_array(
    conn: &mut persistence_sqlite::CaseWriteSession,
    case_root: &std::path::Path,
    case_id: &CaseId,
    plan: &MdRaidArrayPlan,
    inputs: &[domain::structure::SourceRevisionRef],
    cancel: &AtomicBool,
) -> Result<DataSource, MdRaidPlanError> {
    super::ensure_not_cancelled(cancel)?;
    super::inputs::validate_registered(conn, case_id, plan, inputs)?;
    let logical_size = open_mdraid_reader(plan, cancel)?.logical_size();
    let fingerprint = mdraid_array_fingerprint(plan)?;
    let id = source_id(plan, &fingerprint, inputs);
    let existing = DataSourceRepo::new(conn).find_by_id(case_id, &id)?;
    let new_storage = existing.is_none().then_some("mdraid");
    let source = if let Some(existing) = existing {
        if existing.kind != DataSourceKind::MdRaid
            || read_mdraid_descriptor(&existing.source_path)? != *plan
        {
            return Err(MdRaidPlanError::InvalidPublication);
        }
        existing
    } else {
        new_source(id, case_root, plan, logical_size)?
    };
    crate::storage::registration::bind_source(conn, case_id, &source, new_storage, inputs, |tx| {
        super::object_version::bind(
            tx,
            case_id,
            &source,
            plan,
            &fingerprint,
            logical_size,
            inputs,
        )
    })?;
    Ok(source)
}

fn new_source(
    id: DataSourceId,
    case_root: &std::path::Path,
    plan: &MdRaidArrayPlan,
    logical_size: u64,
) -> Result<DataSource, MdRaidPlanError> {
    let descriptor_path = write_mdraid_descriptor(case_root, plan)?;
    let level = if plan.level == -1 {
        "linear".to_string()
    } else {
        plan.level.to_string()
    };
    Ok(DataSource {
        id,
        name: format!("MD RAID{level} {}", hex::encode(plan.array_uuid)),
        kind: DataSourceKind::MdRaid,
        source_path: descriptor_path.clone(),
        imported_at: Utc::now(),
        provenance: DataSourceProvenance {
            source_hash_sha256: None,
            hash_status: DataSourceHashStatus::Unavailable,
            canonical_source_path: Some(std::fs::canonicalize(&descriptor_path)?),
            evidence_size: Some(logical_size),
            reader_kind: Some("md_raid".to_string()),
            provenance_status: DataSourceProvenanceStatus::Recorded,
            warnings: Vec::new(),
        },
    })
}

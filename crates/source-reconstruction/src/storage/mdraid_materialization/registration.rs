use std::sync::atomic::AtomicBool;

use chrono::Utc;
use domain::{
    CaseId, DataSource, DataSourceHashStatus, DataSourceId, DataSourceKind, DataSourceProvenance,
    DataSourceProvenanceStatus,
};
use evidence_access::storage_pools::mdraid_array_fingerprint;
use evidence_access::storage_pools::open_mdraid_reader;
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
    let repo = DataSourceRepo::new(conn);
    if let Some(existing) = repo
        .find_by_case(case_id)?
        .into_iter()
        .find(|source| source.id == id)
    {
        if repo.case_id(&id)? != *case_id || existing.kind != DataSourceKind::MdRaid {
            return Err(MdRaidPlanError::InvalidPublication);
        }
        let persisted =
            evidence_access::storage_pools::read_mdraid_descriptor(&existing.source_path)?;
        if persisted != *plan {
            return Err(MdRaidPlanError::InvalidPublication);
        }
        persistence_sqlite::repositories::SourceRevisionRepo::new(conn).bind_inputs(
            &case_id.0,
            &existing.id.0,
            inputs,
        )?;
        super::object_version::bind(
            conn,
            case_id,
            &existing,
            plan,
            &fingerprint,
            logical_size,
            inputs,
        )?;
        return Ok(existing);
    }
    let descriptor_path = write_mdraid_descriptor(case_root, plan)?;
    let level = if plan.level == -1 {
        "linear".to_string()
    } else {
        plan.level.to_string()
    };
    let source = DataSource {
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
    };
    conn.with_immediate_tx(|transaction| {
        DataSourceRepo::new(transaction).insert_with_storage(
            case_id,
            &source,
            &persistence_source::control::source_storage(
                &source.id.0,
                Some("linux"),
                Some("mdraid".to_string()),
            ),
        )?;
        persistence_sqlite::repositories::SourceRevisionRepo::new(transaction).bind_inputs(
            &case_id.0,
            &source.id.0,
            inputs,
        )?;
        super::object_version::bind(
            transaction,
            case_id,
            &source,
            plan,
            &fingerprint,
            logical_size,
            inputs,
        )?;

        Ok::<_, MdRaidPlanError>(())
    })?;
    Ok(source)
}

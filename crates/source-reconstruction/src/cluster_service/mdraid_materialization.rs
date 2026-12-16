use persistence_sqlite::CaseReadAccess;
use std::sync::atomic::{AtomicBool, Ordering};

use domain::{CaseId, DataSource, DataSourceId};
use evidence_access::storage_pools::mdraid_array_fingerprint;
use evidence_access::storage_pools::open_mdraid_reader;
use evidence_access::storage_pools::MdRaidArrayPlan;
use evidence_access::storage_pools::MdRaidPlanError;
use persistence_sqlite::repositories::DataSourceProcessingPhaseRepo;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::ProcessingPhase;
use persistence_sqlite::repositories::ProcessingPhaseClaim;

mod build;
mod catalog;
mod inputs;
mod object_version;
mod phase;
mod publication;
mod registration;

pub fn materialize_mdraid_array(
    conn: &mut persistence_sqlite::CaseWriteSession,
    case_root: &std::path::Path,
    case_id: &CaseId,
    plan: &MdRaidArrayPlan,
    inputs: &[domain::structure::SourceRevisionRef],
) -> Result<DataSource, MdRaidPlanError> {
    materialize_mdraid_array_with_cancel(
        conn,
        case_root,
        case_id,
        plan,
        inputs,
        &AtomicBool::new(false),
    )
}

pub fn materialize_mdraid_array_with_cancel(
    conn: &mut persistence_sqlite::CaseWriteSession,
    case_root: &std::path::Path,
    case_id: &CaseId,
    plan: &MdRaidArrayPlan,
    inputs: &[domain::structure::SourceRevisionRef],
    cancel: &AtomicBool,
) -> Result<DataSource, MdRaidPlanError> {
    materialize_mdraid_array_with_guard(conn, case_root, case_id, plan, inputs, cancel, None, None)
}

#[allow(clippy::too_many_arguments)]
pub fn materialize_mdraid_array_with_guard(
    conn: &mut persistence_sqlite::CaseWriteSession,
    case_root: &std::path::Path,
    case_id: &CaseId,
    plan: &MdRaidArrayPlan,
    inputs: &[domain::structure::SourceRevisionRef],
    cancel: &AtomicBool,
    guard: Option<&super::PublicationGuard<'_>>,
    deadline_unix_ms: Option<u64>,
) -> Result<DataSource, MdRaidPlanError> {
    ensure_not_cancelled(cancel)?;
    if let Some(guard) = guard {
        guard(conn.read()).map_err(publication::map_publication_error)?;
    }
    let source =
        registration::register_mdraid_array(conn, case_root, case_id, plan, inputs, cancel)?;
    materialize_mdraid_source_catalog_guarded(
        conn,
        case_root,
        &source.id,
        cancel,
        guard,
        deadline_unix_ms,
    )?;
    Ok(source)
}

pub fn materialize_mdraid_source_catalog(
    conn: &mut persistence_sqlite::CaseWriteSession,
    case_root: &std::path::Path,
    source_id: &DataSourceId,
) -> Result<(), MdRaidPlanError> {
    materialize_mdraid_source_catalog_with_cancel(
        conn,
        case_root,
        source_id,
        &AtomicBool::new(false),
    )
}

pub fn materialize_mdraid_source_catalog_with_cancel(
    conn: &mut persistence_sqlite::CaseWriteSession,
    case_root: &std::path::Path,
    source_id: &DataSourceId,
    cancel: &AtomicBool,
) -> Result<(), MdRaidPlanError> {
    materialize_mdraid_source_catalog_guarded(conn, case_root, source_id, cancel, None, None)
}

fn materialize_mdraid_source_catalog_guarded(
    conn: &mut persistence_sqlite::CaseWriteSession,
    case_root: &std::path::Path,
    source_id: &DataSourceId,
    cancel: &AtomicBool,
    guard: Option<&super::PublicationGuard<'_>>,
    deadline_unix_ms: Option<u64>,
) -> Result<(), MdRaidPlanError> {
    ensure_not_cancelled(cancel)?;
    let repo = DataSourceRepo::new(conn);
    let case_id = repo.case_id(source_id)?;
    let source = repo
        .find_by_case(&case_id)?
        .into_iter()
        .find(|source| source.id == *source_id)
        .ok_or(MdRaidPlanError::InvalidPublication)?;
    if source.kind != domain::DataSourceKind::MdRaid {
        return Err(MdRaidPlanError::InvalidPublication);
    }
    let plan = evidence_access::storage_pools::read_mdraid_descriptor(&source.source_path)?;
    let fingerprint = mdraid_array_fingerprint(&plan)?;
    let registered_inputs = persistence_sqlite::repositories::SourceRevisionRepo::new(conn)
        .inputs(&case_id.0, &source.id.0)?;
    if source.id != registration::source_id(&plan, &fingerprint, &registered_inputs) {
        return Err(MdRaidPlanError::InvalidPublication);
    }
    inputs::validate(conn, &source)?;
    object_version::validate(conn, &case_id.0, &source.id.0, &fingerprint)?;
    drop(open_mdraid_reader(&plan, cancel)?);
    let owner = uuid::Uuid::new_v4().to_string();
    let claim = DataSourceProcessingPhaseRepo::new(conn).claim(
        &source.id,
        ProcessingPhase::Catalog,
        phase::VERSION,
        &fingerprint,
        &owner,
    )?;
    let attempt = match claim {
        ProcessingPhaseClaim::Ready(_) => {
            if !repo
                .find_storage(&source.id)?
                .is_some_and(|state| state.import_state == "ready")
            {
                return Err(MdRaidPlanError::InvalidPublication);
            }
            return publication::verify_publication(conn, case_root, &source, &fingerprint);
        }
        ProcessingPhaseClaim::Busy(_) => return Err(MdRaidPlanError::Busy),
        ProcessingPhaseClaim::Acquired(record) => phase::CatalogAttempt::new(record)?,
    };
    let native_validator = publication::MdRaidValidator;
    let validator = super::publication_guard::GuardedValidator {
        native: &native_validator,
        guard,
    };
    let result = build::build_and_publish(build::CatalogBuild {
        case_conn: conn,
        case_root,
        case_id: &case_id,
        source: &source,
        plan: &plan,
        fingerprint: &fingerprint,
        attempt: &attempt,
        validator: &validator,
        cancel,
        deadline_unix_ms,
    });
    match result {
        Ok(()) => Ok(()),
        Err(error) => {
            let message = error.to_string();
            let cancelled =
                cancel.load(Ordering::Acquire) || matches!(error, MdRaidPlanError::Cancelled);
            conn.with_immediate_tx(|transaction| {
                DataSourceRepo::new(transaction).update_import_state(
                    source_id,
                    if cancelled { "pending" } else { "failed" },
                    Some(&message),
                )?;
                attempt.finish_failed(transaction, source_id, &fingerprint, &message, cancelled)?;

                Ok::<_, MdRaidPlanError>(())
            })?;
            Err(if cancelled {
                MdRaidPlanError::Cancelled
            } else {
                error
            })
        }
    }
}

fn ensure_not_cancelled(cancel: &AtomicBool) -> Result<(), MdRaidPlanError> {
    if cancel.load(Ordering::Acquire) {
        Err(MdRaidPlanError::Cancelled)
    } else {
        Ok(())
    }
}

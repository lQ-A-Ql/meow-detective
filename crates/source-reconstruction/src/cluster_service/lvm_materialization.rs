use persistence_sqlite::CaseReadAccess;
use std::sync::atomic::{AtomicBool, Ordering};

use domain::{CaseId, DataSource, DataSourceId};
use evidence_access::storage_pools::lvm_volume_fingerprint;
use evidence_access::storage_pools::open_lvm_volume_reader;
use evidence_access::storage_pools::LvmPlanError;
use evidence_access::storage_pools::LvmVolumePlan;
use persistence_sqlite::repositories::DataSourceProcessingPhaseRepo;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::ProcessingPhase;
use persistence_sqlite::repositories::ProcessingPhaseClaim;

mod build;
mod catalog;
mod inputs;
mod object_version;
mod phase;
mod registration;
mod validator;

pub fn materialize_lvm_volume(
    conn: &mut persistence_sqlite::CaseWriteSession,
    case_root: &std::path::Path,
    case_id: &CaseId,
    plan: &LvmVolumePlan,
    inputs: &[domain::structure::SourceRevisionRef],
) -> Result<DataSource, LvmPlanError> {
    materialize_lvm_volume_with_cancel(
        conn,
        case_root,
        case_id,
        plan,
        inputs,
        &AtomicBool::new(false),
    )
}

pub fn materialize_lvm_volume_with_cancel(
    conn: &mut persistence_sqlite::CaseWriteSession,
    case_root: &std::path::Path,
    case_id: &CaseId,
    plan: &LvmVolumePlan,
    inputs: &[domain::structure::SourceRevisionRef],
    cancel: &AtomicBool,
) -> Result<DataSource, LvmPlanError> {
    materialize_lvm_volume_with_guard(conn, case_root, case_id, plan, inputs, cancel, None, None)
}

#[allow(clippy::too_many_arguments)]
pub fn materialize_lvm_volume_with_guard(
    conn: &mut persistence_sqlite::CaseWriteSession,
    case_root: &std::path::Path,
    case_id: &CaseId,
    plan: &LvmVolumePlan,
    inputs: &[domain::structure::SourceRevisionRef],
    cancel: &AtomicBool,
    guard: Option<&super::PublicationGuard<'_>>,
    deadline_unix_ms: Option<u64>,
) -> Result<DataSource, LvmPlanError> {
    ensure_not_cancelled(cancel)?;
    if let Some(guard) = guard {
        guard(conn.read()).map_err(map_publication_error)?;
    }
    let source = registration::register_lvm_volume(conn, case_root, case_id, plan, inputs)?;
    materialize_lvm_source_catalog_guarded(
        conn,
        case_root,
        &source.id,
        cancel,
        guard,
        deadline_unix_ms,
    )?;
    Ok(source)
}

pub fn materialize_lvm_source_catalog(
    conn: &mut persistence_sqlite::CaseWriteSession,
    case_root: &std::path::Path,
    source_id: &DataSourceId,
) -> Result<(), LvmPlanError> {
    materialize_lvm_source_catalog_with_cancel(conn, case_root, source_id, &AtomicBool::new(false))
}

pub fn materialize_lvm_source_catalog_with_cancel(
    conn: &mut persistence_sqlite::CaseWriteSession,
    case_root: &std::path::Path,
    source_id: &DataSourceId,
    cancel: &AtomicBool,
) -> Result<(), LvmPlanError> {
    materialize_lvm_source_catalog_guarded(conn, case_root, source_id, cancel, None, None)
}

fn materialize_lvm_source_catalog_guarded(
    conn: &mut persistence_sqlite::CaseWriteSession,
    case_root: &std::path::Path,
    source_id: &DataSourceId,
    cancel: &AtomicBool,
    guard: Option<&super::PublicationGuard<'_>>,
    deadline_unix_ms: Option<u64>,
) -> Result<(), LvmPlanError> {
    ensure_not_cancelled(cancel)?;
    let repo = DataSourceRepo::new(conn);
    let case_id = repo.case_id(source_id)?;
    let source = repo
        .find_by_case(&case_id)?
        .into_iter()
        .find(|source| source.id == *source_id)
        .ok_or(LvmPlanError::InvalidPublication)?;
    if source.kind != domain::DataSourceKind::LvmLogicalVolume {
        return Err(LvmPlanError::InvalidPublication);
    }
    let plan = evidence_access::storage_pools::read_lvm_descriptor(&source.source_path)?;
    let fingerprint = lvm_volume_fingerprint(&plan)?;
    let registered_inputs = persistence_sqlite::repositories::SourceRevisionRepo::new(conn)
        .inputs(&case_id.0, &source.id.0)?;
    if source.id != registration::source_id(&plan, &fingerprint, &registered_inputs) {
        return Err(LvmPlanError::InvalidPublication);
    }
    inputs::validate(conn, &source)?;
    object_version::validate(conn, &case_id.0, &source.id.0, &fingerprint)?;
    drop(open_lvm_volume_reader(&plan, cancel)?);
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
                return Err(LvmPlanError::InvalidPublication);
            }
            let validator = validator::LvmValidator { case_root };
            persistence_source::publication::verify_publication(
                conn,
                case_root,
                &source,
                &fingerprint,
                &case_id,
                persistence_source::publication::CatalogProjection::Partition,
                &validator,
            )
            .map_err(map_publication_error)?;
            return Ok(());
        }
        ProcessingPhaseClaim::Busy(_) => return Err(LvmPlanError::Busy),
        ProcessingPhaseClaim::Acquired(record) => {
            phase::LvmAttempt::new(record, phase::VERSION).map_err(map_publication_error)?
        }
    };
    let native_validator = validator::LvmValidator { case_root };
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
            persist_catalog_failure(conn, source_id, &fingerprint, &attempt, cancel, error)
        }
    }
}

fn persist_catalog_failure(
    conn: &mut persistence_sqlite::CaseWriteSession,
    source_id: &DataSourceId,
    fingerprint: &str,
    attempt: &phase::LvmAttempt,
    cancel: &AtomicBool,
    error: LvmPlanError,
) -> Result<(), LvmPlanError> {
    use persistence_source::publication::StructurePublicationAttempt;
    use source_kernel::resources::ResourceError;
    let message = error.to_string();
    let cancelled = cancel.load(Ordering::Acquire) || matches!(error, LvmPlanError::Cancelled);
    let deferred = cancelled || matches!(ResourceError::find(&error), Some(ResourceError::Busy));
    conn.with_immediate_tx(|transaction| {
        DataSourceRepo::new(transaction).update_import_state(
            source_id,
            if deferred { "pending" } else { "failed" },
            Some(&message),
        )?;
        attempt
            .finish_failed(transaction, source_id, fingerprint, &message, deferred)
            .map_err(map_publication_error)?;

        Ok::<_, LvmPlanError>(())
    })?;
    Err(if cancelled {
        LvmPlanError::Cancelled
    } else {
        error
    })
}

fn ensure_not_cancelled(cancel: &AtomicBool) -> Result<(), LvmPlanError> {
    if cancel.load(Ordering::Acquire) {
        Err(LvmPlanError::Cancelled)
    } else {
        Ok(())
    }
}

fn map_publication_error(
    error: persistence_source::publication::StructurePublicationError,
) -> LvmPlanError {
    use persistence_source::publication::StructurePublicationError;
    match error {
        StructurePublicationError::Database(error) => LvmPlanError::Database(error),
        StructurePublicationError::Storage(error) => LvmPlanError::Storage(error),
        StructurePublicationError::Generation(error) => LvmPlanError::Generation(error),
        StructurePublicationError::Io(error) => LvmPlanError::Io(error),
        StructurePublicationError::InvalidPublication
        | StructurePublicationError::Validation(_) => LvmPlanError::InvalidPublication,
        StructurePublicationError::Cancelled => LvmPlanError::Cancelled,
    }
}

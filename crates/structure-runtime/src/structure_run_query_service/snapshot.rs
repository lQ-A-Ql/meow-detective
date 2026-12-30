use domain::structure::{canonical_blake3, RunKey};
use domain::structure_query::{RunRequest, RunSummary};
use persistence_sqlite::repositories::StructureRunRepo;
use persistence_sqlite::repositories::{RunControlError, RunRecord, StructureRunControlRepo};
use persistence_sqlite::{CaseReadAccess, CaseReadSession};
use source_kernel::source_db::ActiveCase;

use super::{Result, StructureRunQueryError};

pub(super) fn connection(active: &ActiveCase, case_id: &str) -> Result<CaseReadSession> {
    if case_id != active.meta.id.0 {
        return Err(StructureRunQueryError::Unavailable);
    }
    CaseReadSession::open(&active.db_path()).map_err(Into::into)
}

pub(super) fn require_run(
    connection: &(impl CaseReadAccess + ?Sized),
    active: &ActiveCase,
    run_id: &str,
) -> Result<RunRecord> {
    let key = RunKey {
        case_id: active.meta.id.0.clone(),
        run_id: run_id.into(),
    };
    key.validate()
        .map_err(|_| StructureRunQueryError::InvalidRequest)?;
    let repo = StructureRunRepo::new(connection);
    let record = repo.get(&key)?.ok_or(StructureRunQueryError::Unavailable)?;
    record
        .registration
        .request
        .require_case(&active.meta.id.0)
        .map_err(|_| StructureRunQueryError::InvalidStoredRecord)?;
    if record.key() != &key {
        return Err(StructureRunQueryError::Unavailable);
    }
    let owner = &record.registration.owner;
    let attempt = repo
        .get_attempt(&key, &owner.attempt_id)?
        .ok_or(StructureRunQueryError::InvalidStoredRecord)?;
    if attempt.owner != *owner
        || attempt.number != record.attempt_number
        || attempt.state != record.state
    {
        return Err(StructureRunQueryError::InvalidStoredRecord);
    }
    Ok(record)
}

pub(super) fn summary(
    connection: &(impl CaseReadAccess + ?Sized),
    active: &ActiveCase,
    request: &RunRequest,
) -> Result<RunSummary> {
    if request.case_id != active.meta.id.0 {
        return Err(StructureRunQueryError::Unavailable);
    }
    let record = require_run(connection, active, &request.run_id)?;
    let owner = &record.registration.owner;
    // Counts are indexed, scoped reads; execution rows remain owned by StructureRunRepo.
    let runs = StructureRunRepo::new(connection);
    let (target_count, activity_count) = runs.snapshot_counts(owner, record.event_sequence)?;
    let recovery_failure = runs.recovery_failure(owner)?;
    let discovery = runs.discovery_usage(&owner.key)?;
    let controls = StructureRunControlRepo::new(connection);
    let can_cancel = controls.can_cancel_run(owner).map_err(control_error)?;
    let can_regenerate = controls.can_regenerate(owner).map_err(control_error)?;
    let query_version = canonical_blake3(
        "structure-run-summary-blake3-v1",
        &(
            &owner.key,
            &owner.attempt_id,
            &active.session_id,
            &record.registration.request.request_sha256,
            record.event_sequence,
            &recovery_failure,
            can_cancel,
            can_regenerate,
        ),
    )
    .map_err(|_| StructureRunQueryError::InvalidStoredRecord)?;
    let result = RunSummary {
        reference: source_kernel::storage::run_reference(&record),
        attempt_number: record.attempt_number,
        event_sequence: record.event_sequence,
        query_version,
        target_count,
        activity_count,
        discovery,
        // The repository stores submission, activity definitions and target results.
        // It has no persisted aggregate coverage, execution plan or run result.
        plan: None,
        recovery_failure,
        can_cancel,
        can_regenerate,
    };
    Ok(result)
}

fn control_error(error: RunControlError) -> StructureRunQueryError {
    match error {
        RunControlError::Database(error) => StructureRunQueryError::from(error),
        RunControlError::Run(error) => StructureRunQueryError::from(error),
        _ => StructureRunQueryError::InvalidStoredRecord,
    }
}

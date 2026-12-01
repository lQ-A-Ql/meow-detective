use domain::structure::{canonical_identity_digest, RunKey};
use persistence_sqlite::repositories::structure_run_repo::{RunRecord, StructureRunRepo};
use rusqlite::{params, Connection, Transaction};
use source_kernel::active_case::ActiveCase;
use transport::dto::{StructureRunRequestDto, StructureRunSummaryDto};

use super::{mapping, Result, StructureRunQueryError};

pub(super) fn transaction(connection: &Connection) -> Result<Transaction<'_>> {
    if !connection.is_autocommit() {
        return Err(StructureRunQueryError::SessionUnavailable);
    }
    Ok(connection.unchecked_transaction()?)
}

pub(super) fn require_run(
    connection: &Connection,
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
    connection: &Connection,
    active: &ActiveCase,
    request: &StructureRunRequestDto,
) -> Result<StructureRunSummaryDto> {
    let record = require_run(connection, active, &request.run_id)?;
    let owner = &record.registration.owner;
    // Counts are indexed, scoped reads; execution rows remain owned by StructureRunRepo.
    let (target_count, activity_count): (u64, u64) = connection.query_row(
        "SELECT
            (SELECT COUNT(*) FROM structure_run_targets
             WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3 AND event_sequence<=?4),
            (SELECT COUNT(*) FROM structure_run_activity_links
             WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3 AND event_sequence<=?4)",
        params![
            owner.key.case_id,
            owner.key.run_id,
            owner.attempt_id,
            record.event_sequence
        ],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let query_version = canonical_identity_digest(
        "structure-run-summary-v1",
        &(
            &owner.key,
            &owner.attempt_id,
            &active.session_id,
            &record.registration.request.request_sha256,
            record.event_sequence,
        ),
    )
    .map_err(|_| StructureRunQueryError::InvalidStoredRecord)?;
    let result = StructureRunSummaryDto {
        run_id: owner.key.run_id.clone(),
        attempt_id: owner.attempt_id.clone(),
        state: mapping::run_state(record.state),
        attempt_number: record.attempt_number,
        event_sequence: record.event_sequence.to_string(),
        query_version,
        target_count: target_count.to_string(),
        activity_count: activity_count.to_string(),
        // The repository stores submission, activity definitions and target results.
        // It has no persisted aggregate coverage, execution plan or run result.
        coverage_json: None,
        plan_json: None,
        result_json: None,
    };
    result
        .validate()
        .map_err(|_| StructureRunQueryError::InvalidStoredRecord)?;
    Ok(result)
}

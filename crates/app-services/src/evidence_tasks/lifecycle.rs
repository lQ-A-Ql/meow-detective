use domain::{
    evidence_task::{EvidenceTask, EvidenceTaskResult},
    CaseId,
};
use persistence_sqlite::repositories::{evidence_task_repo::EvidenceTaskRepo, job_repo::JobRepo};
use transport::CommandError;

pub fn get(
    connection: &rusqlite::Connection,
    case: &CaseId,
    task_id: &str,
) -> Result<EvidenceTask, CommandError> {
    if task_id.trim().is_empty() || task_id.len() > 128 {
        return Err(CommandError::invalid_input("Invalid task ID"));
    }
    let record = EvidenceTaskRepo::new(connection)
        .find(&case.0, task_id)
        .map_err(CommandError::from_service_error)?
        .ok_or_else(|| CommandError::not_found("Evidence task"))?;
    super::record::task(record)
}

pub fn progress(
    connection: &rusqlite::Connection,
    case: &CaseId,
    task_id: &str,
    bytes: u64,
    total: u64,
) -> Result<u32, CommandError> {
    EvidenceTaskRepo::new(connection)
        .progress(&case.0, task_id, bytes, total)
        .map_err(CommandError::from_service_error)?;
    let percent = if total == 0 {
        0
    } else {
        ((u128::from(bytes) * 100 / u128::from(total)).min(99)) as u32
    };
    JobRepo::new(connection)
        .update_progress(
            &domain::JobId(task_id.into()),
            percent,
            "Processing evidence",
        )
        .map_err(CommandError::from_service_error)?;
    Ok(percent)
}

pub fn finish(
    connection: &rusqlite::Connection,
    case: &CaseId,
    task_id: &str,
    result: Result<EvidenceTaskResult, CommandError>,
) -> Result<(), CommandError> {
    let transaction =
        rusqlite::Transaction::new_unchecked(connection, rusqlite::TransactionBehavior::Immediate)
            .map_err(CommandError::from_service_error)?;
    let repository = EvidenceTaskRepo::new(&transaction);
    let job = JobRepo::new(&transaction);
    let id = domain::JobId(task_id.into());
    let task = get(&transaction, case, task_id)?;
    let run_owns_job =
        persistence_sqlite::repositories::structure_run_repo::StructureRunRepo::new(&transaction)
            .find_by_job(task_id)
            .map_err(CommandError::from_service_error)?
            .is_some();
    match result {
        Ok(result) => {
            if result.kind() != task.kind {
                return Err(CommandError::internal(
                    "Evidence task result differs from its kind",
                ));
            }
            let total = result.processed();
            repository
                .progress(&case.0, task_id, total, total)
                .map_err(CommandError::from_service_error)?;
            let json = serde_json::to_string(&result).map_err(CommandError::from_service_error)?;
            repository
                .finish(&case.0, task_id, "completed", Some(&json), None)
                .map_err(CommandError::from_service_error)?;
            if !run_owns_job {
                job.complete_committed(&id, "Evidence task completed")
                    .map_err(CommandError::from_service_error)?;
            }
        }
        Err(error) => {
            let cancelled = error.category == "cancelled";
            repository
                .finish(
                    &case.0,
                    task_id,
                    if cancelled { "cancelled" } else { "failed" },
                    None,
                    Some(&error.code),
                )
                .map_err(CommandError::from_service_error)?;
            if !run_owns_job {
                if cancelled {
                    job.cancel(&id, "Evidence task cancelled").map(|_| ())
                } else {
                    job.fail_interrupted(&id, "Evidence task failed")
                }
                .map_err(CommandError::from_service_error)?;
            }
        }
    }
    transaction
        .commit()
        .map_err(CommandError::from_service_error)
}

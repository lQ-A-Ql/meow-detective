use super::EvidenceTaskError;
use domain::{
    error::{ErrorCategory, ServiceErrorCategory},
    evidence_task::{EvidenceTask, EvidenceTaskResult},
    CaseId,
};
use persistence_sqlite::repositories::EvidenceTaskRepo;
use persistence_sqlite::repositories::JobRepo;
use persistence_sqlite::CaseReadAccess;
use persistence_sqlite::CaseWriteSession;

pub fn get(
    connection: &(impl CaseReadAccess + ?Sized),
    case: &CaseId,
    task_id: &str,
) -> Result<EvidenceTask, EvidenceTaskError> {
    if task_id.trim().is_empty() || task_id.len() > 128 {
        return Err(EvidenceTaskError::InvalidInput("Invalid task ID".into()));
    }
    let record = EvidenceTaskRepo::new(connection)
        .find(&case.0, task_id)?
        .ok_or(EvidenceTaskError::NotFound)?;
    super::record::task(record)
}

pub fn request_cancel(
    connection: &mut CaseWriteSession,
    case: &CaseId,
    task_id: &str,
) -> Result<(EvidenceTask, bool), EvidenceTaskError> {
    connection.with_immediate_tx(|transaction| {
        let before = get(transaction, case, task_id)?;
        if before.state.is_terminal() {
            return Ok((before, false));
        }
        EvidenceTaskRepo::new(transaction).request_cancel(&case.0, task_id)?;
        JobRepo::new(transaction)
            .mark_cancelling(&domain::JobId(task_id.into()), "Cancellation requested")?;
        let task = get(transaction, case, task_id)?;
        let changed = task.state != before.state;
        Ok((task, changed))
    })
}

pub fn progress(
    connection: &mut CaseWriteSession,
    case: &CaseId,
    task_id: &str,
    bytes: u64,
    total: u64,
) -> Result<u32, EvidenceTaskError> {
    let percent = if total == 0 {
        0
    } else {
        ((u128::from(bytes) * 100 / u128::from(total)).min(99)) as u32
    };
    connection.with_immediate_tx(|transaction| {
        EvidenceTaskRepo::new(transaction).progress(&case.0, task_id, bytes, total)?;
        JobRepo::new(transaction).update_progress(
            &domain::JobId(task_id.into()),
            percent,
            "Processing evidence",
        )?;
        Ok(percent)
    })
}

pub fn finish(
    connection: &mut CaseWriteSession,
    case: &CaseId,
    task_id: &str,
    input: &super::PreparedTaskInput,
    result: &Result<EvidenceTaskResult, EvidenceTaskError>,
) -> Result<(), EvidenceTaskError> {
    let operation = |connection: &mut CaseWriteSession| {
        connection.with_immediate_tx(|transaction| {
            let repository = EvidenceTaskRepo::new(transaction);
            let job = JobRepo::new(transaction);
            let id = domain::JobId(task_id.into());
            let stored = repository
                .find(&case.0, task_id)?
                .ok_or(EvidenceTaskError::NotFound)?;
            let request: domain::evidence_task::EvidenceTaskRequest =
                serde_json::from_str(&stored.request_json)?;
            let task = super::record::task(stored)?;
            if &task.input != input.identity() || input.request() != &request {
                return Err(EvidenceTaskError::InputChanged);
            }
            let run_owns_job = persistence_sqlite::repositories::StructureRunRepo::new(transaction)
                .find_by_job(task_id)?
                .is_some();
            match result {
                Ok(result) => {
                    if result.kind() != task.kind {
                        return Err(EvidenceTaskError::InvalidState(
                            "Evidence task result differs from its kind",
                        ));
                    }
                    super::result::require_result(transaction, input, result)?;
                    input.scope().validate_full()?;
                    let total = result.processed();
                    repository.progress(&case.0, task_id, total, total)?;
                    let json = serde_json::to_string(&result)?;
                    repository.finish(&case.0, task_id, "completed", Some(&json), None)?;
                    if !run_owns_job {
                        job.complete_committed(&id, "Evidence task completed")?;
                    }
                }
                Err(error) => {
                    let cancelled = error.category() == ErrorCategory::Cancelled;
                    repository.finish(
                        &case.0,
                        task_id,
                        if cancelled { "cancelled" } else { "failed" },
                        None,
                        Some(error.code().unwrap_or("EVIDENCE_TASK_FAILED")),
                    )?;
                    if !run_owns_job {
                        if cancelled {
                            job.cancel(&id, "Evidence task cancelled").map(|_| ())
                        } else {
                            job.fail_interrupted(&id, "Evidence task failed")
                        }?;
                    }
                }
            }
            Ok(())
        })
    };
    if result.is_ok() {
        input.scope().with_case_fence(connection, operation)
    } else {
        operation(connection)
    }
}

use super::Result;
use domain::structure::RunState;
use persistence_sqlite::repositories::job_repo::JobRepo;
use persistence_sqlite::repositories::{
    structure_run_control_repo::{RunControlScope, StructureRunControlRepo},
    structure_run_repo::StructureRunRepo,
};
use rusqlite::Connection;

/// Result of draining running jobs during case close.
#[derive(Debug, Clone)]
pub struct DrainResult {
    /// Whether all jobs drained completely within the timeout.
    pub fully_drained: bool,
    /// IDs of jobs that were still pending and had to be marked as interrupted.
    pub pending_jobs: Vec<String>,
    /// Human-readable warnings about jobs that did not drain in time.
    pub warnings: Vec<String>,
}

/// Finalise database job state during case close.
///
/// After the caller has cancelled all background tasks via `TaskManager` and
/// waited for them to stop, this function checks the database for any jobs
/// still left in `running` or `cancelling` state. Those jobs are marked as
/// `failed` with reason `interrupted_during_close`.
///
/// The `timeout_ms` parameter documents the drain window that was used by the
/// caller; it is recorded in the job detail for diagnostics.
///
/// The database connection is not closed by this function. The caller owns
/// releasing the connection pool afterwards.
pub fn close_case_drain(conn: &Connection, _case_id: &str, timeout_ms: u64) -> Result<DrainResult> {
    let repo = JobRepo::new(conn);
    let interrupted = repo.find_interrupted()?;

    let mut pending_jobs = Vec::with_capacity(interrupted.len());
    let mut warnings = Vec::with_capacity(interrupted.len());

    for job_id in &interrupted {
        let detail = format!("interrupted_during_close (drain timeout {}ms)", timeout_ms);
        match repo.fail_interrupted(job_id, &detail) {
            Ok(()) => {
                warnings.push(format!(
                    "Job {} was still running after {}ms drain timeout — marked as failed",
                    job_id.0, timeout_ms
                ));
            }
            Err(e) => {
                warnings.push(format!(
                    "Job {} still running after {}ms drain timeout, but failed to mark as interrupted: {}",
                    job_id.0, timeout_ms, e
                ));
            }
        }
        pending_jobs.push(job_id.0.clone());
    }

    Ok(DrainResult {
        fully_drained: interrupted.is_empty(),
        pending_jobs,
        warnings,
    })
}

/// Persist processing-run cancellation before draining the case tasks.
pub fn mark_open_capabilities_cancelled(conn: &Connection, case_id: &str) -> Result<u64> {
    let runs = StructureRunRepo::new(conn);
    let mut marked = 0;
    let mut after = None;
    loop {
        let page = runs.list_recoverable_processing_runs(case_id, after.as_deref(), 128)?;
        if page.is_empty() {
            return Ok(marked);
        }
        for run in page {
            after = Some(run.key().run_id.clone());
            let transaction = rusqlite::Transaction::new_unchecked(
                conn,
                rusqlite::TransactionBehavior::Immediate,
            )
            .map_err(persistence_sqlite::DbError::from)?;
            let runs = StructureRunRepo::new(&transaction);
            let current = runs.get(run.key())?.ok_or(
                persistence_sqlite::repositories::structure_run_repo::RunRepoError::NotFound,
            )?;
            if !matches!(current.state, RunState::Queued | RunState::Running) {
                continue;
            }
            StructureRunControlRepo::new(&transaction)
                .cancel_in_transaction(&current.registration.owner, &RunControlScope::Run)?;
            if current.state == RunState::Queued {
                runs.transition_in_transaction(
                    &current.registration.owner,
                    RunState::Queued,
                    RunState::Cancelled,
                )?;
                let job = current.registration.job_id.as_ref().ok_or(
                    persistence_sqlite::repositories::structure_run_repo::RunRepoError::Invalid(
                        "processing Job",
                    ),
                )?;
                JobRepo::new(&transaction)
                    .cancel(&domain::JobId(job.clone()), "Structure run cancelled")?;
            }
            transaction
                .commit()
                .map_err(persistence_sqlite::DbError::from)?;
            marked += 1;
        }
    }
}

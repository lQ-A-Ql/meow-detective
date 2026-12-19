use super::{JobId, JobRepo, JobServiceError, StructureRunRepo};
use persistence_sqlite::{
    repositories::{EvidenceTaskRepo, McpTaskBindingRepo},
    CaseReadAccess, CaseWriteAccess, CaseWriteSession, DbResult,
};

pub enum JobOwner {
    Structure(domain::structure::RunOwner),
    Evidence,
    Other,
}

pub fn resolve_job_owner(
    conn: &(impl CaseReadAccess + ?Sized),
    case_id: &str,
    job: &JobId,
) -> Result<JobOwner, JobServiceError> {
    if let Some(run) = StructureRunRepo::new(conn).find_by_job(&job.0)? {
        return Ok(JobOwner::Structure(run.registration.owner));
    }
    if EvidenceTaskRepo::new(conn).find(case_id, &job.0)?.is_some() {
        return Ok(JobOwner::Evidence);
    }
    Ok(JobOwner::Other)
}

pub fn queue_analysis_job(
    conn: &mut CaseWriteSession,
    case_id: &str,
    kind: &str,
) -> DbResult<JobId> {
    conn.with_immediate_tx(|tx| {
        let jobs = JobRepo::new(tx);
        let id = jobs.create(case_id, kind)?;
        jobs.update_progress(&id, 1, "Queued for analysis admission")?;
        Ok(id)
    })
}

pub fn admit_analysis_job(conn: &mut CaseWriteSession, job: &JobId) -> DbResult<bool> {
    conn.with_immediate_tx(|tx| {
        let jobs = JobRepo::new(tx);
        if !jobs.start(job)? {
            jobs.finalize_early_cancel(job)?;
            return Ok(false);
        }
        jobs.update_progress(job, 2, "Analysis task admitted")?;
        Ok(true)
    })
}

pub fn settle_analysis_job(
    conn: &mut CaseWriteSession,
    job: &JobId,
    kind: &str,
    warnings: u32,
    failures: u32,
) -> DbResult<String> {
    conn.with_immediate_tx(|tx| {
        let jobs = JobRepo::new(tx);
        jobs.update_outcome_counts(job, warnings, 0, failures, warnings > 0 || failures > 0)?;
        if failures > 0 {
            let detail = format!("{kind} finished with {failures} failed candidates");
            jobs.settle_error(job, false, &detail)?;
            Ok(detail)
        } else {
            let detail = format!("{kind} completed");
            jobs.complete_committed(job, &detail)?;
            Ok(detail)
        }
    })
}

pub fn start_bound_job(conn: &mut CaseWriteSession, job: &JobId) -> DbResult<bool> {
    conn.with_immediate_tx(|tx| {
        if McpTaskBindingRepo::new(tx).start_job(job)? {
            return Ok(true);
        }
        JobRepo::new(tx).finalize_early_cancel(job)?;
        Ok(false)
    })
}

pub fn start_evidence_job(
    conn: &mut CaseWriteSession,
    case: &domain::CaseId,
    job: &JobId,
) -> DbResult<bool> {
    conn.with_immediate_tx(|tx| {
        if !McpTaskBindingRepo::new(tx).start_job(job)? {
            return Ok(false);
        }
        EvidenceTaskRepo::new(tx).start(&case.0, &job.0)?;
        Ok(true)
    })
}

pub fn complete_report_job(
    conn: &(impl CaseWriteAccess + ?Sized),
    job: &JobId,
    case: &domain::CaseId,
    file_name: &str,
) -> DbResult<()> {
    JobRepo::new(conn).complete_report(&case.0, job, file_name)
}

pub fn settle_job_error(
    conn: &(impl CaseWriteAccess + ?Sized),
    job: &JobId,
    cancelled: bool,
    detail: &str,
) -> DbResult<()> {
    JobRepo::new(conn).settle_error(job, cancelled, detail)
}

/// Claim only unstarted work. A concurrently admitted worker owns its own outcome.
pub fn fail_pending_dispatch(
    conn: &mut persistence_sqlite::CaseWriteSession,
    case: &domain::CaseId,
    job: &JobId,
    code: &str,
) -> DbResult<bool> {
    conn.with_immediate_tx(|tx| {
        let jobs = JobRepo::new(tx);
        let tasks = EvidenceTaskRepo::new(tx);
        if !jobs.fail_pending(&case.0, job, code)? {
            if let Some(task) = tasks.find(&case.0, &job.0)? {
                if task.state == "cancelling" && jobs.finalize_early_cancel(job)? {
                    tasks.finish(&case.0, &job.0, "cancelled", None, Some("CANCELLED"))?;
                    return Ok(true);
                }
            }
            return Ok(false);
        }
        if let Some(record) = tasks.find(&case.0, &job.0)? {
            if record.state != "queued" {
                return Err(persistence_sqlite::DbError::System(
                    "Task is no longer queued".into(),
                ));
            }
            tasks.finish(&case.0, &job.0, "failed", None, Some(code))?;
        }
        Ok(true)
    })
}

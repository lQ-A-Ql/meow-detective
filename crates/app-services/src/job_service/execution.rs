use super::{JobId, JobRepo, JobServiceError, StructureRunRepo};
use persistence_sqlite::{
    repositories::{EvidenceTaskRepo, JobAdmissionRow, McpTaskBindingRepo},
    CaseReadAccess, CaseWriteAccess, CaseWriteSession, CaseWriteTx, DbError, DbResult,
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

#[derive(Clone, Copy, Eq, PartialEq, Debug)]
pub enum JobAdmission {
    /// Only this caller may execute the job and publish its outcome.
    Started,
    /// This transaction settled cancellation before execution.
    Cancelled,
    AlreadyRunning,
    Terminal,
}

pub fn start_report_job(
    conn: &mut CaseWriteSession,
    case: &domain::CaseId,
    job: &JobId,
) -> DbResult<JobAdmission> {
    conn.with_immediate_tx(|tx| {
        let row = McpTaskBindingRepo::new(tx).admission(&case.0, job)?;
        if row.kind != "Report export" || row.evidence_state.is_some() {
            return Err(DbError::System("Expected a report export job".into()));
        }
        admit(tx, case, job, &row)
    })
}

pub fn start_evidence_job(
    conn: &mut CaseWriteSession,
    case: &domain::CaseId,
    job: &JobId,
) -> DbResult<JobAdmission> {
    conn.with_immediate_tx(|tx| {
        let row = McpTaskBindingRepo::new(tx).admission(&case.0, job)?;
        if row.evidence_state.is_none() {
            return Err(DbError::System("Missing evidence task".into()));
        }
        admit(tx, case, job, &row)
    })
}

fn admit(
    tx: &CaseWriteTx<'_>,
    case: &domain::CaseId,
    job: &JobId,
    row: &JobAdmissionRow,
) -> DbResult<JobAdmission> {
    use domain::job_query::JobStatus;
    let invalid = || DbError::System("Inconsistent job admission state".into());
    let status = JobStatus::from_name(&row.status).ok_or_else(invalid)?;
    let expected = match status {
        JobStatus::Pending => "queued",
        JobStatus::Warning => "completed",
        _ => status.as_str(),
    };
    if row
        .evidence_state
        .as_deref()
        .is_some_and(|state| state != expected)
        || row
            .dispatch_started
            .is_some_and(|started| started != row.started)
    {
        return Err(invalid());
    }
    match status {
        JobStatus::Pending if !row.started => {
            if !McpTaskBindingRepo::new(tx).start_job(job)? {
                return Err(invalid());
            }
            if row.evidence_state.is_some() {
                EvidenceTaskRepo::new(tx).start(&case.0, &job.0)?;
            }
            Ok(JobAdmission::Started)
        }
        JobStatus::Cancelling if !row.started => {
            settle_early_cancel(tx, case, job, row)?;
            Ok(JobAdmission::Cancelled)
        }
        JobStatus::Running | JobStatus::Cancelling if row.started => {
            Ok(JobAdmission::AlreadyRunning)
        }
        JobStatus::Completed | JobStatus::Warning | JobStatus::Failed | JobStatus::Cancelled => {
            Ok(JobAdmission::Terminal)
        }
        _ => Err(invalid()),
    }
}

fn settle_early_cancel(
    tx: &CaseWriteTx<'_>,
    case: &domain::CaseId,
    job: &JobId,
    row: &JobAdmissionRow,
) -> DbResult<()> {
    if !JobRepo::new(tx).finalize_early_cancel(job)? {
        return Err(DbError::System("Early cancellation rejected".into()));
    }
    if row.evidence_state.is_some() {
        EvidenceTaskRepo::new(tx).finish(&case.0, &job.0, "cancelled", None, Some("CANCELLED"))?;
    }
    Ok(())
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
        let row = McpTaskBindingRepo::new(tx).admission(&case.0, job)?;
        if row.started || row.dispatch_started == Some(true) {
            return Ok(false);
        }
        if row.status == "cancelling" {
            if row.kind != "Report export" && row.evidence_state.as_deref() != Some("cancelling") {
                return Err(DbError::System("Evidence task is not cancelling".into()));
            }
            settle_early_cancel(tx, case, job, &row)?;
            return Ok(true);
        }
        if !JobRepo::new(tx).fail_pending(&case.0, job, code)? {
            return Ok(false);
        }
        if let Some(state) = row.evidence_state {
            if state != "queued" {
                return Err(DbError::System("Task is no longer queued".into()));
            }
            EvidenceTaskRepo::new(tx).finish(&case.0, &job.0, "failed", None, Some(code))?;
        }
        Ok(true)
    })
}

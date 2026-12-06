use domain::JobId;
use persistence_sqlite::repositories::job_repo::{JobRepo, JobSummaryRow};
use rusqlite::Connection;
use thiserror::Error;
use transport::dto::{JobActivityDto, JobSnapshotDto, TraceItemDto, WarningItemDto};

mod structure_run;

#[derive(Debug, Error)]
pub enum JobServiceError {
    #[error("database error: {0}")]
    Db(#[from] persistence_sqlite::DbError),
    #[error(transparent)]
    Structure(#[from] persistence_sqlite::repositories::structure_run_repo::RunRepoError),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("invalid state: {0}")]
    InvalidState(String),
    #[error("other error: {0}")]
    Other(String),
}

impl transport::ServiceErrorCategory for JobServiceError {
    fn category(&self) -> transport::ErrorCategory {
        match self {
            Self::Db(_) => transport::ErrorCategory::Io,
            Self::NotFound(_) | Self::InvalidState(_) => transport::ErrorCategory::Validation,
            Self::Structure(_) | Self::Other(_) => transport::ErrorCategory::Internal,
        }
    }

    fn user_message(&self) -> Option<&'static str> {
        matches!(self, Self::Structure(_)).then_some("The import run status could not be queried")
    }
}

pub fn get_jobs_from_db(conn: &Connection) -> Result<Vec<JobSnapshotDto>, JobServiceError> {
    let repo = JobRepo::new(conn);
    let jobs = repo.list_recent(infrastructure::constants::JOB_LIST_LIMIT)?;
    jobs.into_iter()
        .map(|job| job_snapshot(conn, job))
        .collect()
}

pub fn get_job_activity_from_db(conn: &Connection) -> Result<Vec<JobActivityDto>, JobServiceError> {
    JobRepo::new(conn)
        .list_recent(infrastructure::constants::JOB_LIST_LIMIT)?
        .into_iter()
        .map(|job| {
            let warning = job_to_warning_item(&job);
            let trace = job_to_trace_item(&job);
            Ok(JobActivityDto {
                job: job_snapshot(conn, job)?,
                warning,
                trace,
            })
        })
        .collect()
}

pub fn get_job_from_db(
    conn: &Connection,
    job_id: &JobId,
) -> Result<JobSnapshotDto, JobServiceError> {
    let job = JobRepo::new(conn)
        .find_by_id(job_id)?
        .ok_or_else(|| JobServiceError::NotFound(job_id.0.clone()))?;
    job_snapshot(conn, job)
}

fn job_snapshot(conn: &Connection, job: JobSummaryRow) -> Result<JobSnapshotDto, JobServiceError> {
    let structure_run = structure_run::associate(conn, &job.id.0)?;
    let partial = match &structure_run {
        Some(run) => run.state == transport::dto::StructureRunStateDto::Partial,
        None => {
            job.partial || job.warning_count > 0 || job.skipped_count > 0 || job.failed_count > 0
        }
    };
    let has_db_partition = job.total_partitions > 0;
    let meta = (!has_db_partition)
        .then(|| parse_partition_progress(&job.detail))
        .flatten();
    let current_partition = has_db_partition
        .then(|| job.current_partition.clone())
        .flatten()
        .or_else(|| {
            meta.as_ref()
                .and_then(|item| item.current_partition.clone())
        });
    let completed_partitions = has_db_partition
        .then_some(job.completed_partitions)
        .or_else(|| meta.as_ref().map(|item| item.completed_partitions));
    let total_partitions = has_db_partition
        .then_some(job.total_partitions)
        .or_else(|| meta.as_ref().map(|item| item.total_partitions));
    let partition_progress = has_db_partition
        .then_some(job.partition_progress)
        .or_else(|| meta.as_ref().map(|item| item.partition_progress));

    Ok(JobSnapshotDto {
        id: job.id.0,
        name: job.kind,
        scope: meta
            .as_ref()
            .and_then(|item| item.scope.clone())
            .unwrap_or_else(|| {
                if job.detail.is_empty() {
                    "Case ingest".to_string()
                } else {
                    job.detail.clone()
                }
            }),
        progress: job.progress,
        status: job.status,
        detail: meta
            .as_ref()
            .map(|item| item.detail.clone())
            .unwrap_or(job.detail),
        warning_count: job.warning_count,
        skipped_count: job.skipped_count,
        failed_count: job.failed_count,
        partial,
        current_partition,
        completed_partitions,
        total_partitions,
        partition_progress,
        structure_run,
    })
}

#[derive(Debug, Clone)]
struct PartitionProgressMeta {
    scope: Option<String>,
    detail: String,
    current_partition: Option<String>,
    completed_partitions: u32,
    total_partitions: u32,
    partition_progress: u32,
}

fn parse_partition_progress(detail: &str) -> Option<PartitionProgressMeta> {
    let payload = detail.strip_prefix("[partition-progress] ")?;
    let mut parts = payload.splitn(5, '|');
    let completed: u32 = parts.next()?.parse().ok()?;
    let total: u32 = parts.next()?.parse().ok()?;
    let partition_progress: u32 = parts.next()?.parse().ok()?;
    let current_partition = parts.next()?.to_string();
    let human_detail = parts.next()?.to_string();

    Some(PartitionProgressMeta {
        scope: Some(format!(
            "分区 {}/{}",
            completed.saturating_add(1).min(total.max(1)),
            total
        )),
        detail: human_detail,
        current_partition: Some(current_partition),
        completed_partitions: completed,
        total_partitions: total,
        partition_progress,
    })
}

/// Derive BottomDrawer warning records from job outcome counters and details.
///
/// There is no persisted per-warning record store yet; this baseline surfaces
/// one warning item per job that reported a nonzero warning/skipped/failed
/// count or that failed outright, using the job's own detail text as the
/// message. This makes existing warning signals visible without requiring a
/// new schema.
fn job_to_warning_item(job: &JobSummaryRow) -> Option<WarningItemDto> {
    let has_outcome_warning =
        job.warning_count > 0 || job.skipped_count > 0 || job.failed_count > 0 || job.partial;
    let is_failed = job.status == "failed";
    if !has_outcome_warning && !is_failed {
        return None;
    }

    let title = if is_failed {
        format!("{} 失败", job.kind)
    } else {
        format!("{} 存在警告", job.kind)
    };
    let mut parts = Vec::new();
    if job.warning_count > 0 {
        parts.push(format!("警告 {}", job.warning_count));
    }
    if job.skipped_count > 0 {
        parts.push(format!("跳过 {}", job.skipped_count));
    }
    if job.failed_count > 0 {
        parts.push(format!("失败 {}", job.failed_count));
    }
    let counts_summary = parts.join(" · ");
    let detail = match (counts_summary.is_empty(), job.detail.is_empty()) {
        (false, false) => format!("{} — {}", counts_summary, job.detail),
        (false, true) => counts_summary,
        (true, false) => job.detail.clone(),
        (true, true) => "无详细信息".to_string(),
    };

    Some(WarningItemDto {
        id: job.id.0.clone(),
        title,
        detail,
    })
}

/// Derive a BottomDrawer trace stream from recent job lifecycle rows.
///
/// This baseline reports one trace entry per recent job using its current
/// status/detail as a coarse activity log, ordered most-recent-first.
fn job_to_trace_item(job: &JobSummaryRow) -> TraceItemDto {
    let ts = job
        .finished_at
        .clone()
        .unwrap_or_else(|| job.created_at.clone());
    let message = if job.detail.is_empty() {
        format!("[{}] {}", job.kind, job.status)
    } else {
        format!("[{}] {} — {}", job.kind, job.status, job.detail)
    };
    TraceItemDto {
        id: job.id.0.clone(),
        ts,
        message,
    }
}

/// Result of recovering interrupted jobs — returns the IDs of jobs that were
/// recovered (marked as failed after process interruption).
#[derive(Debug, Clone)]
pub struct RecoveryResult {
    pub recovered_job_ids: Vec<String>,
}

/// Cancel a job by marking it as cancelled in the database.
///
/// This function is used when the cancel token has already been set and the
/// task has finished draining.  It finalises the job status to `cancelled`.
pub fn cancel_job(conn: &Connection, job_id: &JobId, reason: &str) -> Result<(), JobServiceError> {
    let repo = JobRepo::new(conn);
    repo.cancel(job_id, reason)?;
    Ok(())
}

pub fn request_cancellation(
    conn: &Connection,
    job_id: &JobId,
    reason: &str,
) -> Result<bool, JobServiceError> {
    Ok(JobRepo::new(conn).mark_cancelling(job_id, reason)?)
}

/// On app restart, detect jobs that were left in `pending`, `running`, or
/// `cancelling` state and mark them as `failed` with reason `interrupted`.
///
/// This prevents stale jobs from appearing active after a crash or unexpected
/// shutdown.  Partial results (warning/skipped/failed counts) are preserved
/// so the user can decide whether to retry or discard the data source.
pub fn recover_interrupted_jobs(conn: &Connection) -> Result<RecoveryResult, JobServiceError> {
    persistence_sqlite::repositories::evidence_task_repo::EvidenceTaskRepo::new(conn)
        .recover_all()
        .map_err(|error| JobServiceError::Other(error.to_string()))?;
    let repo = JobRepo::new(conn);
    let interrupted_ids = repo
        .find_interrupted()
        .map_err(|e| JobServiceError::Other(format!("Failed to query interrupted jobs: {e}")))?;

    let recovered_job_ids: Vec<String> = interrupted_ids
        .into_iter()
        .filter_map(|id| {
            match persistence_sqlite::repositories::mcp_task_binding_repo::McpTaskBindingRepo::new(
                conn,
            )
            .awaiting_dispatch(&id.0)
            {
                Ok(true) => None,
                Ok(false) => Some(Ok(id)),
                Err(error) => Some(Err(error)),
            }
        })
        .map(|id| {
            let id = id?;
            repo.fail_interrupted(&id, "Interrupted — application exited unexpectedly")?;
            Ok(id.0)
        })
        .collect::<Result<_, persistence_sqlite::DbError>>()?;

    Ok(RecoveryResult { recovered_job_ids })
}

#[cfg(test)]
#[path = "../tests/unit/job_service.rs"]
mod tests;

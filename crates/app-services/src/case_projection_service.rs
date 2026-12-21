use std::{path::Path, sync::atomic::AtomicBool};

use persistence_sqlite::{CaseWriteAccess, CaseWriteSession};
use serde::{Deserialize, Serialize};

mod followups;
mod scheduler;
mod worker;
pub use scheduler::{
    recover_pending_case_projections, schedule_case_projection, CaseProjectionRuntime,
    CaseProjectionScheduleError,
};
pub const CASE_PROJECTION_TASK_GROUP_PREFIX: &str = "case-projections|";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CaseProjectionBuildReport {
    pub graph_rebuilt: bool,
    pub correlation_rebuilt: bool,
    pub infrastructure_rebuilt: bool,
    pub completed_at: String,
}

#[derive(Debug, thiserror::Error)]
pub enum CaseProjectionError {
    #[error("case projection storage failed: {0}")]
    Database(#[from] persistence_sqlite::DbError),
    #[error("case graph projection failed: {0}")]
    Graph(#[from] crate::graph_service::GraphServiceError),
    #[error("correlation projection failed: {0}")]
    Correlation(#[from] crate::correlation::CorrelationError),
    #[error("infrastructure projection failed: {0}")]
    Infrastructure(#[from] crate::infrastructure_graph_service::InfrastructureProjectionError),
    #[error("case projection build cancelled")]
    Cancelled,
    #[error("case projection inputs changed during rebuild")]
    InputsChanged,
    #[error("case projection runtime failed: {0}")]
    Runtime(#[from] std::io::Error),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaseProjectionJobOutcome {
    Completed(String),
    Cancelled,
    Failed(String),
}

impl domain::error::ServiceErrorCategory for CaseProjectionError {
    fn category(&self) -> domain::error::ErrorCategory {
        match self {
            Self::Graph(error) => error.category(),
            Self::Correlation(error) => error.category(),
            Self::Infrastructure(error) => error.category(),
            Self::Cancelled => domain::error::ErrorCategory::Cancelled,
            Self::InputsChanged => domain::error::ErrorCategory::Validation,
            Self::Runtime(_) | Self::Database(_) => domain::error::ErrorCategory::Io,
        }
    }
}

pub fn rebuild_case_projections(
    case_conn: &mut CaseWriteSession,
    case_root: &Path,
    case_id: &str,
    cancel_token: &AtomicBool,
) -> Result<CaseProjectionBuildReport, CaseProjectionError> {
    ensure_not_cancelled(cancel_token)?;
    let pending = persistence_sqlite::repositories::StructureLifecycleRepo::new(case_conn)
        .list_pending_followups(case_id)?;
    let inputs = followups::source_inputs(case_conn, case_root, case_id)?;
    let source_requests = followups::pending_sources(case_conn, case_id, &inputs)?;
    crate::correlation::rebuild_correlation_snapshot_for_case(
        case_conn,
        case_root,
        &domain::CaseId(case_id.to_string()),
        cancel_token,
    )?;
    ensure_not_cancelled(cancel_token)?;
    crate::infrastructure_graph_service::rebuild_infrastructure_graph_for_case(
        case_conn,
        case_root,
        &domain::CaseId(case_id.to_string()),
        cancel_token,
    )?;
    ensure_not_cancelled(cancel_token)?;
    crate::graph_service::rebuild_case_graph_for_case(case_conn, case_root, case_id, cancel_token)?;
    ensure_not_cancelled(cancel_token)?;
    case_conn.with_immediate_tx(|transaction| {
        ensure_not_cancelled(cancel_token)?;
        if followups::source_inputs(transaction, case_root, case_id)? != inputs {
            return Err(CaseProjectionError::InputsChanged);
        }
        followups::complete(transaction, case_id, &pending, &source_requests)?;
        Ok(())
    })?;
    Ok(CaseProjectionBuildReport {
        graph_rebuilt: true,
        correlation_rebuilt: true,
        infrastructure_rebuilt: true,
        completed_at: chrono::Utc::now().to_rfc3339(),
    })
}

pub fn run_case_projection_job(
    connection: &mut CaseWriteSession,
    case_root: &Path,
    case_id: &str,
    job_id: &domain::JobId,
    cancel_token: &AtomicBool,
) -> Result<CaseProjectionJobOutcome, crate::job_service::JobServiceError> {
    let repo = persistence_sqlite::repositories::JobRepo::new(connection);
    if !repo.start(job_id)? {
        return Ok(CaseProjectionJobOutcome::Cancelled);
    }
    repo.update_progress(job_id, 5, "Building case projections")?;
    let result = rebuild_case_projections(connection, case_root, case_id, cancel_token);
    finish_case_projection_job(connection, job_id, result)
}

fn finish_case_projection_job(
    connection: &(impl CaseWriteAccess + ?Sized),
    job_id: &domain::JobId,
    result: Result<CaseProjectionBuildReport, CaseProjectionError>,
) -> Result<CaseProjectionJobOutcome, crate::job_service::JobServiceError> {
    let repo = persistence_sqlite::repositories::JobRepo::new(connection);
    match result {
        Ok(report) => {
            let detail = format!("Case projections ready at {}", report.completed_at);
            repo.complete_committed(job_id, &detail)?;
            Ok(CaseProjectionJobOutcome::Completed(detail))
        }
        Err(CaseProjectionError::Cancelled) => {
            repo.cancel(job_id, "Case projection build cancelled")?;
            Ok(CaseProjectionJobOutcome::Cancelled)
        }
        Err(error) => {
            let detail = error.to_string();
            repo.fail(job_id, &detail)?;
            Ok(CaseProjectionJobOutcome::Failed(detail))
        }
    }
}

fn ensure_not_cancelled(cancel_token: &AtomicBool) -> Result<(), CaseProjectionError> {
    if cancel_token.load(std::sync::atomic::Ordering::Relaxed) {
        Err(CaseProjectionError::Cancelled)
    } else {
        Ok(())
    }
}

use std::{path::Path, sync::atomic::AtomicBool};

use persistence_sqlite::{CaseWriteAccess, CaseWriteSession};
use serde::{Deserialize, Serialize};

pub(crate) mod cache;
mod followups;
pub(crate) mod publication;
mod scheduler;
mod worker;
pub use scheduler::{
    recover_pending_case_projections, schedule_case_projection, CaseProjectionRequests,
    CaseProjectionRuntime, CaseProjectionScheduleError,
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
enum CaseProjectionJobOutcome {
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
    let writer = publication::lock_writer(case_root)?;
    let inputs = followups::capture(case_conn, case_root, case_id)?;
    let identity = followups::identity(&inputs)?;
    let pending = persistence_sqlite::repositories::StructureLifecycleRepo::new(case_conn)
        .list_pending_followups(case_id)?;
    let source_requests = followups::pending_sources(case_conn, case_id, &inputs.sources)?;
    let generation = persistence_sqlite::repositories::StructureLifecycleRepo::new(case_conn)
        .begin_case_projection(case_id, &identity)?;
    let case = domain::CaseId(case_id.to_string());
    let network = crate::infrastructure_graph_service::prepare_infrastructure_graph(
        case_conn,
        case_root,
        &case,
        cancel_token,
    )
    .map_err(map_infrastructure)?;
    crate::correlation::rebuild_correlation_snapshot_for_case(
        case_conn,
        case_root,
        &case,
        cancel_token,
    )
    .map_err(|error| match error {
        crate::correlation::CorrelationError::Cancelled => CaseProjectionError::Cancelled,
        error => error.into(),
    })?;
    ensure_not_cancelled(cancel_token)?;
    crate::graph_service::rebuild_case_graph_for_case(case_conn, &writer, case_id, cancel_token)
        .map_err(|error| match error {
            crate::graph_service::GraphServiceError::Cancelled => CaseProjectionError::Cancelled,
            error => error.into(),
        })?;
    ensure_not_cancelled(cancel_token)?;
    case_conn.with_immediate_tx(|transaction| {
        ensure_not_cancelled(cancel_token)?;
        if followups::capture(transaction, case_root, case_id)? != inputs {
            return Err(CaseProjectionError::InputsChanged);
        }
        network.publish(transaction, &case)?;
        followups::complete(transaction, case_id, &pending, &source_requests)?;
        let repo = persistence_sqlite::repositories::StructureLifecycleRepo::new(transaction);
        if repo.has_pending_case_projection(case_id)? {
            return Err(CaseProjectionError::InputsChanged);
        }
        ensure_not_cancelled(cancel_token)?;
        repo.publish_case_projection(case_id, generation)?;
        Ok(())
    })?;
    let stamp = publication::PublishedStamp {
        generation,
        input_identity: identity,
    };
    write_derived_caches(case_conn, &writer, &case, &stamp, cancel_token)?;
    Ok(CaseProjectionBuildReport {
        graph_rebuilt: true,
        correlation_rebuilt: true,
        infrastructure_rebuilt: true,
        completed_at: chrono::Utc::now().to_rfc3339(),
    })
}

fn write_derived_caches(
    case_conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    writer: &publication::ProjectionWriter<'_>,
    case_id: &domain::CaseId,
    stamp: &publication::PublishedStamp,
    cancel_token: &AtomicBool,
) -> Result<(), CaseProjectionError> {
    ensure_not_cancelled(cancel_token)?;
    match crate::case_overview::collect_cacheable_overview(case_conn, writer.root(), &case_id.0) {
        Ok(overview) => {
            if let Err(error) =
                cache::write_case_overview_cache(writer, &case_id.0, stamp, &overview)
            {
                tracing::warn!(case_id = %case_id.0, %error, "failed to persist case overview cache");
            }
        }
        Err(error) => {
            tracing::warn!(case_id = %case_id.0, %error, "failed to prepare case overview cache");
        }
    }
    ensure_not_cancelled(cancel_token)?;
    match (
        cache::infrastructure_topology_fingerprint(case_conn, &case_id.0),
        crate::infrastructure_graph_service::compute_infrastructure_graph_live(
            case_conn,
            writer.root(),
            case_id,
        ),
    ) {
        (Ok(fingerprint), Ok(graph)) => {
            if let Err(error) = cache::write_infrastructure_graph_cache(
                writer,
                &case_id.0,
                stamp,
                &fingerprint,
                &graph,
            ) {
                tracing::warn!(case_id = %case_id.0, %error, "failed to persist infrastructure graph cache");
            }
        }
        (Err(error), _) | (_, Err(error)) => {
            tracing::warn!(case_id = %case_id.0, %error, "failed to prepare infrastructure graph cache");
        }
    }
    Ok(())
}

fn map_infrastructure(
    error: crate::infrastructure_graph_service::InfrastructureProjectionError,
) -> CaseProjectionError {
    match error {
        crate::infrastructure_graph_service::InfrastructureProjectionError::Cancelled => {
            CaseProjectionError::Cancelled
        }
        error => error.into(),
    }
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

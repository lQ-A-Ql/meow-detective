//! Step recorder: compute case state hash and record investigation steps.
//!
//! The case state hash captures key counts (files, artifacts, timeline
//! events, graph nodes/edges) so that replays can detect state drift. Case-wide
//! counts are aggregated through the shared ready-source router — per-source
//! databases are the source of truth.

use persistence_sqlite::repositories::InvestigationStep;
use persistence_sqlite::repositories::InvestigationStepRepo;
use persistence_sqlite::{CaseReadAccess, CaseWriteAccess};
use sha2::{Digest, Sha256};
use std::path::Path;

#[derive(Debug, thiserror::Error)]
pub enum StepRecorderError {
    #[error("database error: {0}")]
    Db(#[from] persistence_sqlite::DbError),
}

impl domain::error::ServiceErrorCategory for StepRecorderError {
    fn category(&self) -> domain::error::ErrorCategory {
        match self {
            Self::Db(_) => domain::error::ErrorCategory::Io,
        }
    }
}

/// Compute a SHA-256 hash of the current case state from key counts.
///
/// Aggregates (file_count, artifact_count, timeline_count,
/// graph_node_count, graph_edge_count) across every ready source database
/// into a single digest string. Sources that are not ready contribute nothing.
pub fn compute_case_state_hash(
    conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &str,
) -> Result<String, StepRecorderError> {
    let counts = aggregate_source_counts(conn, case_root, case_id)?;
    let state_str = format!(
        "files:{}|artifacts:{}|timeline:{}|graph_nodes:{}|graph_edges:{}",
        counts.file_count,
        counts.artifact_count,
        counts.timeline_count,
        counts.graph_node_count,
        counts.graph_edge_count
    );

    let mut hasher = Sha256::new();
    hasher.update(state_str.as_bytes());
    Ok(hex::encode(hasher.finalize()))
}

/// Parameters of one recorded investigation step.
pub struct CaseStepInput<'a> {
    pub case_id: &'a str,
    pub step_kind: &'a str,
    pub params_json: &'a str,
    pub duration_ms: u32,
    pub success: bool,
    pub error_code: Option<&'a str>,
}

/// Record an investigation step, computing the case state hash automatically.
///
/// Creates a UUID id and current timestamp, computes the state hash, and
/// persists the step through the investigation-step repository.
pub fn record_step(
    conn: &(impl CaseWriteAccess + ?Sized),
    case_root: &Path,
    input: CaseStepInput<'_>,
) -> Result<InvestigationStep, StepRecorderError> {
    let timestamp = chrono::Utc::now().to_rfc3339();
    let case_state_hash = compute_case_state_hash(conn, case_root, input.case_id)?;
    let step = InvestigationStep {
        id: uuid::Uuid::new_v4().to_string(),
        case_id: input.case_id.to_string(),
        step_kind: input.step_kind.to_string(),
        params_json: input.params_json.to_string(),
        timestamp,
        duration_ms: Some(i64::from(input.duration_ms)),
        case_state_hash: Some(case_state_hash),
        success: Some(input.success),
        error_code: input.error_code.map(str::to_string),
    };
    InvestigationStepRepo::new(conn).record_step(&step)?;
    Ok(step)
}

#[derive(Default)]
struct SourceCounts {
    file_count: u64,
    artifact_count: u64,
    timeline_count: u64,
    graph_node_count: u64,
    graph_edge_count: u64,
}

fn aggregate_source_counts(
    conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &str,
) -> Result<SourceCounts, persistence_sqlite::DbError> {
    let mut counts = SourceCounts::default();
    let case = domain::CaseId(case_id.to_string());
    let sources = crate::source_db::ready_source_reads(conn, case_root, &case)
        .map_err(crate::source_db::ReadySourceError::into_db_error)?;
    for item in sources {
        let (source_id, source_conn) =
            item.map_err(crate::source_db::ReadySourceError::into_db_error)?;
        let native = crate::source_db::ready_source_counts(&source_conn, &source_id)
            .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
        counts.file_count += native.files;
        counts.artifact_count += native.artifacts;
        counts.timeline_count += native.timeline;
        let graph =
            persistence_source::repositories::GraphRepo::new(&source_conn).get_snapshot(case_id)?;
        counts.graph_node_count = counts
            .graph_node_count
            .checked_add(graph.total_nodes)
            .ok_or_else(|| {
                persistence_sqlite::DbError::System("graph node count overflows".into())
            })?;
        counts.graph_edge_count = counts
            .graph_edge_count
            .checked_add(graph.total_edges)
            .ok_or_else(|| {
                persistence_sqlite::DbError::System("graph edge count overflows".into())
            })?;
    }
    Ok(counts)
}

#[cfg(test)]
#[path = "../tests/unit/step_recorder.rs"]
mod tests;

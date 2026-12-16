//! V3 governance snapshot service.
//!
//! Extends V2 governance with graph statistics, platform coverage,
//! batch job status, and notebook metadata.
//!
//! # Design
//!
//! - Reuses the case-scoped V2 governance snapshot for shared fields.
//! - Adds V3-specific fields: graph statistics, platform coverage,
//!   batch job breakdown, and notebook statistics.
//! - All queries are read-only and operate against the active case database.

mod artifact_family_platform;
mod error;
mod overview;
mod platform_coverage;

use persistence_sqlite::CaseReadAccess;
use std::path::Path;

use domain::analysis_query::{
    BatchStatusDto, GraphStatsDto, NotebookStatsDto, V3GovernanceSnapshotDto,
};

pub use error::V3GovernanceError;
pub use overview::get_case_overview_snapshot_for_case;
pub use overview::get_case_overview_snapshot_for_case_read_only;
use platform_coverage::{apply_platform_integrity_gate, build_platform_coverage_for_case};

// ── Public API ─────────────────────────────────────────────────────────────

pub fn get_v3_governance_snapshot_for_case(
    conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &str,
) -> Result<V3GovernanceSnapshotDto, V3GovernanceError> {
    let mut v2 = crate::governance::get_v2_governance_snapshot_for_case(conn, case_root, case_id)?;

    let graph_statistics = build_graph_stats_for_case(conn, case_root, case_id)?;
    let platform_assessment =
        build_platform_coverage_for_case(conn, case_root, &domain::CaseId(case_id.to_string()))?;
    apply_platform_integrity_gate(&mut v2, &platform_assessment);
    let platform_coverage = platform_assessment.coverage;
    let batch_status = build_batch_status(conn, case_id)?;
    let notebook_stats = build_notebook_stats(conn, case_id)?;

    Ok(V3GovernanceSnapshotDto {
        v2,
        graph_statistics,
        platform_coverage,
        batch_status,
        notebook_stats,
    })
}
pub fn get_v3_governance_snapshot_for_case_read_only(
    conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &str,
) -> Result<V3GovernanceSnapshotDto, V3GovernanceError> {
    let mut v2 =
        crate::governance::get_v2_governance_snapshot_for_case_read_only(conn, case_root, case_id)?;

    let graph_statistics = build_graph_stats_for_case_read_only(conn, case_root, case_id)?;
    let platform_assessment =
        build_platform_coverage_for_case(conn, case_root, &domain::CaseId(case_id.to_string()))?;
    apply_platform_integrity_gate(&mut v2, &platform_assessment);
    let platform_coverage = platform_assessment.coverage;
    let batch_status = build_batch_status(conn, case_id)?;
    let notebook_stats = build_notebook_stats(conn, case_id)?;

    Ok(V3GovernanceSnapshotDto {
        v2,
        graph_statistics,
        platform_coverage,
        batch_status,
        notebook_stats,
    })
}

// ── Graph Statistics ───────────────────────────────────────────────────────

fn build_graph_stats_for_case(
    conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &str,
) -> Result<GraphStatsDto, V3GovernanceError> {
    let graph_snapshot =
        crate::graph_service::get_graph_snapshot_for_case(conn, case_root, case_id)?;
    Ok(GraphStatsDto {
        node_count_by_type: graph_snapshot.node_count_by_type,
        edge_count_by_type: graph_snapshot.edge_count_by_type,
        total_nodes: graph_snapshot.total_nodes,
        total_edges: graph_snapshot.total_edges,
        density: graph_snapshot.density,
        largest_component_size: graph_snapshot.largest_component_size,
    })
}

fn build_graph_stats_for_case_read_only(
    conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &str,
) -> Result<GraphStatsDto, V3GovernanceError> {
    let graph_snapshot =
        crate::graph_service::get_graph_snapshot_for_case_read_only(conn, case_root, case_id)?;
    Ok(GraphStatsDto {
        node_count_by_type: graph_snapshot.node_count_by_type,
        edge_count_by_type: graph_snapshot.edge_count_by_type,
        total_nodes: graph_snapshot.total_nodes,
        total_edges: graph_snapshot.total_edges,
        density: graph_snapshot.density,
        largest_component_size: graph_snapshot.largest_component_size,
    })
}

// ── Batch Status ───────────────────────────────────────────────────────────

fn build_batch_status(
    conn: &(impl CaseReadAccess + ?Sized),
    case_id: &str,
) -> Result<BatchStatusDto, V3GovernanceError> {
    let counts = persistence_sqlite::repositories::batch_repo::BatchRepo::new(conn)
        .count_jobs_by_status(case_id)
        .map_err(|error| V3GovernanceError::Other(format!("count batch jobs: {error}")))?;

    Ok(BatchStatusDto {
        active_jobs: counts.active_jobs,
        completed_jobs: counts.completed_jobs,
        failed_jobs: counts.failed_jobs,
        queued_jobs: counts.queued_jobs,
        total_jobs: counts.total_jobs,
    })
}

// ── Notebook Stats ─────────────────────────────────────────────────────────

fn build_notebook_stats(
    conn: &(impl CaseReadAccess + ?Sized),
    case_id: &str,
) -> Result<NotebookStatsDto, V3GovernanceError> {
    let repo = persistence_sqlite::repositories::notebook_repo::NotebookRepo::new(conn);
    let entry_count = repo
        .count_active_entries_for_case(case_id)
        .map_err(|error| V3GovernanceError::Other(format!("count notebook entries: {error}")))?;
    let citation_count = repo
        .count_citations_for_case(case_id)
        .map_err(|error| V3GovernanceError::Other(format!("count notebook citations: {error}")))?;

    Ok(NotebookStatsDto {
        entry_count,
        citation_count,
    })
}

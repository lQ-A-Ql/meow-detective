//! Read-only case governance with graph, platform and batch results.

use super::platform_coverage::{apply_platform_integrity_gate, build_platform_coverage_for_case};
use super::{get_case_governance_baseline_read_only, CaseGovernanceSnapshotError};
use domain::analysis_query::{BatchStatusDto, GraphStatsDto, V3GovernanceSnapshotDto};
use persistence_sqlite::CaseReadAccess;
use std::path::Path;

pub fn get_case_governance_snapshot_read_only(
    conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &str,
) -> Result<V3GovernanceSnapshotDto, CaseGovernanceSnapshotError> {
    let mut baseline = get_case_governance_baseline_read_only(conn, case_root, case_id)?;

    let graph_statistics = build_graph_stats_for_case(conn, case_root, case_id)?;
    let platform_assessment =
        build_platform_coverage_for_case(conn, case_root, &domain::CaseId(case_id.to_string()))?;
    apply_platform_integrity_gate(&mut baseline, &platform_assessment);
    let platform_coverage = platform_assessment.coverage;
    let batch_status = build_batch_status(conn, case_id)?;

    Ok(V3GovernanceSnapshotDto {
        v2: baseline,
        graph_statistics,
        platform_coverage,
        batch_status,
    })
}

// ── Graph Statistics ───────────────────────────────────────────────────────

fn build_graph_stats_for_case(
    conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &str,
) -> Result<GraphStatsDto, CaseGovernanceSnapshotError> {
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

pub(super) fn build_batch_status(
    conn: &(impl CaseReadAccess + ?Sized),
    case_id: &str,
) -> Result<BatchStatusDto, CaseGovernanceSnapshotError> {
    let counts = persistence_sqlite::repositories::BatchRepo::new(conn)
        .count_jobs_by_status(case_id)
        .map_err(|error| {
            CaseGovernanceSnapshotError::Other(format!("count batch jobs: {error}"))
        })?;

    Ok(BatchStatusDto {
        active_jobs: counts.active_jobs,
        completed_jobs: counts.completed_jobs,
        failed_jobs: counts.failed_jobs,
        queued_jobs: counts.queued_jobs,
        total_jobs: counts.total_jobs,
    })
}

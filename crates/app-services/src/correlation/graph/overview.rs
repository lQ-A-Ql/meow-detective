use std::path::Path;

use domain::analysis_query::CorrelationOverviewDto;
use persistence_sqlite::CaseReadAccess;

use super::super::{coverage::Coverage, CorrelationError};
use super::snapshot::read_case_sources;

#[derive(Default)]
struct Totals {
    nodes: usize,
    edges: usize,
    leads: usize,
    clusters: usize,
    coverage: Coverage,
}

pub(crate) fn case_correlation_overview(
    connection: &(impl CaseReadAccess + ?Sized),
    root: &Path,
    case_id: &domain::CaseId,
) -> Result<CorrelationOverviewDto, CorrelationError> {
    read_case_sources(
        connection,
        root,
        case_id,
        Totals::default(),
        |totals, source, _| {
            // Local IDs are scoped by source in the full graph. Every row contributes once.
            totals.nodes += source.nodes.len();
            totals.edges += source.edges.len();
            totals.leads += source.leads.len();
            totals.clusters += source.clusters.len();
            totals.coverage.add(&source.leads, &source.clusters);
        },
        |totals| CorrelationOverviewDto {
            node_count: totals.nodes as u32,
            edge_count: totals.edges as u32,
            lead_count: totals.leads as u32,
            cluster_count: totals.clusters as u32,
            family_coverage: totals.coverage.finish(),
        },
    )
}

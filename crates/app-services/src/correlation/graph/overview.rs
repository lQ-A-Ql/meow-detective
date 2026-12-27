use std::path::Path;

use domain::analysis_query::{CorrelationCluster, CorrelationLead, CorrelationOverviewDto};
use persistence_sqlite::CaseReadAccess;

use super::super::{coverage::build_family_coverage, CorrelationError};
use super::{scope::sort_leads, snapshot::read_case_sources};

#[derive(Default)]
struct Totals {
    nodes: usize,
    edges: usize,
    leads: Vec<CorrelationLead>,
    clusters: Vec<CorrelationCluster>,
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
            totals.leads.extend(source.leads);
            totals.clusters.extend(source.clusters);
        },
        |mut totals| {
            // Family sample signals depend on the case-wide lead order.
            sort_leads(&mut totals.leads);
            CorrelationOverviewDto {
                node_count: totals.nodes as u32,
                edge_count: totals.edges as u32,
                lead_count: totals.leads.len() as u32,
                cluster_count: totals.clusters.len() as u32,
                family_coverage: build_family_coverage(&totals.leads, &totals.clusters),
            }
        },
    )
}

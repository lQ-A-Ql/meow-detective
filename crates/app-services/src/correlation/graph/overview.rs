use domain::analysis_query::CorrelationOverviewDto;
use persistence_source::SourceReadAccess;

use super::super::{coverage::Coverage, CorrelationError};
use super::cache::{lookup_overview, OverviewLookup};
use super::snapshot::get_correlation_snapshot_read_only;
use crate::case_projection_service::publication::Visibility;

#[derive(Default)]
pub(crate) struct CorrelationOverviewAccumulator {
    nodes: usize,
    edges: usize,
    leads: usize,
    clusters: usize,
    coverage: Coverage,
}

impl CorrelationOverviewAccumulator {
    pub(crate) fn add_source(
        &mut self,
        source_conn: &(impl SourceReadAccess + ?Sized),
        visibility: Visibility,
    ) -> Result<(), CorrelationError> {
        match lookup_overview(source_conn)? {
            OverviewLookup::Cached(summary) => {
                self.nodes += summary.nodes.len();
                self.edges += summary.edges.len();
                self.leads += summary.leads.len();
                self.clusters += summary.clusters.len();
                self.coverage
                    .add_overview_items(&summary.leads, &summary.clusters);
            }
            OverviewLookup::Missing if matches!(visibility, Visibility::Published(_)) => {}
            OverviewLookup::Unbound | OverviewLookup::Missing => {
                let snapshot = get_correlation_snapshot_read_only(source_conn)?;
                self.nodes += snapshot.nodes.len();
                self.edges += snapshot.edges.len();
                self.leads += snapshot.leads.len();
                self.clusters += snapshot.clusters.len();
                self.coverage.add(&snapshot.leads, &snapshot.clusters);
            }
        }
        Ok(())
    }

    pub(crate) fn finish(self) -> CorrelationOverviewDto {
        CorrelationOverviewDto {
            node_count: self.nodes as u32,
            edge_count: self.edges as u32,
            lead_count: self.leads as u32,
            cluster_count: self.clusters as u32,
            family_coverage: self.coverage.finish(),
        }
    }
}

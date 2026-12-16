use persistence_sqlite::{
    repositories::topology_projection_repo::TopologyProjectionRepo, CaseWriteTx,
};
use source_reconstruction::cluster_service::SourceTopologyFacts;

use super::super::LineagePublicationResult;

pub(super) fn source(
    transaction: &CaseWriteTx<'_>,
    facts: &SourceTopologyFacts,
) -> LineagePublicationResult<()> {
    let source = &facts.capture.source;
    let current = facts
        .assertions
        .iter()
        .map(|assertion| assertion.id.as_str())
        .collect();
    TopologyProjectionRepo::new(transaction).cleanup_source(
        &source.case_id,
        &source.source_id,
        &facts.projection_id,
        &current,
    )?;
    Ok(())
}

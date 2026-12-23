use persistence_sqlite::repositories::TopologyProjectionRepo;
use persistence_sqlite::CaseWriteTx;
use source_reconstruction::cluster_service::SourceTopologyFacts;

use super::super::LineagePublicationResult;

pub(super) fn source(
    transaction: &CaseWriteTx<'_>,
    facts: &SourceTopologyFacts,
) -> LineagePublicationResult<()> {
    let source = &facts.capture.source;
    TopologyProjectionRepo::new(transaction).cleanup_source(
        &source.case_id,
        &source.source_id,
        &facts.projection_id,
    )?;
    Ok(())
}

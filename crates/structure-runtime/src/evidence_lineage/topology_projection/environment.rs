use persistence_sqlite::repositories::TopologyProjectionRepo;
use persistence_sqlite::CaseWriteTx;
use source_reconstruction::cluster_service::SourceTopologyFacts;

use super::super::{LineagePublicationError, LineagePublicationResult};

pub(super) fn source_index(
    transaction: &CaseWriteTx<'_>,
    facts: &SourceTopologyFacts,
    version_id: &str,
) -> LineagePublicationResult<()> {
    let source = &facts.capture.source;
    let provenance = serde_json::json!({
        "dataSourceId":source.source_id,
        "sourceRevision":source,
        "projection":"source_revision_index",
        "assertionVersionId":version_id,
    })
    .to_string();
    if !TopologyProjectionRepo::new(transaction).project_source_environment(source, &provenance)? {
        return Err(LineagePublicationError::Binding);
    }
    Ok(())
}

use persistence_sqlite::repositories::LinuxTopologyArtifactRecord;
use persistence_sqlite::repositories::LinuxTopologyEdgeRecord;
use persistence_sqlite::repositories::LinuxTopologyEdgeRepo;
use persistence_sqlite::repositories::LinuxTopologyMembershipRecord;
use persistence_sqlite::repositories::LinuxTopologyMembershipRepo;
use persistence_sqlite::repositories::LinuxTopologyScopeRecord;
use persistence_sqlite::repositories::TopologyProjectionRepo;
use persistence_sqlite::CaseWriteTx;
use source_reconstruction::cluster_service::SourceTopologyFacts;

use super::super::{LineagePublicationError, LineagePublicationResult};

pub(super) fn scope(
    transaction: &CaseWriteTx<'_>,
    record: &LinuxTopologyScopeRecord,
) -> LineagePublicationResult<()> {
    if !TopologyProjectionRepo::new(transaction).project_scope(record)? {
        return Err(LineagePublicationError::Binding);
    }
    Ok(())
}

pub(super) fn membership(
    transaction: &CaseWriteTx<'_>,
    record: &LinuxTopologyMembershipRecord,
    facts: &SourceTopologyFacts,
    version_id: &str,
) -> LineagePublicationResult<()> {
    if !TopologyProjectionRepo::new(transaction).membership_exists(
        &record.scope_id,
        &record.data_source_id,
        &record.role,
    )? {
        let mut record = record.clone();
        record.provenance_json = super::provenance(&record.provenance_json, facts, version_id)?;
        if let Some(relations) = facts.relations.get(&record.scope_id) {
            let mut provenance: serde_json::Value = serde_json::from_str(&record.provenance_json)?;
            provenance["relations"] = serde_json::to_value(relations)?;
            record.provenance_json = provenance.to_string();
        }
        LinuxTopologyMembershipRepo::new(transaction).insert(&record)?;
    }
    Ok(())
}

pub(super) fn artifact(
    transaction: &CaseWriteTx<'_>,
    record: &LinuxTopologyArtifactRecord,
) -> LineagePublicationResult<()> {
    TopologyProjectionRepo::new(transaction).upsert_artifact(record)?;
    Ok(())
}

pub(super) fn edge(
    transaction: &CaseWriteTx<'_>,
    record: &LinuxTopologyEdgeRecord,
    facts: &SourceTopologyFacts,
    version_id: &str,
) -> LineagePublicationResult<()> {
    if !TopologyProjectionRepo::new(transaction).edge_exists(
        &record.source_scope_id,
        &record.target_scope_id,
        &record.edge_kind,
    )? {
        let mut record = record.clone();
        record.provenance_json = super::provenance(&record.provenance_json, facts, version_id)?;
        LinuxTopologyEdgeRepo::new(transaction).insert(&record)?;
    }
    Ok(())
}

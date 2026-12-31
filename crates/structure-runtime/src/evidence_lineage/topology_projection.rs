mod environment;

use persistence_sqlite::repositories::{
    LinuxTopologyEdgeRepo, LinuxTopologyMembershipRepo, StorageObjectRepo, TopologyProjectionRepo,
};
use persistence_sqlite::CaseWriteTx;
use serde::Deserialize;
use source_reconstruction::cluster_service::SourceTopologyFacts;

use super::{pages::PreparedFact, LineagePublicationError, LineagePublicationResult};

pub(super) fn project(
    transaction: &CaseWriteTx<'_>,
    fact: &PreparedFact,
) -> LineagePublicationResult<()> {
    let definition = fact.version.definition();
    if definition.predicate != "native-source-topology" {
        return Ok(());
    }
    let mut facts = SourceTopologyFacts::deserialize(&definition.payload)?;
    let source = &facts.capture.source;
    if definition.subject.source() != Some(source) {
        return Err(LineagePublicationError::Binding);
    }
    let version_id = fact.version.identity().version_id();
    let topology = TopologyProjectionRepo::new(transaction);
    topology.cleanup_source(&source.case_id, &source.source_id)?;
    let scope_ids = facts
        .scopes
        .iter()
        .map(|scope| scope.id.as_str())
        .collect::<std::collections::BTreeSet<_>>();
    for scope in &facts.scopes {
        if scope.case_id != source.case_id || !topology.project_scope(scope)? {
            return Err(LineagePublicationError::Binding);
        }
    }
    let memberships = LinuxTopologyMembershipRepo::new(transaction);
    for member in &mut facts.memberships {
        if member.data_source_id != source.source_id
            || !scope_ids.contains(member.scope_id.as_str())
        {
            return Err(LineagePublicationError::Binding);
        }
        if !topology.membership_exists(&member.scope_id, &member.data_source_id, &member.role)? {
            member.provenance_json = provenance(
                &member.provenance_json,
                source,
                version_id,
                facts.relations.get(&member.scope_id).map(Vec::as_slice),
            )?;
            memberships.insert(member)?;
        }
    }
    for artifact in &facts.artifacts {
        if artifact.data_source_id != source.source_id
            || !scope_ids.contains(artifact.scope_id.as_str())
        {
            return Err(LineagePublicationError::Binding);
        }
        topology.upsert_artifact(artifact)?;
    }
    let edges = LinuxTopologyEdgeRepo::new(transaction);
    for edge in &mut facts.edges {
        if !scope_ids.contains(edge.source_scope_id.as_str())
            || !scope_ids.contains(edge.target_scope_id.as_str())
        {
            return Err(LineagePublicationError::Binding);
        }
        if !topology.edge_exists(
            &edge.source_scope_id,
            &edge.target_scope_id,
            &edge.edge_kind,
        )? {
            edge.provenance_json = provenance(&edge.provenance_json, source, version_id, None)?;
            edges.insert(edge)?;
        }
    }
    for scope in &facts.scopes {
        topology.snapshot_scope(scope)?;
    }
    let objects = StorageObjectRepo::new(transaction);
    for storage in &facts.storage_objects {
        if storage.case_id != source.case_id
            || objects
                .find(&storage.id)?
                .is_some_and(|existing| existing.case_id != storage.case_id)
        {
            return Err(LineagePublicationError::Binding);
        }
        objects.insert_if_absent(storage)?;
    }
    if facts
        .scopes
        .iter()
        .any(|scope| scope.scope_kind == "os_instance")
    {
        environment::source_index(transaction, &facts, version_id)?;
    }
    Ok(())
}

fn provenance(
    json: &str,
    source: &domain::structure::SourceRevisionRef,
    version_id: &str,
    relations: Option<&[domain::investigation::RelationObservation]>,
) -> LineagePublicationResult<String> {
    let mut value: serde_json::Value = serde_json::from_str(json)?;
    let object = value
        .as_object_mut()
        .ok_or(LineagePublicationError::Binding)?;
    object.insert("sourceRevision".into(), serde_json::to_value(source)?);
    if let Some(relations) = relations {
        object.insert("relations".into(), serde_json::to_value(relations)?);
    }
    object.insert("projection".into(), "native-source-topology".into());
    object.insert("assertionVersionId".into(), version_id.into());
    Ok(serde_json::to_string(&value)?)
}

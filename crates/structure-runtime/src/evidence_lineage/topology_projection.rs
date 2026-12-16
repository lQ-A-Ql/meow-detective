mod cleanup;
mod environment;
mod rows;

use domain::evidence_lineage::AssertionSemanticVersion;
use persistence_sqlite::repositories::ProvenanceAssertionRecord;
use persistence_sqlite::repositories::ProvenanceAssertionRepo;
use persistence_sqlite::repositories::StorageObjectRepo;
use persistence_sqlite::CaseWriteTx;
use source_reconstruction::cluster_service::SourceTopologyFacts;

use super::{pages::PreparedFact, LineagePublicationError, LineagePublicationResult};

pub(super) fn project(
    transaction: &CaseWriteTx<'_>,
    fact: &PreparedFact,
) -> LineagePublicationResult<()> {
    let definition = fact.version.definition();
    match definition.predicate.as_str() {
        "native-source-topology" => {
            let facts: SourceTopologyFacts = serde_json::from_value(definition.payload.clone())?;
            if definition.subject.source() != Some(&facts.capture.source) {
                return Err(LineagePublicationError::Binding);
            }
            project_source(transaction, &facts, &fact.version)
        }
        "native-topology-assertion" => {
            let record: ProvenanceAssertionRecord =
                serde_json::from_value(definition.payload.clone())?;
            ProvenanceAssertionRepo::new(transaction).project_version(
                transaction,
                &fact.version,
                &record,
            )?;
            Ok(())
        }
        _ => Ok(()),
    }
}

fn project_source(
    transaction: &CaseWriteTx<'_>,
    facts: &SourceTopologyFacts,
    version: &AssertionSemanticVersion,
) -> LineagePublicationResult<()> {
    let version_id = version.identity().version_id();
    let scope_ids = facts
        .scopes
        .iter()
        .map(|scope| scope.id.as_str())
        .collect::<std::collections::BTreeSet<_>>();
    cleanup::source(transaction, facts)?;
    for scope in &facts.scopes {
        if scope.case_id != facts.capture.source.case_id {
            return Err(LineagePublicationError::Binding);
        }
        rows::scope(transaction, scope)?;
    }
    for member in &facts.memberships {
        if member.data_source_id != facts.capture.source.source_id
            || !scope_ids.contains(member.scope_id.as_str())
        {
            return Err(LineagePublicationError::Binding);
        }
        rows::membership(transaction, member, facts, version_id)?;
    }
    for artifact in &facts.artifacts {
        if artifact.data_source_id != facts.capture.source.source_id
            || !scope_ids.contains(artifact.scope_id.as_str())
        {
            return Err(LineagePublicationError::Binding);
        }
        rows::artifact(transaction, artifact)?;
    }
    for edge in &facts.edges {
        if !scope_ids.contains(edge.source_scope_id.as_str())
            || !scope_ids.contains(edge.target_scope_id.as_str())
        {
            return Err(LineagePublicationError::Binding);
        }
        rows::edge(transaction, edge, facts, version_id)?;
    }
    for storage in &facts.storage_objects {
        if storage.case_id != facts.capture.source.case_id {
            return Err(LineagePublicationError::Binding);
        }
        if StorageObjectRepo::new(transaction)
            .find(&storage.id)?
            .is_some_and(|existing| existing.case_id != storage.case_id)
        {
            return Err(LineagePublicationError::Binding);
        }
        StorageObjectRepo::new(transaction).insert_if_absent(storage)?;
    }
    environment::source_index(transaction, facts, version_id)
}

fn provenance(
    json: &str,
    facts: &SourceTopologyFacts,
    version_id: &str,
) -> LineagePublicationResult<String> {
    let mut value: serde_json::Value = serde_json::from_str(json)?;
    let object = value
        .as_object_mut()
        .ok_or(LineagePublicationError::Binding)?;
    object.insert(
        "sourceRevision".into(),
        serde_json::to_value(&facts.capture.source)?,
    );
    object.insert("projection".into(), "native-source-topology".into());
    object.insert("projectionId".into(), facts.projection_id.clone().into());
    object.insert("assertionVersionId".into(), version_id.into());
    Ok(serde_json::to_string(&value)?)
}

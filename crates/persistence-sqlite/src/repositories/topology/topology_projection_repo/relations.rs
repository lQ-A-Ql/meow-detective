use std::collections::BTreeMap;

use domain::investigation::{
    ClusterMember, ClusterRelation, RelationEvidence, RelationObservation,
};

use super::TopologyProjectionRepo;
use crate::{repositories::TopologyScopeRecord, CaseAccessMode, DbError, DbResult};

type Edges = BTreeMap<(String, String, String), ClusterRelation>;

impl<M: CaseAccessMode> TopologyProjectionRepo<'_, M> {
    pub(super) fn snapshot_relations(
        &self,
        scope: &TopologyScopeRecord,
        members: &[ClusterMember],
        observations: Vec<Option<String>>,
    ) -> DbResult<Vec<ClusterRelation>> {
        let mut edges = Edges::new();
        let mut resolved = BTreeMap::new();
        for (member, json) in members.iter().zip(observations) {
            let key = (
                member.source_id.clone(),
                scope.id.clone(),
                member.role.clone(),
            );
            edges.insert(
                key,
                ClusterRelation {
                    source_id: member.source_id.clone(),
                    target_id: scope.id.clone(),
                    role: member.role.clone(),
                    source_label: member.source_id.clone(),
                    target_label: scope.name.clone(),
                    confidence: member.confidence.clone(),
                    storage_version: None,
                    evidence: [evidence(member, None)].into(),
                },
            );
            let Some(json) = json else { continue };
            let observations: Vec<RelationObservation> =
                serde_json::from_str(&json).map_err(|error| DbError::System(error.to_string()))?;
            for observation in observations {
                let Some(storage) = &observation.storage else {
                    merge(&mut edges, member, &observation, None, false);
                    continue;
                };
                let versions = match resolved.entry(storage.clone()) {
                    std::collections::btree_map::Entry::Occupied(hit) => hit.into_mut(),
                    std::collections::btree_map::Entry::Vacant(entry) => {
                        entry.insert(self.storage_versions(&scope.case_id, storage)?)
                    }
                };
                if versions.is_empty() {
                    merge(&mut edges, member, &observation, None, false);
                } else {
                    let ambiguous = versions.len() > 1;
                    for version in versions {
                        merge(
                            &mut edges,
                            member,
                            &observation,
                            Some(version.clone()),
                            ambiguous,
                        );
                    }
                }
            }
        }
        // Compare distinct known versions once per edge, after deduplicating proofs.
        for edge in edges.values_mut().filter(|edge| edge.role == "hosts") {
            let mut versions = edge
                .evidence
                .iter()
                .filter_map(|proof| proof.version.as_ref());
            if let Some(first) = versions.next() {
                if versions.any(|version| version != first) {
                    edge.confidence = "conflicted".into();
                }
            }
        }
        Ok(edges.into_values().collect())
    }
}

fn evidence(member: &ClusterMember, observation: Option<&RelationObservation>) -> RelationEvidence {
    RelationEvidence {
        source_id: member.source_id.clone(),
        revision: member.revision,
        assertion_id: member.evidence_id.clone(),
        file_id: observation.and_then(|o| o.file_id.clone()),
        version: observation.and_then(|o| o.version.clone()),
        observed_at: observation.and_then(|o| o.observed_at),
    }
}

fn merge(
    edges: &mut Edges,
    member: &ClusterMember,
    observation: &RelationObservation,
    version: Option<String>,
    ambiguous: bool,
) {
    let target = version.as_ref().unwrap_or(&observation.target_id).clone();
    let key = (
        observation.source_id.clone(),
        target.clone(),
        observation.role.clone(),
    );
    let edge = edges.entry(key).or_insert_with(|| ClusterRelation {
        source_id: observation.source_id.clone(),
        target_id: target,
        source_label: observation.source_label.clone(),
        target_label: observation.target_label.clone(),
        role: observation.role.clone(),
        confidence: if ambiguous {
            "conflicted".into()
        } else if observation.storage.is_some()
            && version.is_none()
            && observation.role != "observed_on"
        {
            "candidate".into()
        } else {
            observation.confidence.clone()
        },
        storage_version: version,
        evidence: Default::default(),
    });
    if ambiguous || observation.confidence == "conflicted" {
        edge.confidence = "conflicted".into();
    } else if edge.confidence == "candidate"
        && observation.confidence == "proven"
        && (observation.storage.is_none() || edge.storage_version.is_some())
    {
        edge.confidence = "proven".into();
    }
    edge.evidence.insert(evidence(member, Some(observation)));
}

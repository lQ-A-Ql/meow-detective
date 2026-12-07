use domain::infrastructure_graph::{
    InfrastructureEvidence, InfrastructureGraphEdge, InfrastructureGraphNode,
};
use persistence_sqlite::{DbError, DbResult};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn enrich(
    case_id: &str,
    nodes: &mut [InfrastructureGraphNode],
    edges: &mut [InfrastructureGraphEdge],
) -> DbResult<()> {
    for node in nodes.iter_mut() {
        let json: Value = serde_json::from_str(&node.provenance_json)
            .map_err(|error| DbError::System(error.to_string()))?;
        node.evidence.extend(evidence(case_id, &json)?);
        if let Some(id) = json
            .get("dataSourceId")
            .or_else(|| json.get("sourceId"))
            .and_then(Value::as_str)
        {
            node.source_ids.push(id.into());
        }
        if let Some(id) = json
            .pointer("/sourceRevision/sourceId")
            .and_then(Value::as_str)
        {
            node.source_ids.push(id.into());
        }
        for source in node.evidence.iter().map(|item| &item.data_source_id) {
            node.source_ids.push(source.clone());
        }
        if node.kind == "source_revision" {
            if let Some(id) = node
                .id
                .strip_prefix("source:")
                .and_then(|id| id.rsplit_once('@'))
                .map(|(id, _)| id)
            {
                node.source_ids.push(id.into());
            }
        }
    }
    let indices = nodes
        .iter()
        .enumerate()
        .map(|(index, node)| (node.id.clone(), index))
        .collect::<BTreeMap<_, _>>();
    for edge in edges {
        let json: Value = serde_json::from_str(&edge.provenance_json)
            .map_err(|error| DbError::System(error.to_string()))?;
        edge.evidence
            .extend(evidence(case_id, json.get("fact").unwrap_or(&json))?);
        for id in [&edge.source_id, &edge.target_id] {
            if let Some(index) = indices.get(id) {
                let node = &mut nodes[*index];
                node.source_ids
                    .extend(edge.evidence.iter().map(|item| item.data_source_id.clone()));
                node.evidence.extend(edge.evidence.clone());
            }
        }
    }
    Ok(())
}

fn evidence(case_id: &str, value: &Value) -> DbResult<Vec<InfrastructureEvidence>> {
    let object = value.get("evidence").unwrap_or(value);
    let revision = object
        .get("sourceRevision")
        .filter(|revision| !revision.is_null())
        .map(|revision| {
            serde_json::from_value::<domain::structure::SourceRevisionRef>(revision.clone())
                .map_err(|error| DbError::System(error.to_string()))
        })
        .transpose()?;
    let reference = object
        .get("evidenceRef")
        .filter(|reference| !reference.is_null())
        .map(|reference| {
            serde_json::from_value::<domain::evidence_lineage::EvidenceRef>(reference.clone())
                .map_err(|error| DbError::System(error.to_string()))
        })
        .transpose()?;
    let source = object
        .get("dataSourceId")
        .and_then(Value::as_str)
        .or_else(|| {
            revision
                .as_ref()
                .map(|revision| revision.source_id.as_str())
        });
    let source = source.or_else(|| {
        reference
            .as_ref()
            .and_then(|reference| reference.source())
            .map(|source| source.source_id.as_str())
    });
    if revision.as_ref().is_some_and(|revision| {
        revision.case_id != case_id || Some(revision.source_id.as_str()) != source
    }) || reference.as_ref().is_some_and(|reference| {
        reference.case_id() != case_id
            || reference.source().is_some_and(|actual| {
                Some(actual.source_id.as_str()) != source
                    || revision.as_ref().is_some_and(|expected| expected != actual)
            })
    }) {
        return Err(DbError::System(
            "infrastructure evidence reference does not match its declared source revision".into(),
        ));
    }
    Ok(source
        .map(|source| InfrastructureEvidence {
            data_source_id: source.into(),
            evidence_ref: reference.clone().filter(|reference| {
                reference.kind() == domain::evidence_lineage::EvidenceKind::File
                    && reference
                        .source()
                        .is_some_and(|revision| revision.source_id == source)
            }),
            source_path: object
                .get("sourcePath")
                .or_else(|| object.get("locator"))
                .and_then(Value::as_str)
                .map(Into::into),
            line_number: object.get("lineNumber").and_then(Value::as_u64),
            parser: object
                .get("parser")
                .and_then(Value::as_str)
                .unwrap_or("structure")
                .into(),
            assertion_kind: object
                .get("assertionKind")
                .and_then(Value::as_str)
                .unwrap_or("candidate")
                .into(),
        })
        .into_iter()
        .collect())
}

pub(super) fn normalize(
    nodes: &mut Vec<InfrastructureGraphNode>,
    edges: &mut Vec<InfrastructureGraphEdge>,
) -> DbResult<()> {
    let mut by_id = BTreeMap::<String, InfrastructureGraphNode>::new();
    for mut node in nodes.drain(..) {
        let mut unique_evidence = Vec::new();
        for item in node.evidence.drain(..) {
            if !unique_evidence.contains(&item) {
                unique_evidence.push(item);
            }
        }
        node.evidence = unique_evidence;
        node.source_ids.sort();
        node.source_ids.dedup();
        let entry = by_id.entry(node.id.clone()).or_insert_with(|| node.clone());
        entry.source_ids.extend(node.source_ids);
        entry.source_ids.sort();
        entry.source_ids.dedup();
        for item in node.evidence {
            if !entry.evidence.contains(&item) {
                entry.evidence.push(item);
            }
        }
    }
    let ids = by_id.keys().cloned().collect::<BTreeSet<_>>();
    edges.retain(|edge| ids.contains(&edge.source_id) && ids.contains(&edge.target_id));
    edges.sort_by(|a, b| {
        (&a.source_id, &a.target_id, &a.relation_kind).cmp(&(
            &b.source_id,
            &b.target_id,
            &b.relation_kind,
        ))
    });
    let mut merged = Vec::<InfrastructureGraphEdge>::new();
    for edge in edges.drain(..) {
        if let Some(previous) = merged.last_mut().filter(|previous| {
            previous.source_id == edge.source_id
                && previous.target_id == edge.target_id
                && previous.relation_kind == edge.relation_kind
        }) {
            for evidence in edge.evidence {
                if !previous.evidence.contains(&evidence) {
                    previous.evidence.push(evidence);
                }
            }
        } else {
            merged.push(edge);
        }
    }
    *nodes = by_id.into_values().collect();
    *edges = merged;
    if nodes.len() > 32768 || edges.len() > 131072 {
        return Err(DbError::System(
            "infrastructure projection bounds exceeded".into(),
        ));
    }
    Ok(())
}

#[cfg(test)]
#[path = "../../tests/unit/infrastructure_graph_service/provenance.rs"]
mod tests;

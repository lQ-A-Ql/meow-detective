use persistence_sqlite::{DbError, DbResult};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use transport::dto::{
    InfrastructureEvidenceDto, InfrastructureGraphEdgeDto, InfrastructureGraphNodeDto,
};

pub(super) fn enrich(
    nodes: &mut [InfrastructureGraphNodeDto],
    edges: &mut [InfrastructureGraphEdgeDto],
) -> DbResult<()> {
    for node in nodes.iter_mut() {
        let json: Value = serde_json::from_str(&node.provenance_json)
            .map_err(|error| DbError::System(error.to_string()))?;
        node.evidence.extend(evidence(&json));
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
            .extend(evidence(json.get("fact").unwrap_or(&json)));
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

fn evidence(value: &Value) -> Vec<InfrastructureEvidenceDto> {
    let object = value.get("evidence").unwrap_or(value);
    let source = object
        .get("dataSourceId")
        .and_then(Value::as_str)
        .or_else(|| {
            object
                .pointer("/sourceRevision/sourceId")
                .and_then(Value::as_str)
        });
    source
        .map(|source| InfrastructureEvidenceDto {
            data_source_id: source.into(),
            file_id: object.get("fileId").and_then(Value::as_str).map(Into::into),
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
        .collect()
}

pub(super) fn normalize(
    nodes: &mut Vec<InfrastructureGraphNodeDto>,
    edges: &mut Vec<InfrastructureGraphEdgeDto>,
) -> DbResult<()> {
    let mut by_id = BTreeMap::<String, InfrastructureGraphNodeDto>::new();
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
    let mut merged = Vec::<InfrastructureGraphEdgeDto>::new();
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

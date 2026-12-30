use domain::infrastructure_graph as model;
use prost::Message;

use crate::{proto::meow::infrastructure::v1 as wire, CommandError};

mod storage;
mod topology;
pub use storage::storage_response;
pub use topology::{judgment_request, judgment_response, snapshots_response};

fn evidence(
    value: model::InfrastructureEvidence,
) -> Result<wire::InfrastructureEvidence, CommandError> {
    Ok(wire::InfrastructureEvidence {
        data_source_id: value.data_source_id,
        evidence_ref: value
            .evidence_ref
            .as_ref()
            .map(crate::evidence_reference::to_proto)
            .transpose()
            .map_err(|error| CommandError::internal(error.to_string()))?,
        source_path: value.source_path,
        line_number: value.line_number,
        parser: value.parser,
        assertion_kind: value.assertion_kind,
    })
}

fn node(
    value: model::InfrastructureGraphNode,
) -> Result<wire::InfrastructureGraphNode, CommandError> {
    Ok(wire::InfrastructureGraphNode {
        id: value.id,
        domain: value.domain,
        kind: value.kind,
        name: value.name,
        status: value.status,
        confidence: value.confidence,
        source_ids: value.source_ids,
        evidence: value
            .evidence
            .into_iter()
            .map(evidence)
            .collect::<Result<_, _>>()?,
        version: value.version,
    })
}

fn edge(
    value: model::InfrastructureGraphEdge,
) -> Result<wire::InfrastructureGraphEdge, CommandError> {
    Ok(wire::InfrastructureGraphEdge {
        source_id: value.source_id,
        target_id: value.target_id,
        relation_kind: value.relation_kind,
        confidence: value.confidence,
        evidence: value
            .evidence
            .into_iter()
            .map(evidence)
            .collect::<Result<_, _>>()?,
    })
}

fn fact(
    value: model::InfrastructureNetworkFact,
) -> Result<wire::InfrastructureNetworkFact, CommandError> {
    Ok(wire::InfrastructureNetworkFact {
        id: value.id,
        data_source_id: value.data_source_id,
        environment_object_id: value.environment_object_id,
        evidence_ref: Some(
            crate::evidence_reference::to_proto(&value.evidence_ref)
                .map_err(|error| CommandError::internal(error.to_string()))?,
        ),
        source_path: value.source_path,
        line_number: value.line_number,
        fact_kind: value.fact_kind,
        subject: value.subject,
        value: value.value,
        assertion_kind: value.assertion_kind,
        confidence: value.confidence,
        parser: value.parser,
    })
}

pub fn graph(value: model::InfrastructureGraph) -> Result<wire::InfrastructureGraph, CommandError> {
    Ok(wire::InfrastructureGraph {
        nodes: value
            .nodes
            .into_iter()
            .map(node)
            .collect::<Result<_, _>>()?,
        edges: value
            .edges
            .into_iter()
            .map(edge)
            .collect::<Result<_, _>>()?,
        network_facts: value
            .network_facts
            .into_iter()
            .map(fact)
            .collect::<Result<_, _>>()?,
        network_diagnostics: value.network_diagnostics,
    })
}

pub fn response(result: Result<model::InfrastructureGraph, CommandError>) -> Vec<u8> {
    use wire::get_infrastructure_graph_response::Result;
    wire::GetInfrastructureGraphResponse {
        result: Some(match result.and_then(graph) {
            Ok(value) => Result::Value(value),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

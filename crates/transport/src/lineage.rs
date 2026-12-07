mod display;
use crate::dto::evidence_lineage::{EvidenceLineageEntryDto as Entry, EvidenceLineagePageDto};
use crate::{proto::meow::lineage::v1 as wire, CommandError};
use domain::evidence_lineage::{
    EvidenceRef, LineageDirection, LineageReadRequest, LineageRelationKind,
};
use prost::Message;

pub fn request(value: wire::ReadLineageRequest) -> Result<LineageReadRequest, CommandError> {
    let subject = crate::evidence_reference::from_proto(&required(value.subject)?)
        .map_err(|error| CommandError::invalid_input(error.to_string()))?;
    if subject.case_id() != value.case_id {
        return Err(CommandError::conflict("Case context changed"));
    }
    let request = LineageReadRequest {
        subject,
        direction: match wire::Direction::try_from(value.direction) {
            Ok(wire::Direction::Forward) => LineageDirection::Forward,
            Ok(wire::Direction::Reverse) => LineageDirection::Reverse,
            _ => return Err(invalid()),
        },
        relations: value
            .relations
            .into_iter()
            .map(|value| relation(&value))
            .collect::<Result<_, _>>()?,
        max_depth: u16::try_from(value.max_depth).map_err(|_| invalid())?,
        max_nodes: value.max_nodes,
        max_edges: value.max_edges,
        page_size: u16::try_from(value.page_size).map_err(|_| invalid())?,
        page_bytes: value.page_bytes,
        include_execution: value.include_execution,
        cursor: value.cursor,
    };
    request.validate().map_err(|_| invalid())?;
    Ok(request)
}

fn relation(value: &str) -> Result<LineageRelationKind, CommandError> {
    Ok(match value {
        "content_dependency" => LineageRelationKind::ContentDependency,
        "required_input" => LineageRelationKind::RequiredInput,
        "selected_replica" => LineageRelationKind::SelectedReplica,
        "native_recovery" => LineageRelationKind::NativeRecovery,
        "observation" => LineageRelationKind::Observation,
        "deployment_control" => LineageRelationKind::DeploymentControl,
        "corroboration" => LineageRelationKind::Corroboration,
        "conflict" => LineageRelationKind::Conflict,
        _ => return Err(invalid()),
    })
}

fn entry(value: Entry) -> Result<wire::Entry, CommandError> {
    use wire::entry::Entry as Value;
    Ok(wire::Entry {
        entry: Some(match value {
            Entry::Node {
                reference_json,
                depth,
                availability_json,
                linked,
                summary,
            } => Value::Node(wire::NodeEntry {
                reference_json,
                depth: depth.into(),
                availability_json,
                linked,
                summary: Some(display::node(summary)?),
            }),
            Entry::Fact {
                identity_json,
                content_sha256,
                definition_json,
                relation,
                ledger_sequence,
                summary,
            } => Value::Fact(wire::FactEntry {
                identity_json,
                content_sha256,
                definition_json,
                relation: name(relation)?,
                ledger_sequence: number(ledger_sequence)?,
                summary: Some(display::fact(summary)?),
            }),
            Entry::Support { link_json, summary } => Value::Support(wire::SupportEntry {
                link_json,
                summary: Some(display::support(summary)?),
            }),
            Entry::Execution { link_json, summary } => Value::Execution(wire::ExecutionEntry {
                link_json,
                summary: Some(display::execution(summary)?),
            }),
        }),
    })
}

pub fn response(
    subject: Option<EvidenceRef>,
    result: Result<EvidenceLineagePageDto, CommandError>,
) -> Vec<u8> {
    use wire::read_lineage_response::Result;
    let result = result.and_then(|value| {
        Ok(wire::LineagePage {
            subject: Some(
                crate::evidence_reference::to_proto(&required(subject)?)
                    .map_err(|error| CommandError::internal(error.to_string()))?,
            ),
            manifest_sha256: value.manifest_sha256,
            high_water: number(value.high_water)?,
            entries: value
                .entries
                .into_iter()
                .map(entry)
                .collect::<std::result::Result<_, _>>()?,
            nodes_visited: number(value.nodes_visited)?,
            edges_visited: number(value.edges_visited)?,
            stop_reasons: value
                .stop_reasons
                .into_iter()
                .map(name)
                .collect::<std::result::Result<_, _>>()?,
            next_cursor: value.next_cursor,
        })
    });
    wire::ReadLineageResponse {
        result: Some(match result {
            Ok(value) => Result::Value(value),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

fn required<T>(value: Option<T>) -> Result<T, CommandError> {
    value.ok_or_else(invalid)
}
fn invalid() -> CommandError {
    CommandError::invalid_input("Invalid lineage request")
}
fn number(value: String) -> Result<u64, CommandError> {
    value
        .parse()
        .map_err(|_| CommandError::internal("Invalid lineage counter"))
}
fn name(value: impl serde::Serialize) -> Result<String, CommandError> {
    match serde_json::to_value(value).map_err(CommandError::from_service_error)? {
        serde_json::Value::String(value) => Ok(value),
        _ => Err(CommandError::internal("Invalid lineage enum")),
    }
}

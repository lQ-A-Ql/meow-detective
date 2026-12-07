mod display;
mod names;
mod support;

use crate::{proto::meow::lineage::v1 as wire, CommandError};
use domain::evidence_lineage::{
    EvidenceLineageError, LineageDirection, LineageEntry, LineagePage, LineagePageSizing,
    LineageReadRequest, LineageRelationKind,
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

fn entry(value: &LineageEntry) -> Result<wire::Entry, CommandError> {
    use wire::entry::Entry;
    Ok(wire::Entry {
        entry: Some(match value {
            LineageEntry::Node {
                reference,
                depth,
                availability,
                linked,
            } => Entry::Node(wire::NodeEntry {
                depth: u32::from(*depth),
                linked: *linked,
                summary: Some(display::node(reference, availability)?),
            }),
            LineageEntry::Fact {
                identity,
                content_sha256,
                definition,
                relation,
                ledger_sequence,
            } => Entry::Fact(wire::FactEntry {
                identity: Some(display::identity(identity)),
                content_sha256: content_sha256.clone(),
                relation: names::relation(*relation).into(),
                ledger_sequence: *ledger_sequence,
                summary: Some(display::fact(definition)?),
            }),
            LineageEntry::Support { link } => Entry::Support(wire::SupportEntry {
                summary: Some(support::link(link)?),
            }),
            LineageEntry::Execution { link } => Entry::Execution(wire::ExecutionEntry {
                summary: Some(display::execution(link)?),
            }),
        }),
    })
}

fn page(value: &LineagePage, entries: Vec<wire::Entry>) -> Result<wire::LineagePage, CommandError> {
    Ok(wire::LineagePage {
        subject: Some(display::reference(&value.subject)?),
        manifest_sha256: value.manifest_sha256.clone(),
        high_water: value.high_water,
        entries,
        nodes_visited: value.nodes_visited,
        edges_visited: value.edges_visited,
        stop_reasons: value
            .stop_reasons
            .iter()
            .map(|value| names::reason(*value).into())
            .collect(),
        next_cursor: value.next_cursor.clone(),
    })
}

fn field_bytes(length: usize) -> usize {
    1 + prost::encoding::encoded_len_varint(length as u64) + length
}

pub fn sizing() -> LineagePageSizing {
    LineagePageSizing {
        entry_bytes: |value| {
            entry(value)
                .map(|value| field_bytes(value.encoded_len()))
                .map_err(|_| EvidenceLineageError::InvalidQueryBudget)
        },
        response_bytes: |value, entries| {
            page(value, Vec::new())
                .map(|value| field_bytes(value.encoded_len() + entries))
                .map_err(|_| EvidenceLineageError::InvalidQueryBudget)
        },
    }
}

pub fn response(result: Result<LineagePage, CommandError>) -> Vec<u8> {
    use wire::read_lineage_response::Result;
    let result = result.and_then(|value| {
        let entries = value
            .entries
            .iter()
            .map(entry)
            .collect::<std::result::Result<_, _>>()?;
        page(&value, entries)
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

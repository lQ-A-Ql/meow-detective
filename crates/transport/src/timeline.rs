mod facets;
mod mcp_schema;
mod projection;
mod request;

pub use facets::{facets, facets_response};
pub use mcp_schema::{
    event_request_schema, event_schema, events_request_schema, facets_request_schema,
    facets_schema, page_schema,
};
pub use projection::{projection, projection_response, rebuild_response};
pub use request::{facets_request, rows_request};

use domain::timeline::query::TimelineRow;
use prost::Message;

use crate::{proto::meow::timeline::v1 as wire, CommandError};

pub fn event_request(
    value: wire::GetTimelineEventByIdRequest,
) -> Result<domain::evidence_lineage::EvidenceRef, CommandError> {
    let reference = value
        .event_ref
        .ok_or_else(|| CommandError::invalid_input("eventRef is required"))?;
    let reference = crate::evidence_reference::from_proto(&reference)
        .map_err(|error| CommandError::invalid_input(error.to_string()))?;
    if reference.kind() != domain::evidence_lineage::EvidenceKind::Timeline {
        return Err(CommandError::invalid_input(
            "eventRef must identify a timeline event",
        ));
    }
    Ok(reference)
}

pub fn row(value: TimelineRow) -> Result<wire::TimelineEvent, CommandError> {
    Ok(wire::TimelineEvent {
        id: value.id,
        data_source_id: value.data_source_id,
        source_object_id: value.source_object_id,
        event_type: value.event_type,
        ts: value.ts,
        title: value.title,
        description: value.description,
        parser_id: value.parser_id,
        parser_version: value.parser_version,
        confidence: value.confidence,
        source_attribution: value.source_attribution,
        attrs: crate::attributes::fields(value.attrs)?,
        evidence_ref: Some(
            crate::evidence_reference::to_proto(&value.evidence_ref.ok_or_else(|| {
                CommandError::internal("timeline evidence reference is required")
            })?)
            .map_err(|error| CommandError::internal(error.to_string()))?,
        ),
        origin: Some(crate::artifacts::result_origin(value.origin.ok_or_else(
            || CommandError::internal("timeline result origin is required"),
        )?)),
        source_ref: value
            .source_ref
            .as_ref()
            .map(crate::evidence_reference::to_proto)
            .transpose()
            .map_err(|error| CommandError::internal(error.to_string()))?,
    })
}

pub fn page(
    value: crate::paging::PageResponse<TimelineRow>,
) -> Result<wire::TimelinePage, CommandError> {
    Ok(wire::TimelinePage {
        total: value.total,
        items: value.items.into_iter().map(row).collect::<Result<_, _>>()?,
        next_cursor: value.next_cursor,
    })
}

pub fn rows_response(
    result: Result<crate::paging::PageResponse<TimelineRow>, CommandError>,
) -> Vec<u8> {
    use wire::get_timeline_events_response::Result;
    wire::GetTimelineEventsResponse {
        result: Some(match result.and_then(page) {
            Ok(value) => Result::Value(value),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn row_response(result: Result<TimelineRow, CommandError>) -> Vec<u8> {
    use wire::get_timeline_event_by_id_response::Result;
    wire::GetTimelineEventByIdResponse {
        result: Some(match result.and_then(row) {
            Ok(value) => Result::Value(value),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

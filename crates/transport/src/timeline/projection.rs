use domain::timeline::query::{TimelineProjectionState, TimelineProjectionStatus};
use prost::Message;

use crate::{proto::meow::timeline::projection::v1 as wire, CommandError};

fn state(value: TimelineProjectionState) -> i32 {
    match value {
        TimelineProjectionState::Complete => wire::ProjectionState::Complete as i32,
        TimelineProjectionState::Building => wire::ProjectionState::Building as i32,
        TimelineProjectionState::Deferred => wire::ProjectionState::Deferred as i32,
    }
}

pub fn projection(value: TimelineProjectionStatus) -> wire::TimelineProjectionStatus {
    wire::TimelineProjectionStatus {
        state: state(value.state),
        sources: value
            .sources
            .into_iter()
            .map(|value| wire::SourceProjectionStatus {
                data_source_id: value.data_source_id,
                state: state(value.state),
                identity: value.identity,
                inserted_events: value.inserted_events,
                required_bytes: value.required_bytes,
                available_bytes: value.available_bytes,
                reason: value.reason,
                updated_at: value.updated_at,
            })
            .collect(),
    }
}

pub fn projection_response(result: Result<TimelineProjectionStatus, CommandError>) -> Vec<u8> {
    use wire::get_timeline_projection_status_response::Result;
    wire::GetTimelineProjectionStatusResponse {
        result: Some(match result {
            Ok(value) => Result::Value(projection(value)),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn rebuild_response(result: Result<TimelineProjectionStatus, CommandError>) -> Vec<u8> {
    use wire::rebuild_timeline_projection_response::Result;
    wire::RebuildTimelineProjectionResponse {
        result: Some(match result {
            Ok(value) => Result::Value(projection(value)),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

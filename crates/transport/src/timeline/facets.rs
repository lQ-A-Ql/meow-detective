use domain::timeline::query::TimelineFacets;
use prost::Message;

use crate::{proto::meow::timeline::facets::v1 as wire, CommandError};

pub fn facets(value: TimelineFacets) -> wire::TimelineFacets {
    wire::TimelineFacets {
        total_events: value.total_events,
        start_ts: value.start_ts,
        end_ts: value.end_ts,
        event_types: value
            .event_types
            .into_iter()
            .map(|value| wire::FacetCount {
                value: value.value,
                count: value.count,
            })
            .collect(),
        data_sources: value
            .data_sources
            .into_iter()
            .map(|value| wire::FacetCount {
                value: value.value,
                count: value.count,
            })
            .collect(),
        histogram: value
            .histogram
            .into_iter()
            .map(|value| wire::HistogramBucket {
                start_ts: value.start_ts,
                end_ts: value.end_ts,
                count: value.count,
            })
            .collect(),
    }
}

pub fn facets_response(result: Result<TimelineFacets, CommandError>) -> Vec<u8> {
    use wire::get_timeline_facets_response::Result;
    wire::GetTimelineFacetsResponse {
        result: Some(match result {
            Ok(value) => Result::Value(facets(value)),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

use chrono::{DateTime, Utc};
use domain::timeline::query::{TimelineFacetRequest, TimelineRequest};

use crate::{
    proto::meow::timeline::{facets::v1 as facets_wire, v1 as wire},
    CommandError,
};

pub fn rows_request(
    value: wire::GetTimelineEventsRequest,
) -> Result<TimelineRequest, CommandError> {
    infrastructure::paging::validate_page_offset(value.offset)
        .map_err(|error| CommandError::invalid_input(error.to_string()))?;
    let limit = value.limit.unwrap_or(100);
    if limit == 0 || limit > 500 {
        return Err(CommandError::invalid_input(
            "limit must be between 1 and 500",
        ));
    }
    if let Some(cursor) = &value.cursor {
        infrastructure::paging::validate_opaque_cursor(cursor)
            .map_err(|error| CommandError::invalid_input(error.to_string()))?;
        if value.offset != 0 {
            return Err(CommandError::invalid_input(
                "offset must be zero when cursor is provided",
            ));
        }
    }
    let (time_start, time_end) = boundaries(value.time_start, value.time_end)?;
    Ok(TimelineRequest {
        offset: value.offset,
        limit,
        time_start,
        time_end,
        event_type: value.event_type,
        cursor: value.cursor,
    })
}

pub fn facets_request(
    value: facets_wire::GetTimelineFacetsRequest,
) -> Result<TimelineFacetRequest, CommandError> {
    let bucket_count = value.bucket_count.unwrap_or(60);
    if !(20..=180).contains(&bucket_count) {
        return Err(CommandError::invalid_input(
            "bucketCount must be between 20 and 180",
        ));
    }
    let (time_start, time_end) = boundaries(value.time_start, value.time_end)?;
    Ok(TimelineFacetRequest {
        time_start,
        time_end,
        event_type: value.event_type,
        bucket_count,
    })
}

fn boundaries(
    start: Option<String>,
    end: Option<String>,
) -> Result<(Option<String>, Option<String>), CommandError> {
    let start = start
        .map(|value| timestamp(value, "timeStart"))
        .transpose()?;
    let end = end.map(|value| timestamp(value, "timeEnd")).transpose()?;
    if matches!((&start, &end), (Some(start), Some(end)) if start > end) {
        return Err(CommandError::invalid_input(
            "timeStart must be before or equal to timeEnd",
        ));
    }
    Ok((
        start.map(|value| value.to_rfc3339()),
        end.map(|value| value.to_rfc3339()),
    ))
}

fn timestamp(value: String, field: &str) -> Result<DateTime<Utc>, CommandError> {
    DateTime::parse_from_rfc3339(&value)
        .map(|value| value.with_timezone(&Utc))
        .map_err(|_| CommandError::invalid_input(format!("{field} must be an RFC3339 timestamp")))
}

use chrono::{DateTime, Utc};
use domain::{TimelineEvent, TimelineEventId};
use persistence_source::store::TimelineRecord;

use super::{FjallContext, TimelineQuery, TimelineServiceError};

pub(super) fn matches_context(
    record: &TimelineRecord,
    context: &FjallContext,
) -> Result<bool, TimelineServiceError> {
    let start = parse_time_bound(context.time_start.as_deref())?;
    let end = parse_time_bound(context.time_end.as_deref())?;
    Ok(start.is_none_or(|value| record.timestamp >= value)
        && end.is_none_or(|value| record.timestamp <= value))
}

pub(super) fn parse_time_bound(
    value: Option<&str>,
) -> Result<Option<DateTime<Utc>>, TimelineServiceError> {
    value
        .map(|value| {
            DateTime::parse_from_rfc3339(value)
                .map(|value| value.with_timezone(&Utc))
                .map_err(|error| TimelineServiceError::InvalidInput(error.to_string()))
        })
        .transpose()
}

pub(super) fn context_from_query(
    query: TimelineQuery<'_>,
) -> Result<FjallContext, TimelineServiceError> {
    let context = FjallContext {
        batch_id: query.batch_id.map(str::to_owned),
        time_start: query.time_start.map(str::to_owned),
        time_end: query.time_end.map(str::to_owned),
        event_type: query.event_type.map(str::to_owned),
    };
    parse_time_bound(context.time_start.as_deref())?;
    parse_time_bound(context.time_end.as_deref())?;
    Ok(context)
}

pub(crate) fn timeline_record_to_domain(record: TimelineRecord) -> TimelineEvent {
    TimelineEvent {
        id: TimelineEventId(record.id),
        source_object_id: record.source_object_id,
        event_type: record.event_type,
        timestamp: record.timestamp,
        title: record.title,
        description: record.description,
        parser_id: record.parser_id,
        parser_version: record.parser_version,
        confidence: record.confidence,
        source_attribution: record.source_attribution,
        attrs: record.attrs,
    }
}
